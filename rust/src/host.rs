//! The library never loads libmpv. A disposable process owns the GL context,
//! playback controls, and ordered timeline writer for one viewing session.
//! The parent keeps the library in memory (including its scroll position).
//! Only inherited anonymous pipes carry session data. No arguments, temp
//! files, network listeners, or log messages contain playback credentials.
use super::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SW_HIDE, SW_SHOWNA, SetForegroundWindow, ShowWindowAsync,
};

#[derive(Serialize, Deserialize)]
pub(super) struct Launch {
    request: Playback,
    server: Option<Server>,
    prefs: Preferences,
    origin: Option<[f32; 2]>,
    size: [f32; 2],
    maximized: bool,
    fullscreen: bool,
    #[serde(default)]
    sleep: cinema::Sleep,
    qa: Option<PathBuf>,
}

impl Launch {
    pub fn viewport(&self, mut v: ViewportBuilder) -> ViewportBuilder {
        if let Some(pos) = self.origin {
            v = v.with_position(pos);
        }
        v.with_inner_size(self.size)
            .with_maximized(self.maximized)
            .with_fullscreen(self.fullscreen)
    }
}

#[derive(Default, Clone, Copy, Debug, Serialize, Deserialize)]
struct Progress {
    position: f64,
    duration: f64,
}
impl Progress {
    fn sample(p: &video::Player) -> Option<Self> {
        (p.ready
            && p.frames > 0
            && !p.error
            && p.position.is_finite()
            && p.position >= 0.
            && p.duration.is_finite()
            && p.duration > 0.)
            .then_some(Self {
                position: p.position.min(p.duration),
                duration: p.duration,
            })
    }
    fn complete(self) -> bool {
        self.duration > 0.
            && self.position >= self.duration * 0.9
            && self.position >= self.duration - 3.
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Exit {
    Back,
    Finished,
    Handoff,
    Close,
    Failed,
}
#[derive(Serialize, Deserialize)]
enum Signal {
    Open,
    Progress(Progress),
    Continue {
        episode: Option<String>,
        sleep: cinema::Sleep,
        fullscreen: bool,
    },
    Metrics(activity::Metrics),
    Done(Exit, bool),
}
#[derive(Default)]
struct Outcome {
    episode: Option<String>,
    sleep: cinema::Sleep,
    fullscreen: bool,
    metrics: activity::Metrics,
    progress: Option<Progress>,
    done: Option<Exit>,
    sync_failed: bool,
}
impl Outcome {
    fn accept(&mut self, signal: Signal) {
        match signal {
            Signal::Progress(snapshot) => self.progress = Some(snapshot),
            Signal::Continue {
                episode,
                sleep,
                fullscreen,
            } => {
                self.episode = episode;
                self.sleep = sleep;
                self.fullscreen = fullscreen;
            }
            Signal::Metrics(sample) => self.metrics = sample,
            Signal::Done(outcome, failed) => {
                self.done = Some(outcome);
                self.sync_failed = failed;
            }
            Signal::Open => (),
        }
    }
}

fn send(signal: Signal) {
    let mut pipe = io::stdout().lock();
    if serde_json::to_writer(&mut pipe, &signal).is_ok() {
        let _ = pipe.write_all(b"\n").and_then(|_| pipe.flush());
    }
}

pub(super) fn receive() -> Option<Launch> {
    let mut input = io::stdin().lock();
    let mut len = [0; 4];
    input.read_exact(&mut len).ok()?;
    let size = u32::from_le_bytes(len) as usize;
    if size == 0 || size > 16 * 1024 * 1024 {
        return None;
    }
    let mut payload = vec![0; size];
    input.read_exact(&mut payload).ok()?;
    let msg = serde_json::from_slice(&payload).ok()?;
    drop(input);
    // Keep an orphaned player from running after the library disappears.
    std::thread::spawn(|| {
        let mut b = [0];
        let _ = io::stdin().read_exact(&mut b);
        std::process::exit(3)
    });
    Some(msg)
}

struct Running {
    request: Playback,
    events: mpsc::Receiver<Outcome>,
}
#[derive(Default)]
pub(super) struct Session {
    pub episode: Option<Title>,
    pub continue_fullscreen: Option<bool>,
    pub child: bool,
    pub returning: bool,
    pub ended: bool,
    pub handoff: bool,
    pub cleanups: Vec<std::thread::JoinHandle<()>>,
    hwnd: isize,
    last_update: Option<Instant>,
    outcome: Option<Exit>,
    running: Option<Running>,
    failed: Option<Playback>,
}

// ShowWindowAsync is intentional. A hidden winit window need not receive a
// repaint on Windows, so the monitor thread must wake it before requesting one.
fn supervise(
    mut child: Child,
    _keep_alive: ChildStdin,
    hwnd: isize,
    tx: mpsc::Sender<Outcome>,
    ctx: Context,
) {
    let mut result = Outcome::default();
    let mut hidden = false;
    if let Some(pipe) = child.stdout.take() {
        for line in BufReader::new(pipe).lines().map_while(Result::ok) {
            let Ok(event) = serde_json::from_str::<Signal>(&line) else {
                continue;
            };
            if matches!(event, Signal::Open) && !hidden && hwnd != 0 {
                unsafe {
                    ShowWindowAsync(hwnd as _, SW_HIDE);
                }
                hidden = true;
            }
            result.accept(event);
        }
    }
    if !child.wait().is_ok_and(|status| status.success()) {
        result.done = None;
    }
    let close = result.done == Some(Exit::Close);
    let _ = tx.send(result);
    if hidden {
        unsafe {
            ShowWindowAsync(hwnd as _, SW_SHOWNA);
        }
    }
    if hwnd != 0 && !close {
        unsafe {
            SetForegroundWindow(hwnd as _);
        }
    }
    ctx.request_repaint();
}

fn spawn(launch: &Launch, hwnd: isize, ctx: &Context) -> io::Result<mpsc::Receiver<Outcome>> {
    let payload = serde_json::to_vec(launch)?;
    if payload.len() > 16 * 1024 * 1024 {
        return Err(io::Error::other("Session is too large"));
    }
    let (tx, rx) = mpsc::channel();
    let mut child = Command::new(std::env::current_exe()?)
        .arg("--playback-host")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let mut writer = child.stdin.take().expect("piped input");
        if writer
            .write_all(&(payload.len() as u32).to_le_bytes())
            .and_then(|_| writer.write_all(&payload))
            .is_err()
        {
            let _ = child.kill();
        }
        supervise(child, writer, hwnd, tx, ctx);
    });
    Ok(rx)
}

