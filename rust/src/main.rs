#![windows_subsystem = "windows"]
mod actions;
mod activity;
mod art;
mod autoplay;
mod browse;
mod cache;
mod cinema;
mod continuing;
mod controls;
mod design;
mod details;
mod discovery;
mod editions;
mod home;
mod library;
mod lists;
mod markers;
mod navigation;
mod offline;
mod people;
mod presence;
mod profiles;
mod saved;
mod shortcuts;
mod stream;
mod tuning;
mod updates;
mod welcome;
mod windows_ui;
use stream::Source;
mod history;
mod host;
mod playback;
mod plex;
mod popout;
mod quality;
mod settings;
mod video;
use quality::Mode;

use design::*;
use eframe::egui::{self, *};
use plex::{Choice, Library, Server, Title};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Preferences {
    cache: cache::Options,
    cinema: cinema::Options,
    editions: editions::Options,
    home: home::Options,
    lists: lists::Options,
    shortcuts: shortcuts::Options,
    tuning: tuning::Options,
    windows: windows_ui::Options,
    automatic_updates: bool,
    spoilers: bool,
    controls: controls::PreferencesData,
    stream_limit: stream::Limit,
    hidden: Vec<String>,
    cache_art: bool,
    split_letters: bool,
    autoplay: bool,
    prefer_direct: bool,
    fullscreen: bool,
    compact: bool,
    subtitle_size: u8,
    quality: Mode,
    volume: Option<f64>,
    resume: std::collections::BTreeMap<String, f64>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            cache: Default::default(),
            cinema: Default::default(),
            editions: Default::default(),
            home: Default::default(),
            lists: Default::default(),
            shortcuts: Default::default(),
            tuning: Default::default(),
            windows: Default::default(),
            automatic_updates: true,
            spoilers: false,
            quality: Mode::Balanced,
            volume: None,
            resume: Default::default(),
            controls: Default::default(),
            stream_limit: Default::default(),
            hidden: vec![],
            cache_art: false,
            split_letters: false,
            autoplay: true,
            prefer_direct: true,
            fullscreen: false,
            compact: false,
            subtitle_size: 100,
        }
    }
}
impl Preferences {
    fn read() -> Self {
        Self::load().unwrap_or_default()
    }
    fn load() -> Option<Self> {
        fs::read(plex::dir().join("settings.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
    }
    fn write(&self) {
        if let Ok(bytes) = serde_json::to_vec(self) {
            let path = plex::dir().join("settings.json");
            let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
            let _ = fs::write(&tmp, bytes).and_then(|_| fs::rename(tmp, path));
        }
    }
}
#[derive(PartialEq, Clone, Copy, Debug)]
enum Tab {
    Home,
    Movies,
    Series,
    Saved,
    Search,
    Settings,
}
enum Message {
    Code(String),
    Servers(Vec<Choice>),
    Connected(Server, Library, Option<Server>),
    Episodes(Vec<Title>, Option<Server>),
    Start(Box<Playback>, Option<Server>),
    Error(&'static str),
}
#[derive(Clone, Serialize, Deserialize)]
struct Playback {
    diagnostics: stream::Diagnostics,
    trailer_item: Option<Box<Title>>,
    item: Option<Title>,
    trailer: bool,
    title: String,
    path: String,
    offset: f64,
    source: Source,
    reason: String,
}
struct DetailPage {
    item: Title,
    people: people::People,
    episodes: Vec<Title>,
    season: u64,
}
struct Preview {
    cache: cache::State,
    cinema: cinema::State,
    home: home::State,
    lists: lists::State,
    profiles: profiles::State,
    shortcuts: shortcuts::State,
    tuning: tuning::State,
    windows: windows_ui::State,
    updates: updates::State,
    activity: activity::State,
    episode_search: library::EpisodeSearch,
    last_sync: Option<std::time::SystemTime>,
    sync_failed: bool,
    lan: bool,
    detours: Vec<navigation::Location>,
    disco: discovery::Cache,
    popout: popout::Popout,
    next: Option<autoplay::NextUp>,
    preload_next: autoplay::Preload,
    gpu: quality::Gpu,
    genre: String,
    sort: usize,
    logo: TextureHandle,
    mark: TextureHandle,
    word: TextureHandle,
    tab: Tab,
    server: Option<Server>,
    // Keep the original account endpoint when playback temporarily switches to LAN.
    preferred: Option<Server>,
    trail: Vec<DetailPage>,
    lib: Library,
    art: Option<art::Art>,
    query: String,
    focus_search: bool,
    hero: usize,
    rails: std::collections::HashMap<String, usize>,
    detail: Option<Title>,
    episodes: Vec<Title>,
    season: u64,
    manual: bool,
    host: String,
    token: String,
    choices: Vec<Choice>,
    pin: String,
    notice: String,
    busy: bool,
    rx: mpsc::Receiver<Message>,
    tx: mpsc::Sender<Message>,
    cancel: Arc<AtomicBool>,
    player: Option<video::Player>,
    host_session: host::Session,
    current: Option<Playback>,
    after_stop: Option<Title>,
    history: Option<history::History>,
    load: Option<Playback>,
    prefs: Preferences,
    last_pointer: Instant,
    controls: controls::Controls,
    markers: markers::Markers,
    saved: saved::Saved,
    people: people::People,
    movies_cache: discovery::HubCache,
    series_cache: discovery::HubCache,
    grid_mode: bool,
    actions: actions::Actions,
    menu: String,
    last_saved: Instant,
    qa: Option<(PathBuf, Instant)>,
    qa_play: bool,
    qa_stage: u8,
}
impl Preview {
    fn new(cc: &eframe::CreationContext<'_>, launch: Option<host::Launch>) -> Self {
        let ctx = &cc.egui_ctx;
        style(ctx);
        let (tx, rx) = mpsc::channel();
        let args: Vec<_> = std::env::args().skip(1).collect();
        let qa = args
            .iter()
            .filter(|_| cfg!(feature = "qa"))
            .find_map(|s| s.strip_prefix("--qa="))
            .map(|d| (PathBuf::from(d), Instant::now()));
        let mut app = Self {
            cache: Default::default(),
            cinema: Default::default(),
            home: Default::default(),
            lists: Default::default(),
            profiles: Default::default(),
            shortcuts: Default::default(),
            tuning: Default::default(),
            windows: Default::default(),
            updates: Default::default(),
            activity: Default::default(),
            episode_search: Default::default(),
            popout: Default::default(),
            next: None,
            preload_next: Default::default(),
            gpu: quality::Gpu::detect(cc.gl.as_ref().unwrap()),
            genre: String::new(),
            sort: 0,
            logo: asset(ctx, include_bytes!("../assets/brand.png")),
            mark: asset(ctx, include_bytes!("../assets/minova-wordmark.png")),
            word: asset(ctx, include_bytes!("../assets/cinema-wordmark.png")),
            tab: Tab::Home,
            server: None,
            last_sync: None,
            sync_failed: false,
            lan: false,
            detours: vec![],
            preferred: None,
            trail: Vec::new(),
            lib: Library::default(),
            art: None,
            query: String::new(),
            focus_search: false,
            hero: 0,
            rails: Default::default(),
            detail: None,
            episodes: vec![],
            season: 0,
            manual: false,
            host: String::new(),
            token: String::new(),
            choices: vec![],
            pin: String::new(),
            notice: String::new(),
            busy: false,
            rx,
            tx,
            cancel: Arc::new(AtomicBool::new(false)),
            player: None,
            host_session: Default::default(),
            current: None,
            disco: Default::default(),
            after_stop: None,
            history: None,
            load: None,
            prefs: if qa.is_none() {
                Preferences::read()
            } else {
                Preferences::default()
            },
            last_pointer: Instant::now(),
            controls: Default::default(),
            markers: Default::default(),
            saved: Default::default(),
            people: Default::default(),
            movies_cache: Default::default(),
            series_cache: Default::default(),
            grid_mode: false,
            actions: Default::default(),
            menu: String::new(),
            last_saved: Instant::now(),
            qa,
            qa_play: false,
            qa_stage: 0,
        };
        app.remember_window(cc);
        if let Some(launch) = launch {
            app.attach_player(launch, ctx);
        } else if let Some(s) = args
            .iter()
            .find(|s| !s.starts_with("--") && std::path::Path::new(s).is_file())
        {
            app.local(PathBuf::from(s));
        } else if (app.qa.is_none() || args.iter().any(|a| a == "--inspect-library"))
            && let Some(server) = plex::saved()
        {
            if app.qa.is_none() {
                app.start_cached(server, ctx);
            } else {
                app.connect(vec![server]);
            }
        }
        app
    }
    fn send_job(
        &mut self,
        task: impl FnOnce(mpsc::Sender<Message>, Arc<AtomicBool>) -> plex::Result<Message>
        + Send
        + 'static,
    ) {
        self.cancel_job();
        self.cancel = Arc::new(AtomicBool::new(false));
        self.busy = true;
        self.notice.clear();
        let (tx, rx) = mpsc::channel();
        self.tx = tx.clone();
        self.rx = rx;
        let cancel = self.cancel.clone();
        std::thread::spawn(move || {
            let result = task(tx.clone(), cancel.clone());
            if !cancel.load(Ordering::Relaxed) {
                let _ = tx.send(result.unwrap_or_else(Message::Error));
            }
        });
    }
    fn cancel_job(&mut self) {
        self.next = None;
        self.after_stop = None;
        self.cancel.store(true, Ordering::Relaxed);
        self.busy = false;
        self.pin.clear();
        self.notice.clear();
    }
    fn connect(&mut self, endpoints: Vec<Server>) {
        self.choices.clear();
        let live = self.qa.is_none();
        self.send_job(move |_, _| {
            let (server, lib, original) = offline::connect(endpoints, live)?;
            Ok(Message::Connected(server, lib, original))
        });
    }
    fn signin(&mut self) {
        self.manual = false;
        self.send_job(move |tx, cancel| {
            let choices = plex::authorize(plex::identifier(), cancel, |pin| {
                let _ = tx.send(Message::Code(pin));
            })?;
            Ok(Message::Servers(choices))
        });
    }
    fn messages(&mut self, ctx: &Context) {
        if self.busy {
            ctx.request_repaint_after(Duration::from_millis(70))
        }
        while let Ok(msg) = self.rx.try_recv() {
            if self.cancel.load(Ordering::Relaxed) {
                continue;
            }
            self.busy = false;
            match msg {
                Message::Error(e) => {
                    self.lists.stop();
                    self.host_session.continue_fullscreen = None;
                    self.cinema.sleep = Default::default();
                    if self.server.is_some()
                        && self.tab == Tab::Settings
                        && !self.profiles.switching
                    {
                        self.sync_failed = true;
                    }
                    self.notice = e.into();
                    self.pin.clear()
                }
                Message::Code(c) => {
                    if self.qa.is_none() {
                        plex::open_link(&c);
                    }
                    self.pin = c;
                    self.busy = true
                }
                Message::Servers(mut c) => {
                    self.pin.clear();
                    if c.len() == 1 {
                        self.connect(c.remove(0).endpoints);
                    } else {
                        self.choices = c;
                    }
                }
                Message::Connected(s, lib, original) => {
                    let same_account = self.server.as_ref().is_some_and(|old| {
                        old.base == s.base && old.token == s.token && old.id == s.id
                    });
                    let refreshing = self.server.is_some()
                        && self.tab == Tab::Settings
                        && !self.profiles.switching;
                    if !same_account {
                        self.home = Default::default();
                        self.lists = Default::default();
                        self.activity = Default::default();
                        self.genre.clear();
                        self.sort = 0;
                        self.hero = 0;
                    }
                    let fallback = original.is_some();
                    let lan = fallback && offline::is_lan(&s);
                    self.lan = lan;
                    self.last_sync = Some(std::time::SystemTime::now());
                    self.sync_failed = false;
                    self.preferred = Some(original.unwrap_or_else(|| s.clone()));
                    self.trail.clear();
                    self.detail = None;
                    self.episodes.clear();
                    self.people = Default::default();
                    self.episode_search = Default::default();
                    if refreshing && same_account {
                        self.saved.refresh(&s, ctx);
                    } else {
                        self.query.clear();
                        self.rails.clear();
                        self.saved = Default::default();
                        self.actions = Default::default();
                        self.detours.clear();
                        self.saved.load(&s, ctx);
                    }
                    self.grid_mode = false;
                    if lan {
                        self.notice = "Connected directly over your local network.".into()
                    }
                    self.history = self
                        .qa
                        .is_none()
                        .then(|| history::History::new(s.clone(), ctx));
                    self.profile_connected(&s, fallback);
                    self.manual = false;
                    self.token.clear();
                    self.host.clear();
                    self.art = Some(art::Art::new(s.clone(), ctx.clone(), self.prefs.cache_art));
                    self.server = Some(s);
                    self.lib = lib;
                    self.reset_discovery();
                    if self.qa.is_none() {
                        self.cache_connected(ctx);
                    }
                    if refreshing {
                        if self.qa.is_some() {
                            eprintln!("QA event: sync completed");
                        }
                        if self.notice.is_empty() {
                            self.notice = "Library synced with Plex.".into();
                        }
                        continue;
                    }
                    self.tab = Tab::Home;
                    self.hero = 0;
                    self.rails.clear();
                    if let Some((dir, start)) = &mut self.qa {
                        *start = Instant::now();
                        let case = dir.file_name().unwrap().to_string_lossy();
                        match case.as_ref() {
                            "settings" | "sync-stay" | "toggle" | "storage" | "network"
                            | "profiles" | "accounts" | "activity" | "picture-page"
                            | "library-page" | "desktop" | "shortcuts" => {
                                use settings::Page;
                                self.shortcuts.page = match case.as_ref() {
                                    "sync-stay" | "profiles" | "accounts" => Page::Server,
                                    "activity" => Page::Activity,
                                    "picture-page" => Page::Picture,
                                    "library-page" => Page::Library,
                                    "desktop" => Page::Desktop,
                                    "storage" => Page::Storage,
                                    "shortcuts" => Page::Shortcuts,
                                    _ => Page::Playback,
                                };
                                self.profiles.switching = case == "accounts";
                                self.tab = Tab::Settings
                            }
                            "search" => {
                                self.tab = Tab::Search;
                                self.query = "the walking dead".into()
                            }
                            "movies" | "scroll" | "grid" | "filters" | "split" | "jump"
                            | "grid-return" | "grid-settings" | "filtered-return" | "open-grid"
                            | "return-hub" => {
                                self.tab = Tab::Movies;
                                self.grid_mode =
                                    !matches!(case.as_ref(), "movies" | "open-grid" | "return-hub");
                                self.prefs.split_letters = case == "split";
                                if case == "filtered-return" {
                                    self.genre = "Action".into();
                                    self.sort = 1;
                                }
                            }
                            "series" | "series-grid" => {
                                self.tab = Tab::Series;
                                self.grid_mode = case == "series-grid";
                            }
                            "saved" | "collections" | "collection-return" | "collection"
                            | "my-lists" | "new-list" => self.tab = Tab::Saved,
                            "episodes" | "episode-scroll" | "next" | "next-manual" | "cast"
                            | "seasons" | "season-page" => {
                                if let Some(t) = self.lib.shows.first() {
                                    self.open(t.clone())
                                }
                            }
                            "upscale" | "ultra" | "auto" | "stream" | "managed" | "plex-pip"
                            | "direct-info" | "host-eof" | "retry-stream" | "forced-error"
                            | "chapter-picker" | "episode-picker" | "episode-switch" | "timer"
                            | "manual-retry" | "output" | "subtitles" | "more" | "fallback"
                            | "markers" | "sound" | "shadow" | "shadow-on" | "resync"
                            | "limited" => {
                                self.prefs.prefer_direct =
                                    !matches!(case.as_ref(), "managed" | "limited");
                                if case == "limited" {
                                    self.prefs.stream_limit = stream::Limit::Hd720;
                                }
                                self.prefs.quality = match case.as_ref() {
                                    "ultra" => Mode::Ultra,
                                    "upscale" => Mode::High,
                                    "auto" => Mode::Auto,
                                    _ => Mode::Balanced,
                                };
                                if case != "stream"
                                    && let Some(t) =
                                        self.lib.ongoing.iter().find(|t| t.kind == "episode")
                                {
                                    if case == "host-eof" {
                                        self.prefs.autoplay = false;
                                    }
                                    self.play(t.clone());
                                    continue;
                                }
                                if let Some(t) = self.lib.movies.first() {
                                    self.play(t.clone())
                                }
                            }
                            "movie" | "person" | "trailer" | "retry-trailer" | "add-to-list" => {
                                if let Some(t) = self.lib.movies.first() {
                                    if case == "add-to-list" {
                                        self.edit_lists(t.clone());
                                    } else {
                                        self.open(t.clone());
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Message::Episodes(items, alternate) => {
                    if let Some(s) = alternate {
                        self.use_local(s, ctx);
                        if let (Some(s), Some(t)) = (&self.server, &self.detail) {
                            self.people.open(s, t);
                        }
                    }
                    self.season = self.detail.as_ref().map_or(0, |s| {
                        if s.kind == "season" {
                            s.season
                        } else {
                            details::episode_target(&s.key, &items, &self.lib.ongoing)
                                .map_or(0, |(e, _)| e.season)
                        }
                    });
                    self.episodes = items;
                    if let Some((dir, _)) = &self.qa
                        && (dir.ends_with("next") || dir.ends_with("next-manual"))
                        && let Some(ep) = self.episodes.first().cloned()
                    {
                        self.prefs.autoplay = dir.ends_with("next");
                        self.preload_next
                            .begin(Some(&ep), self.server.as_ref(), &self.episodes);
                        self.schedule_next(&ep);
                    }
                }
                Message::Start(mut play, alternate) => {
                    if let Some(s) = alternate {
                        self.use_local(s, ctx);
                    }
                    if self
                        .qa
                        .as_ref()
                        .is_some_and(|(path, _)| path.ends_with("fallback"))
                        && play.source == Source::DirectPlay
                        && let Some(s) = &self.server
                    {
                        play.path = format!("{}/library/parts/0/missing.mkv", s.base);
                    }
                    self.qa_play = true;
                    self.load = Some(*play);
                }
            }
        }
        if let Some(a) = &mut self.art {
            a.update(ctx)
        }
    }
    fn pick(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Open a video in Minova Cinema")
            .add_filter(
                "Video",
                &[
                    "mkv", "mp4", "webm", "avi", "mov", "m4v", "ts", "wmv", "mpg", "mpeg", "m2ts",
                ],
            )
            .pick_file()
        {
            self.local(path)
        }
    }
    fn local(&mut self, path: PathBuf) {
        if let Some(h) = &mut self.history {
            h.session = None;
        }
        let title = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let file = path.to_string_lossy().to_string();
        let offset = self.prefs.resume.get(&file).copied().unwrap_or(0.);
        self.cancel_job();
        self.load = Some(Playback {
            diagnostics: Default::default(),
            path: file,
            trailer_item: None,
            title,
            source: Source::Local,
            reason: "Local file".into(),
            item: None,
            trailer: false,
            offset,
        });
        self.qa_play = true;
    }
    fn open(&mut self, item: Title) {
        self.cancel_job();
        if let Some(previous) = self.detail.take() {
            if self.trail.len() == 8 {
                self.trail.remove(0);
            }
            self.trail.push(DetailPage {
                item: previous,
                people: std::mem::take(&mut self.people),
                episodes: std::mem::take(&mut self.episodes),
                season: self.season,
            });
        }
        self.season = 0;
        self.episodes.clear();
        if let Some(s) = self.server.as_ref() {
            self.people.open(s, &item);
        }
        if matches!(item.kind.as_str(), "show" | "season")
            && let Some(server) = self.server.clone()
        {
            let children = if item.kind == "season" {
                "children"
            } else {
                "allLeaves"
            };
            let path = format!("/library/metadata/{}/{children}", item.key);
            let live = self.qa.is_none();
            self.send_job(move |_, _| {
                let (items, alternate) = offline::read_with_lan(&server, live, |s| s.list(&path))?;
                Ok(Message::Episodes(items, alternate))
            });
        }
        self.detail = Some(item);
    }
    fn play_from_start(&mut self, t: Title) {
        let versions = self.prefs.editions.clone();
        let Some(s) = self.server.clone() else { return };
        let live = self.qa.is_none();
        let direct = self.prefs.prefer_direct;
        let limit = self.prefs.stream_limit;
        self.send_job(move |_, _| {
            let mut msg = actions::prepare_with(s, t, direct, false, live, limit, &versions)?;
            if let Message::Start(play, _) = &mut msg {
                play.offset = 0.;
                if let Some(t) = &mut play.item {
                    t.offset = 0.;
                }
            }
            Ok(msg)
        })
    }
    fn play(&mut self, t: Title) {
        let versions = self.prefs.editions.clone();
        let limit = self.prefs.stream_limit;
        if self
            .history
            .as_ref()
            .is_some_and(history::History::stopping)
        {
            self.after_stop = Some(t);
            return;
        }
        if t.kind == "show" {
            if let Some(server) = self.server.clone() {
                let ongoing = self.lib.ongoing.clone();
                let direct = self.prefs.prefer_direct;
                let live = self.qa.is_none();
                self.send_job(move |_, _| {
                    let path = format!("/library/metadata/{}/allLeaves", t.key);
                    let (episodes, alternate) =
                        offline::read_with_lan(&server, live, |s| s.list(&path))?;
                    let (episode, _) = details::episode_target(&t.key, &episodes, &ongoing)
                        .ok_or("No episodes available.")?;
                    let target = alternate.clone().unwrap_or(server);
                    let mut msg = actions::prepare_with(
                        target,
                        episode.clone(),
                        direct,
                        false,
                        live && alternate.is_none(),
                        limit,
                        &versions,
                    )?;
                    if alternate.is_some()
                        && let Message::Start(_, route) = &mut msg
                    {
                        *route = alternate;
                    }
                    Ok(msg)
                });
            }
            return;
        }
        let Some(server) = self.server.clone() else {
            return;
        };
        let prefer_direct = self.prefs.prefer_direct;
        let live = self.qa.is_none();
        self.send_job(move |_, _| {
            actions::prepare_with(server, t, prefer_direct, false, live, limit, &versions)
        });
    }
    fn back(&mut self) {
        if self.busy {
            self.lists.stop();
        }
        if self.tab == Tab::Settings && self.manual {
            self.cancel_job();
            self.clear_editor();
            return;
        }
        if self.people.back() {
            return;
        }
        if self.detail.is_none()
            && self.tab == Tab::Saved
            && (self.lists.back() || self.saved.back())
        {
            return;
        }
        if self.detail.is_none() && self.restore_location() {
            return;
        }
        self.people = Default::default();
        self.cancel_job();
        self.choices.clear();
        self.manual = false;
        self.token.clear();
        self.notice.clear();
        if self.detail.take().is_some() {
            self.episodes.clear();
            if let Some(page) = self.trail.pop() {
                self.people = page.people;
                self.season = page.season;
                self.episodes = page.episodes;
                self.detail = Some(page.item);
                if let Some(h) = &mut self.history {
                    h.refresh_soon();
                }
            }
        } else if self.grid_mode {
            self.grid_mode = false;
            self.genre.clear();
            self.sort = 0;
        } else {
            self.tab = Tab::Home;
            self.hero = 0;
        }
    }
    fn qa_frame(&mut self, ctx: &Context) {
        let Some((dir, start)) = &self.qa else { return };
        let elapsed = start.elapsed().as_millis();
        ctx.request_repaint_after(Duration::from_millis(40));
        #[cfg(feature = "qa")]
        if dir.ends_with("host-eof") && self.host_session.child && elapsed < 12000 {
            if self.qa_stage == 0
                && elapsed >= 1100
                && let Some(p) = &mut self.player
                && p.ready
                && p.frames > 5
                && p.duration > 10.
            {
                p.seek(p.duration - 1.5);
                self.qa_stage = 3;
            }
            return;
        }
        if dir.ends_with("avsync")
            && let Some(p) = &mut self.player
        {
            use std::io::Write;
            let at = [2600, 5400, 6700, 9200, 16200, 19100, 20100, 21300, 22400];
            if let Some(&due) = at.get(self.qa_stage as usize)
                && elapsed >= due
            {
                match self.qa_stage {
                    0 => p.seek(8.),
                    1 | 2 => p.toggle(),
                    3 => p.quality.select(Mode::Ultra),
                    4 => p.seek(3.),
                    5 => p.quality.select(Mode::Original),
                    6 => self.popout.enter(ctx),
                    7 => self.popout.restore(ctx),
                    _ => {
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                }
                self.qa_stage += 1;
            }
            if let Ok(mut log) = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join("av.csv"))
            {
                let _ = writeln!(
                    log,
                    "{elapsed},{},{},{},{},{},{},{},{},{},{}",
                    self.qa_stage,
                    p.get("time-pos"),
                    p.get("audio-pts"),
                    p.get("avsync"),
                    p.get("frame-drop-count"),
                    p.get("current-ao"),
                    p.get("pause"),
                    p.quality.active.name(),
                    p.frames,
                    p.get("seeking")
                );
            }
            if elapsed > 24500 {
                ctx.send_viewport_cmd(ViewportCommand::Close)
            }
            return;
        }
        if matches!(self.qa_stage, 0 | 3 | 4)
            && elapsed
                > if dir.ends_with("collection-return") {
                    4000
                } else if dir.ends_with("upscale")
                    || dir.ends_with("ultra")
                    || dir.ends_with("auto")
                {
                    11500
                } else {
                    2600
                }
            && !self.busy
            && (!self.qa_play
                || self.player.as_ref().is_some_and(|p| {
                    (p.ready
                        && !p.error
                        && p.frames
                            > if self
                                .current
                                .as_ref()
                                .is_some_and(|c| c.source == Source::PlexStream)
                            {
                                38
                            } else {
                                2
                            })
                        || (p.error && self.actions.exhausted() && !dir.ends_with("manual-retry"))
                })
                || elapsed
                    > if dir.ends_with("manual-retry") {
                        11000
                    } else {
                        85000
                    })
        {
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
            self.qa_stage = 1;
        }
        ctx.input(|i| {
            for event in &i.events {
                if let Event::Screenshot { image, .. } = event {
                    let bytes = image
                        .pixels
                        .iter()
                        .flat_map(|p| p.to_array())
                        .collect::<Vec<_>>();
                    let _ = image::save_buffer(
                        dir.join("frame.png"),
                        &bytes,
                        image.width() as u32,
                        image.height() as u32,
                        image::ColorType::Rgba8,
                    );
                    self.qa_stage = 2;
                }
            }
        });
        if self.qa_stage == 2 || elapsed > 93000 {
            if let Some(p) = &mut self.player {
                let _ = fs::write(
                    dir.join("video.log"),
                    format!(
                        "ready={} frames={} pos={} error={} renderer={} devices={} tracks={} scale={} cscale={} deband={} source={}x{} active={:?} render_ms={:.2} drops={} fallback={} shader_failed={} route={} shadow={}",
                        p.ready,
                        p.frames,
                        p.position,
                        p.error,
                        p.get("current-vo"),
                        p.get("audio-device-list/count"),
                        p.get("track-list/count"),
                        p.get("scale"),
                        p.get("cscale"),
                        p.get("deband"),
                        p.get("width"),
                        p.get("height"),
                        p.quality.active,
                        p.quality.render_ms,
                        p.quality.drops,
                        p.quality.fallback,
                        p.quality.shader_failed,
                        self.current.as_ref().map_or("-", |s| s.delivery_label()),
                        p.shadow.label()
                    ),
                );
            }
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
}
fn field(
    ui: &mut Ui,
    r: Rect,
    placeholder: &str,
    value: &mut String,
    password: bool,
    focus: bool,
) -> bool {
    fill(ui, r, 9, PANEL);
    let a = ui.put(
        r,
        TextEdit::singleline(value)
            .id_salt(placeholder)
            .hint_text(placeholder)
            .font(font(16., "body"))
            .frame(false)
            .margin(Margin::symmetric(13, 11))
            .password(password)
            .desired_width(r.width()),
    );
    if password && let Some(mut state) = TextEdit::load_state(ui.ctx(), a.id) {
        state.clear_undoer();
        TextEdit::store_state(ui.ctx(), a.id, state);
    }
    if focus {
        a.request_focus()
    }
    border(ui, r, 9, if a.has_focus() { CYAN } else { LINE });
    a.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
}
impl eframe::App for Preview {
    fn raw_input_hook(&mut self, _ctx: &Context, raw: &mut RawInput) {
        if self.updates.modal()
            || self.lists.modal()
            || self.profiles.switching
            || self.remap_shortcuts(_ctx, raw)
        {
            return;
        }
        if self.current.is_some() || self.next.is_some() {
            playback::navigation_input(_ctx, raw);
        }
        if self.current.is_none()
            && self.detail.is_none()
            && !self.grid_mode
            && self.next.is_none()
            && matches!(self.tab, Tab::Home | Tab::Movies | Tab::Series)
        {
            browse::page_key(_ctx, raw);
        }
        if let Some((dir, start)) = &self.qa {
            let elapsed = start.elapsed().as_millis();
            // The test window is hidden. Render keyboard focus for navigation assertions.
            if ["jump", "grid-settings", "grid-return", "filtered-return"]
                .iter()
                .any(|k| dir.ends_with(k))
            {
                raw.focused = true;
            }
            if self.qa_stage == 0
                && elapsed > 1340
                && (dir.ends_with("jump")
                    || dir.ends_with("filtered-return")
                    || dir.ends_with("grid-return")
                    || dir.ends_with("grid-settings"))
                && self.grid_mode
            {
                self.qa_stage = 3;
                raw.events.push(Event::Text("g".into()));
            }
            if self.qa_stage == 0
                && elapsed > 1400
                && ["sound", "output", "more", "subtitles", "timer"]
                    .iter()
                    .any(|name| dir.ends_with(name))
                && self.current.is_some()
            {
                self.menu = (if dir.ends_with("timer") {
                    "Sleep timer"
                } else if dir.ends_with("output") {
                    "Output"
                } else if dir.ends_with("more") {
                    "More"
                } else if dir.ends_with("subtitles") {
                    "Subtitles"
                } else {
                    "Audio"
                })
                .into();
                self.qa_stage = 3;
            }
            if self.qa_stage == 0
                && elapsed > 1200
                && self.host_session.child
                && self
                    .player
                    .as_ref()
                    .is_some_and(|p| p.ready && p.frames > 2)
                && (dir.ends_with("chapter-picker")
                    || dir.ends_with("episode-picker")
                    || dir.ends_with("episode-switch"))
            {
                let key = if dir.ends_with("chapter-picker") {
                    Key::K
                } else {
                    Key::E
                };
                raw.events.push(Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                });
                self.qa_stage = 3;
            }
            if self.qa_stage == 0
                && elapsed > 1470
                && dir.ends_with("markers")
                && self.current.is_some()
            {
                raw.events.push(Event::PointerMoved(pos2(591., 768.)));
                self.qa_stage = 3;
            }
            let picture = dir.ends_with("picture");
            if self.host_session.child
                && self.qa_stage == 0
                && dir.ends_with("host-back")
                && elapsed > 1850
                && self
                    .player
                    .as_ref()
                    .is_some_and(|p| p.ready && p.frames > 2)
            {
                self.qa_stage = 3;
                raw.events.push(Event::Key {
                    key: Key::Backspace,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                });
            }
            let click = |raw: &mut RawInput, x, y| {
                let pos = pos2(x, y);
                raw.events.push(Event::PointerMoved(pos));
                for pressed in [true, false] {
                    raw.events.push(Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    })
                }
            };
            if dir.ends_with("manual-retry") && self.qa_stage == 0 && self.actions.exhausted() {
                self.qa_stage = 6;
            } else if dir.ends_with("manual-retry")
                && self.qa_stage == 6
                && self.actions.exhausted()
                && self.player.as_ref().is_some_and(|p| p.error)
            {
                let b = _ctx.screen_rect().center();
                click(raw, b.x - 78., b.y + 88.);
                self.qa_stage = 3;
                eprintln!("QA event: pressed Retry");
            }
            if self.server.is_some() && self.qa_stage == 0 && elapsed > 1050 {
                let name = dir.file_name().unwrap().to_string_lossy();
                let small = raw.screen_rect.is_some_and(|r| r.width() < 1100.)
                    || _ctx.screen_rect().width() < 1100.;
                let point = match name.as_ref() {
                    "cast" | "seasons" | "season-page" => {
                        let label = if name == "cast" {
                            "Cast & Crew"
                        } else {
                            "Seasons"
                        };
                        _ctx.data(|d| d.get_temp::<Pos2>(Id::new(("qa-section", label))))
                            .map(|p| (p.x, p.y))
                    }
                    "network" => Some((if small { 780. } else { 1270. }, 392.)),
                    "filters" => Some((if small { 461. } else { 937. }, 131.)),
                    "my-lists" | "new-list" => Some((if small { 319. } else { 344. }, 183.)),
                    "sync-stay" => Some((if small { 436. } else { 610. }, 415.)),
                    "collections" | "collection" | "collection-return" => {
                        Some((if small { 221. } else { 257. }, 183.))
                    }
                    "open-grid" | "return-hub" => Some((if small { 660. } else { 1120. }, 59.)),
                    "ongoing" => Some((
                        if small { 282. } else { 349. },
                        if small { 432. } else { 563. },
                    )),
                    "shadow" | "shadow-on" => {
                        self.menu = "Shadow detail".into();
                        self.qa_stage = 3;
                        None
                    }
                    "resync" => {
                        raw.events.push(Event::Key {
                            key: Key::R,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: Default::default(),
                        });
                        self.qa_stage = 3;
                        None
                    }
                    _ => None,
                };
                if let Some((x, y)) = point {
                    click(raw, x, y);
                    self.qa_stage = 3;
                }
            }
            if dir.ends_with("collection-return") {
                if self.qa_stage == 3 && elapsed > 1570 {
                    click(raw, 132., 307.);
                    self.qa_stage = 5;
                } else if self.qa_stage == 5 && elapsed > 2180 {
                    raw.events.push(Event::PointerMoved(pos2(500., 430.)));
                    raw.events.push(Event::MouseWheel {
                        unit: MouseWheelUnit::Point,
                        delta: vec2(0., -470.),
                        modifiers: Default::default(),
                    });
                    self.qa_stage = 6;
                } else if self.qa_stage == 6 && elapsed > 2850 {
                    click(raw, 1256., 59.);
                    self.qa_stage = 7;
                } else if self.qa_stage == 7 && elapsed > 3310 && self.tab == Tab::Search {
                    click(raw, 95., 59.);
                    self.qa_stage = 4;
                    eprintln!("QA event: collection detour opened");
                }
            }
            if dir.ends_with("grid-return")
                || dir.ends_with("grid-settings")
                || dir.ends_with("filtered-return")
            {
                if self.qa_stage == 3 && elapsed > 1670 {
                    click(
                        raw,
                        _ctx.screen_rect().width()
                            - (_ctx.screen_rect().width() * 0.045)
                                .clamp(36., 110.)
                                .round()
                            - if dir.ends_with("grid-return") {
                                118.
                            } else {
                                18.
                            },
                        59.,
                    );
                    self.qa_stage = 5;
                } else if self.qa_stage == 5 && elapsed > 2150 {
                    if self.tab == Tab::Search || self.tab == Tab::Settings {
                        eprintln!("QA event: detour opened");
                        click(raw, 95., 59.);
                    }
                    self.qa_stage = 4;
                }
            }
            if self.qa_stage == 3 && elapsed > 1790 {
                if dir.ends_with("new-list") {
                    click(raw, _ctx.screen_rect().width() - 110., 183.);
                    self.qa_stage = 4;
                }
                if dir.ends_with("season-page")
                    && let Some(p) = _ctx.data(|d| d.get_temp::<Pos2>(Id::new("qa-season-card")))
                {
                    click(raw, p.x, p.y);
                    self.qa_stage = 4;
                }
                if dir.ends_with("return-hub") {
                    click(raw, 104., 128.);
                    self.qa_stage = 4
                }
                if dir.ends_with("collection") {
                    click(raw, 132., 307.);
                    self.qa_stage = 4
                }
                if dir.ends_with("shadow-on") {
                    click(raw, 1156., 582.);
                    self.qa_stage = 4
                }
            }
            if self.qa_stage == 0
                && elapsed > 1200
                && self.tab == Tab::Settings
                && dir.ends_with("toggle")
            {
                let pos = pos2(333., 310.);
                raw.events.push(Event::PointerMoved(pos));
                for pressed in [true, false] {
                    raw.events.push(Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    })
                }
                self.qa_stage = 3;
            }
            if self.qa_stage == 0 && elapsed > 1460 && dir.ends_with("direct-info") {
                self.menu = "Playback info".into();
                self.qa_stage = 3;
            }
            if (self.qa_stage == 0
                && elapsed > 1150
                && (picture
                    || dir.ends_with("pip")
                    || dir.ends_with("restore")
                    || dir.ends_with("plex-pip")))
                || (self.qa_stage == 3 && elapsed > 1950 && dir.ends_with("restore"))
            {
                self.qa_stage = if self.qa_stage == 0 { 3 } else { 4 };
                let key = if picture { Key::V } else { Key::P };
                for pressed in [true, false] {
                    raw.events.push(Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: Default::default(),
                    });
                }
            }
        }
        if let Some((dir, start)) = &self.qa
            && self.server.is_some()
            && self.qa_stage == 0
            && start.elapsed().as_millis() > 1450
            && (dir.ends_with("scroll")
                || dir.ends_with("home-scroll")
                || dir.ends_with("storage")
                || dir.ends_with("picture-page")
                || dir.ends_with("library-page")
                || dir.ends_with("episode-scroll"))
        {
            self.qa_stage = 3;
            raw.events.push(Event::PointerMoved(pos2(500., 430.)));
            raw.events.push(Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0., -520.),
                modifiers: Default::default(),
            });
        }
    }
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        if self.poll_host(ctx) {
            return;
        }
        self.windows_tick(ctx, frame);
        self.messages(ctx);
        if !self.host_session.child && self.qa.is_none() {
            self.cache_tick(ctx);
        }
        if let Some(msg) = self.saved.poll(ctx) {
            self.notice = msg;
        }
        self.action_results(ctx);
        #[cfg(feature = "qa")]
        if let Some((dir, start)) = &mut self.qa
            && dir.ends_with("person")
            && self.qa_stage == 0
            && let Some(server) = &self.server
            && self.people.open_first(server)
        {
            self.qa_stage = 3;
            *start = Instant::now();
        }
        #[cfg(feature = "qa")]
        if self
            .qa
            .as_ref()
            .is_some_and(|(dir, _)| dir.ends_with("trailer") || dir.ends_with("retry-trailer"))
            && self.qa_stage == 0
            && let Some(t) = self.people.trailer().cloned()
        {
            self.qa_stage = 3;
            self.play_trailer(t);
        }
        if !self.host_session.child {
            self.update_history(ctx);
        }
        if !self
            .history
            .as_ref()
            .is_some_and(history::History::stopping)
            && let Some(t) = self.after_stop.take()
        {
            self.play(t)
        }
        if self.current.is_none()
            && !self.host_session.child
            && !self.updates.modal()
            && !self.lists.modal()
            && !self.profiles.switching
        {
            if ctx.input(|i| i.key_pressed(Key::F11)) {
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(
                    !ctx.input(|i| i.viewport().fullscreen.unwrap_or(false)),
                ))
            }
            if let Some(path) =
                ctx.input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()))
                && path.is_file()
            {
                self.local(path)
            }
            if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::O)) {
                self.pick()
            }
            if ctx.input(|i| {
                i.key_pressed(Key::Escape)
                    || (i.key_pressed(Key::Backspace)
                        && (self.next.is_some() || !ctx.wants_keyboard_input()))
                    || i.pointer.button_pressed(PointerButton::Extra1)
            }) {
                if ctx.memory(|m| m.any_popup_open()) {
                    ctx.memory_mut(|m| m.close_popup())
                } else if self.next.take().is_none() {
                    self.back()
                } else {
                    self.cinema.sleep = Default::default();
                    self.host_session.continue_fullscreen = None;
                    self.lists.stop();
                }
            }
        }
        if !self.host_session.child
            && let Some(request) = self.load.take()
        {
            self.start_host(ctx, request);
            return;
        }
        if let Some(mut request) = self.load.take() {
            let recovering = self.current.is_some();
            if let Some((dir, _)) = &self.qa {
                let name = dir.file_name().unwrap().to_string_lossy();
                if let Some(s) = &self.server
                    && ((name == "manual-retry" && self.qa_stage == 0)
                        || name == "forced-error"
                        || (name == "retry-stream" && !self.actions.stream_retried()))
                {
                    request.path = format!("{}/library/parts/0/missing.mkv", s.base);
                }
                if name == "retry-trailer" && !recovering {
                    request.path.clear();
                }
                eprintln!(
                    "QA attempt: source={} retry={} offset={:.1}",
                    request.delivery_label(),
                    recovering,
                    request.offset
                );
            }
            let offset = request.offset;
            if self.player.is_none() {
                self.player = video::Player::new(frame, false)
            }
            if let Some(p) = &mut self.player {
                let auth = self
                    .server
                    .as_ref()
                    .filter(|_| matches!(request.source, Source::DirectPlay | Source::PlexStream))
                    .map(|s| (s.token.as_str(), s.id.as_str()));
                let offset = if self.qa.is_some() {
                    if !self
                        .qa
                        .as_ref()
                        .is_some_and(|(path, _)| path.ends_with("avsync"))
                    {
                        p.set("aid", "no");
                    }
                    if auth.is_some() && !request.trailer && !recovering {
                        345.
                    } else {
                        offset
                    }
                } else {
                    offset
                };
                if p.guard.recovering {
                    self.prefs.quality = Mode::Balanced;
                }
                if self
                    .host_session
                    .continue_fullscreen
                    .unwrap_or(self.prefs.fullscreen)
                    && !recovering
                {
                    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true))
                }
                p.set(
                    "sub-scale",
                    &(self.prefs.subtitle_size.clamp(75, 150) as f32 / 100.).to_string(),
                );
                p.quality.select(self.prefs.quality);
                let volume = if recovering {
                    p.volume
                } else {
                    self.prefs.volume.unwrap_or(75.)
                };
                request.offset = offset;
                if request.trailer && request.path.is_empty() {
                    p.error = true;
                    p.finished = false;
                    p.ready = false;
                    p.frames = 0;
                    p.position = offset;
                    p.volume = volume;
                } else {
                    p.start(&request.path, auth, offset, volume);
                }
                self.controls
                    .begin(&mut self.prefs.controls, &request, self.server.as_ref(), p);
                self.tuning.begin(&mut self.prefs.tuning, p, &request);
                self.markers
                    .begin(self.server.as_ref(), request.item.as_ref(), ctx);
                self.current = Some(request);
                self.last_pointer = Instant::now();
                self.notice.clear();
            } else {
                if let Some(h) = &mut self.history {
                    h.session = None
                }
                self.notice =
                    "Could not initialize libmpv. Check the runtime and graphics driver.".into()
            }
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(INK))
            .show(ctx, |ui| {
                let r = ui.max_rect();
                if self.current.is_some() {
                    if self.windows.stop_requested() {
                        self.leave_player(ui);
                    } else {
                        self.playback(ui, r);
                        self.player_actions(ui);
                    }
                    self.player_tick(ctx);
                } else if self.host_session.child {
                    self.player_start_failed(ctx);
                } else {
                    self.actions.reset_player();
                    if self.server.is_none() {
                        self.welcome(ui, r)
                    } else if self.next.is_some() {
                        self.up_next(ui, r)
                    } else {
                        self.browse(ui, r);
                    }
                    if !self.notice.is_empty() {
                        let b = boxat(36., r.bottom() - 58., (r.width() - 72.).min(650.), 46.);
                        fill(ui, b, 10, PANEL);
                        lines(
                            ui,
                            b.min + vec2(14., 11.),
                            &self.notice,
                            b.width() - 53.,
                            1,
                            15.,
                            WHITE,
                            "semibold",
                        );
                        if tool(
                            ui,
                            b.right_center() - vec2(22., 0.),
                            CLOSE,
                            "Dismiss",
                            false,
                        ) {
                            self.notice.clear()
                        }
                    }
                    window(ui, r, true);
                }
            });
        if !self.host_session.child {
            self.list_dialog(ctx);
            self.profile_dialog(ctx);
            self.update_dialog(ctx);
        }
        if self.busy || self.load.is_some() {
            ctx.request_repaint_after(Duration::from_millis(32));
        }
        if !self.host_session.returning {
            self.qa_frame(ctx);
        }
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.windows_close();
        self.save_position();
        self.stop_reporting();
        let saved = self.history.as_ref().is_none_or(history::History::flush);
        self.player.take();
        self.end_stream(true);
        self.finish_host(saved);
    }
}
fn main() -> eframe::Result {
    let launch = if std::env::args().nth(1).as_deref() == Some("--playback-host") {
        match host::receive() {
            Some(msg) => Some(msg),
            None => std::process::exit(2),
        }
    } else {
        None
    };
    if let Some(mode) = std::env::args().find_map(|s| match s.as_str() {
        "--gpu-probe=High" => Some(Mode::High),
        "--gpu-probe=Ultra" => Some(Mode::Ultra),
        _ => None,
    }) {
        return quality::run_probe(mode);
    }
    let id: Vec<u16> = "com.minova.cinema.desktop\0".encode_utf16().collect();
    unsafe {
        windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(id.as_ptr());
    }
    let icon = image::load_from_memory(include_bytes!("../assets/minova-cinema.ico"))
        .ok()
        .map(|img| {
            let img = img.into_rgba8();
            IconData {
                width: img.width(),
                height: img.height(),
                rgba: img.into_raw(),
            }
        });
    let small = cfg!(feature = "qa")
        && std::env::args().any(|a| a.starts_with("--qa="))
        && std::env::args().any(|a| a == "--small");
    let mut viewport = ViewportBuilder::default()
        .with_app_id("com.minova.cinema.desktop")
        .with_title("Minova Cinema")
        .with_inner_size(if small { [940., 600.] } else { [1440., 860.] })
        .with_min_inner_size([940., 600.])
        .with_decorations(false)
        .with_drag_and_drop(true);
    if let Some(icon) = icon {
        viewport = viewport.with_icon(icon)
    }
    if let Some(info) = &launch {
        viewport = info.viewport(viewport);
    }
    eframe::run_native(
        "Minova Cinema",
        eframe::NativeOptions {
            viewport,
            centered: launch.is_none(),
            persist_window: false,
            renderer: eframe::Renderer::Glow,
            ..Default::default()
        },
        Box::new(move |cc| Ok(Box::new(Preview::new(cc, launch)))),
    )
}
#[cfg(test)]
mod preference_tests {
    use super::*;
    #[test]
    fn prefer_direct_defaults_on_and_persists_off() {
        let mut prefs: Preferences = serde_json::from_str(r#"{"volume":77.0}"#).unwrap();
        assert!(prefs.prefer_direct);
        prefs.prefer_direct = false;
        let saved = serde_json::to_string(&prefs).unwrap();
        let restored: Preferences = serde_json::from_str(&saved).unwrap();
        assert!(!restored.prefer_direct);
        assert_eq!(restored.volume, Some(77.));
    }
}