impl Preview {
    pub(super) fn remember_window(&mut self, cc: &eframe::CreationContext<'_>) {
        if let Ok(handle) = cc.window_handle()
            && let RawWindowHandle::Win32(h) = handle.as_raw()
        {
            self.host_session.hwnd = h.hwnd.get();
        }
    }
    pub(super) fn start_host(&mut self, ctx: &Context, request: Playback) {
        self.notice.clear();
        let geometry = ctx.input(|i| i.viewport().clone());
        let fullscreen = self
            .host_session
            .continue_fullscreen
            .take()
            .unwrap_or_else(|| geometry.fullscreen.unwrap_or(false) || self.prefs.fullscreen);
        let launch = Launch {
            server: (request.source != Source::Local)
                .then(|| self.server.clone())
                .flatten(),
            prefs: std::mem::take(&mut self.prefs),
            request,
            size: geometry
                .inner_rect
                .map_or([1440., 860.], |r| r.size().into()),
            origin: geometry.outer_rect.map(|r| r.min.into()),
            maximized: geometry.maximized.unwrap_or(false),
            fullscreen,
            sleep: self.cinema.sleep,
            qa: self.qa.as_ref().map(|(dir, _)| dir.clone()),
        };
        let rx = spawn(&launch, self.host_session.hwnd, ctx);
        self.prefs = launch.prefs;
        match rx {
            Ok(events) => {
                let episodes = if self.detail.as_ref().is_some_and(|t| t.kind == "show") {
                    self.episodes.as_slice()
                } else {
                    &[]
                };
                self.preload_next.begin(
                    launch.request.item.as_ref(),
                    self.server.as_ref(),
                    episodes,
                );
                self.preload_next
                    .prime_art(self.art.as_mut(), self.prefs.spoilers);
                self.host_session.running = Some(Running {
                    request: launch.request,
                    events,
                });
            }
            Err(_) => self.host_session.failed = Some(launch.request),
        }
        ctx.request_repaint();
    }

    pub(super) fn attach_player(&mut self, mut launch: Launch, ctx: &Context) {
        self.host_session.child = true;
        self.host_session.continue_fullscreen = Some(launch.fullscreen);
        self.cinema.sleep = launch.sleep;
        self.qa = launch
            .qa
            .take()
            .filter(|_| cfg!(feature = "qa"))
            .map(|dir| (dir, Instant::now()));
        self.qa_play = true;
        self.prefs = launch.prefs;
        if let Some(s) = &launch.server
            && self.qa.is_none()
        {
            offline::restore_routes(s);
            if let Some(t) = &launch.request.item {
                let mut history = history::History::new(s.clone(), ctx);
                history.start(t.clone());
                self.history = Some(history);
            }
        }
        self.server = launch.server;
        self.load = Some(launch.request);
    }

    pub(super) fn send_progress(&mut self) {
        if let Some(progress) = self.player.as_ref().and_then(Progress::sample) {
            send(Signal::Progress(progress));
            if self.qa.is_none() {
                let player = self.player.as_ref().unwrap();
                self.activity.observe(player, self.current.as_ref());
                send(Signal::Metrics(self.activity.metrics));
            }
        }
    }
    pub(super) fn player_tick(&mut self, ctx: &Context) {
        if self.host_session.returning {
            return;
        }
        let first = self.host_session.last_update.is_none();
        if !self.popout.active() && self.current.is_some() {
            self.host_session.continue_fullscreen = ctx.input(|i| i.viewport().fullscreen);
        }
        if first {
            send(Signal::Open);
        }
        if self.current.is_none() {
            let outcome = if self.host_session.handoff {
                Exit::Handoff
            } else if self.host_session.ended {
                Exit::Finished
            } else {
                Exit::Back
            };
            self.return_to_library(ctx, outcome);
        } else if first
            || self
                .host_session
                .last_update
                .is_some_and(|t| t.elapsed() >= Duration::from_millis(750))
        {
            self.send_progress();
            self.host_session.last_update = Some(Instant::now());
        }
    }

    pub(super) fn player_start_failed(&mut self, ctx: &Context) {
        self.return_to_library(ctx, Exit::Failed);
    }

    fn return_to_library(&mut self, ctx: &Context, reason: Exit) {
        self.host_session.returning = true;
        self.host_session.outcome = Some(reason);
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    pub(super) fn finish_host(&mut self, saved: bool) {
        for job in self.host_session.cleanups.drain(..) {
            let _ = job.join();
        }
        if !self.host_session.child {
            return;
        }
        let reason = self.host_session.outcome.unwrap_or(Exit::Close);
        send(Signal::Continue {
            episode: self.host_session.episode.take().map(|t| t.key),
            sleep: self.cinema.sleep,
            fullscreen: self.host_session.continue_fullscreen.unwrap_or(false),
        });
        send(Signal::Done(reason, !saved));
    }

    fn return_from_host(&mut self, ctx: &Context, mut request: Playback, result: Outcome) {
        if self.qa.is_none() {
            self.record_activity(
                &request,
                result.metrics,
                result.done == Some(Exit::Finished),
                result.done.is_none(),
            );
        }
        if result.done == Some(Exit::Close) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        let failed = matches!(result.done, None | Some(Exit::Failed));
        if let Some((dir, start)) = &mut self.qa {
            eprintln!(
                "QA player returned {:?}, pos={:.2}",
                result.done,
                result.progress.map_or(0., |p| p.position)
            );
            *start = Instant::now();
            self.qa_play = false;
            self.qa_stage = 0;
            if dir.ends_with("host-back") && result.done != Some(Exit::Back) {
                eprintln!("QA unexpected player result");
            }
        }
        if self.qa.is_none() {
            if let Some(prefs) = Preferences::load() {
                self.prefs = prefs;
            }
            if let (Some(t), Some(h)) = (&request.item, &mut self.history) {
                if failed && let Some(p) = result.progress {
                    h.interrupted(t.clone(), p.position, p.duration);
                }
                h.changed(t.key.clone());
                if !t.show_key.is_empty() {
                    h.changed(t.show_key.clone());
                }
            }
        }
        if let Some(p) = result.progress {
            request.offset = p.position;
            if let Some(item) = &mut request.item {
                item.offset = p.position;
                if p.complete() && result.done == Some(Exit::Finished) {
                    item.watched = true;
                    item.offset = 0.;
                }
                for dst in self
                    .lib
                    .movies
                    .iter_mut()
                    .chain(&mut self.episodes)
                    .chain(&mut self.detail)
                    .chain(&mut self.lib.ongoing)
                    .chain(self.trail.iter_mut().flat_map(|page| {
                        page.episodes
                            .iter_mut()
                            .chain(std::iter::once(&mut page.item))
                    }))
                {
                    if dst.key == item.key {
                        dst.offset = item.offset;
                        dst.watched = item.watched;
                    }
                }
                if result.done == Some(Exit::Finished) {
                    self.lib.ongoing.retain(|t| t.key != item.key);
                }
                self.reset_discovery();
            }
        }
        if result.sync_failed {
            self.notice =
                "Plex couldn’t confirm your playback progress. Retry sync in Settings.".into();
        } else if result.done == Some(Exit::Handoff) {
            self.notice = "Position saved. Open Continue Watching on your other device.".into();
        }
        if result.done != Some(Exit::Finished) {
            self.lists.stop();
        }
        self.cinema.sleep = Default::default();
        self.host_session.continue_fullscreen = None;
        if failed {
            if request.source == Source::PlexStream
                && let Some(s) = self.server.clone()
                && let Some(path) = stream::stop_path(&request.path)
            {
                std::thread::spawn(move || {
                    let _ = s.notify(&path);
                });
            }
            self.host_session.failed = Some(request);
        } else if result.done == Some(Exit::Finished)
            && let Some(t) = request.item
        {
            self.cinema.sleep = result.sleep;
            if self.cinema.sleep.stop_next() {
                self.cinema.sleep = Default::default();
                self.lists.stop();
            } else {
                self.host_session.continue_fullscreen = Some(result.fullscreen);
                if !self.advance_list(&t) {
                    self.schedule_next(&t);
                }
                if !self.busy
                    && self.next.is_none()
                    && self.load.is_none()
                    && self.after_stop.is_none()
                {
                    self.host_session.continue_fullscreen = None;
                    self.cinema.sleep = Default::default();
                }
            }
        } else if result.done == Some(Exit::Back)
            && let Some(key) = result.episode
            && let Some(current) = request.item
            && current.kind == "episode"
            && current.key != key
            && !key.is_empty()
            && key.bytes().all(|b| b.is_ascii_digit())
            && !current.show_key.is_empty()
            && let Some(server) = self.server.clone()
        {
            let versions = self.prefs.editions.clone();
            let direct = self.prefs.prefer_direct;
            let limit = self.prefs.stream_limit;
            let live = self.qa.is_none();
            self.host_session.continue_fullscreen = Some(result.fullscreen);
            self.cinema.sleep = result.sleep;
            self.send_job(move |_, _| {
                let target = Title {
                    key,
                    kind: "episode".into(),
                    ..Default::default()
                };
                let msg =
                    actions::prepare_with(server, target, direct, false, live, limit, &versions)?;
                if matches!(&msg, Message::Start(play, _) if play.item.as_ref().is_some_and(|t|
                    t.kind == "episode" && t.show_key == current.show_key))
                {
                    Ok(msg)
                } else {
                    Err("This episode is no longer available for the selected series.")
                }
            });
        }
        ctx.request_repaint();
    }

    pub(super) fn poll_host(&mut self, ctx: &Context) -> bool {
        if self.host_session.child {
            return self.host_session.returning;
        }
        if let Some(running) = &self.host_session.running {
            let result = match running.events.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Disconnected) => Outcome::default(),
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(750));
                    return true;
                }
            };
            let running = self.host_session.running.take().unwrap();
            let closing = result.done == Some(Exit::Close);
            self.return_from_host(ctx, running.request, result);
            if closing {
                return true;
            }
        }
        let Some(request) = &self.host_session.failed else {
            return false;
        };
        let mut retry = false;
        let mut back = false;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(INK))
            .show(ctx, |ui| {
                let r = ui.max_rect();
                let c = r.center();
                prism(ui, c - vec2(0., 111.), 52.);
                center(
                    ui,
                    c - vec2(0., 42.),
                    "Playback stopped unexpectedly",
                    26.,
                    WHITE,
                    "bold",
                );
                let title = ui.painter().layout(
                    request.title.clone(),
                    font(16., "body"),
                    DIM,
                    r.width() - 110.,
                );
                if title.size().y <= 45. {
                    ui.painter().galley(c - title.size() / 2., title, DIM);
                }
                let message = if request.offset > 0. {
                    "Retry from your last position with Balanced picture settings."
                } else {
                    "Try opening the video again with Balanced picture settings."
                };
                center(ui, c + vec2(0., 43.), message, 16., DIM, "body");
                retry = action(
                    ui,
                    Rect::from_center_size(c + vec2(-95., 110.), vec2(170., 46.)),
                    "Retry",
                    RELOAD,
                    true,
                ) || ui.input(|i| i.key_pressed(Key::Enter));
                back = action(
                    ui,
                    Rect::from_center_size(c + vec2(95., 110.), vec2(170., 46.)),
                    "Go back",
                    BACK,
                    false,
                ) || ui
                    .input(|i| i.key_pressed(Key::Escape) || i.key_pressed(Key::Backspace));
                window(ui, r, true);
            });
        #[cfg(feature = "qa")]
        if let Some((dir, start)) = &self.qa {
            if dir.ends_with("host-retry") && start.elapsed() > Duration::from_millis(650) {
                retry = true;
            }
            self.qa_frame(ctx);
        }
        if back {
            self.host_session.failed = None;
            self.qa_play = false;
            ctx.request_repaint();
        } else if retry {
            let request = self.host_session.failed.take().unwrap();
            self.prefs.quality = Mode::Balanced;
            if request.source == Source::Local {
                self.load = Some(request);
            } else if let Some(t) = request.trailer_item {
                self.play_trailer(*t);
            } else if let (Some(server), Some(t)) = (self.server.clone(), request.item) {
                let direct = self.prefs.prefer_direct;
                let limit = self.prefs.stream_limit;
                let live = self.qa.is_none();
                self.send_job(move |_, _| {
                    let mut msg = actions::prepare(server, t, direct, false, live, limit)?;
                    if let Message::Start(play, _) = &mut msg {
                        play.offset = request.offset;
                    }
                    Ok(msg)
                });
            }
            ctx.request_repaint();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_successful_shutdown_can_finish_an_episode() {
        let mut result = Outcome::default();
        for signal in [
            Signal::Open,
            Signal::Progress(Progress {
                position: 1799.,
                duration: 1800.,
            }),
        ] {
            let line = serde_json::to_string(&signal).unwrap();
            result.accept(serde_json::from_str(&line).unwrap());
        }
        assert!(result.progress.unwrap().complete());
        assert_eq!(result.done, None);
        result.accept(Signal::Done(Exit::Back, false));
        assert_eq!(result.done, Some(Exit::Back));
        assert!(!result.sync_failed);
    }
    #[test]
    fn display_signal_contains_no_request_path_or_token() {
        let data = serde_json::to_value(Signal::Progress(Progress {
            position: 12.,
            duration: 90.,
        }))
        .unwrap();
        assert_eq!(
            data,
            serde_json::json!({"Progress":{"position":12.,"duration":90.}})
        );
    }
}
