//! Ordered Plex playback notifications. Only actual Plex sessions enter this queue.
//! A separate channel keeps navigation from cancelling a pending stop.
use super::*;
use std::{
    path::Path,
    sync::mpsc::{Receiver, Sender},
};

fn journal(server: &Server) -> PathBuf {
    plex::dir()
        .join("progress")
        .join(offline::artwork_scope(server))
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut files = vec![];
    let Ok(items) = fs::read_dir(dir) else {
        return files;
    };
    for entry in items.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) == Some("pending")
            && p.file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
            && entry.file_type().is_ok_and(|f| f.is_file())
        {
            files.push(p);
        }
    }
    files
}

fn destination(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{}.pending", offline::digest(&[key])))
}

#[derive(Serialize, Deserialize)]
struct Pending {
    scope: String,
    report: Report,
}

fn lock(dir: &Path, name: &str) -> Option<fs::File> {
    fs::create_dir_all(dir).ok()?;
    let guard = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join(name))
        .ok()?;
    if name == "replay.lock" {
        guard.try_lock().ok()?;
    } else {
        guard.lock().ok()?;
    }
    Some(guard)
}

fn read_report(path: &Path) -> Option<Report> {
    let Pending { scope, report: r } = cache::read(path)?;
    if path.parent()?.file_name()?.to_str()? != scope {
        return None;
    }
    (r.duration > 0
        && r.time <= r.duration
        && !r.key.is_empty()
        && r.key.bytes().all(|c| c.is_ascii_digit())
        && destination(path.parent()?, &r.key) == path)
        .then_some(r)
}

fn checkpoint(dir: &Path, r: &Report) -> Option<()> {
    if r.key.is_empty() || !r.key.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let _guard = lock(dir, "write.lock")?;
    let path = destination(dir, &r.key);
    if read_report(&path).is_none_or(|old| !newer(&old, r)) {
        cache::write(
            &path,
            &Pending {
                scope: dir.file_name()?.to_str()?.into(),
                report: r.clone(),
            },
        )?;
    }
    Some(())
}
fn newer(a: &Report, b: &Report) -> bool {
    (a.recorded, a.state == State::Stopped) > (b.recorded, b.state == State::Stopped)
}
fn acknowledge(dir: &Path, r: &Report) {
    let path = destination(dir, &r.key);
    if path.exists()
        && let Some(_guard) = lock(dir, "write.lock")
        && read_report(&path).is_some_and(|old| !newer(&old, r))
    {
        let _ = fs::remove_file(path);
    }
}

#[derive(Default)]
struct RetrySummary {
    pending: usize,
    conflicts: usize,
    keys: Vec<String>,
}

#[derive(PartialEq, Debug)]
enum Resolution {
    Remote,
    Confirmed,
    Replay,
}

// PMS timestamps have second precision. Never move a newer remote playhead
// backwards, resurrect a completed title or scrobble a replaced edition.
fn resolve(r: &Report, t: &Title) -> Resolution {
    if r.key != t.key
        || (!r.guid.is_empty() && r.guid != t.guid)
        || (t.duration > 0. && (t.duration * 1000. - r.duration as f64).abs() > 3000.)
    {
        return Resolution::Remote;
    }
    if (r.ended && t.watched) || (!r.ended && (t.offset * 1000. - r.time as f64).abs() < 500.) {
        return Resolution::Confirmed;
    }
    if t.last_viewed > r.recorded / 1000 || t.watched != r.watched {
        return Resolution::Remote;
    }
    Resolution::Replay
}

fn retry(dir: &Path, s: &Server) -> RetrySummary {
    let mut summary = RetrySummary::default();
    let paths = entries(dir);
    if paths.is_empty() {
        return summary;
    }
    let Some(_replay) = lock(dir, "replay.lock") else {
        summary.pending = paths.len();
        return summary;
    };
    for path in paths {
        let Some(mut r) = read_report(&path) else {
            continue;
        };
        let Ok(current) = s.details(&r.key) else {
            continue;
        };
        if read_report(&path).is_none_or(|v| newer(&v, &r)) {
            continue;
        }
        match resolve(&r, &current) {
            Resolution::Remote => summary.conflicts += 1,
            Resolution::Confirmed => (),
            Resolution::Replay => {
                // Never reinstate a phantom playing session. A watched EOF was
                // already filtered above; send() rechecks after the timeline.
                r.state = State::Stopped;
                if r.send(s).is_err() {
                    break;
                }
            }
        }
        acknowledge(dir, &r);
        summary.keys.push(r.key);
    }
    summary.pending = entries(dir).len();
    summary
}

// An earlier in-flight catalog refresh can still be active while the player
// process starts or exits. Share a cross-process replay lock on EOF. If a
// retry owns it, leave our stop queued for the next reconciliation.
fn deliver(report: &Report, server: &Server, dir: Option<&Path>) -> plex::Result<()> {
    let _exclusive = if report.ended
        && let Some(dir) = dir
    {
        let Some(guard) = lock(dir, "replay.lock") else {
            return Err("Playback progress is waiting for Plex sync.");
        };
        Some(guard)
    } else {
        None
    };
    let result = report.send(server);
    if let Some(dir) = dir {
        if result.is_ok() {
            acknowledge(dir, report);
        } else if checkpoint(dir, report).is_none() {
            return Err("Couldn’t save playback progress on this PC or Plex.");
        }
    }
    result
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum State {
    Playing,
    Paused,
    Stopped,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Report {
    recorded: u64,
    watched: bool,
    guid: String,
    key: String,
    state: State,
    time: u64,
    duration: u64,
    ended: bool,
}
impl Report {
    fn send(&self, server: &Server) -> plex::Result<()> {
        if self.key.is_empty() || !self.key.bytes().all(|c| c.is_ascii_digit()) {
            return Err("Missing Plex item ID.");
        }
        let state = match self.state {
            State::Playing => "playing",
            State::Paused => "paused",
            State::Stopped => "stopped",
        };
        let path = format!(
            "/:/timeline?ratingKey={0}&key=%2Flibrary%2Fmetadata%2F{0}&state={state}&time={1}&duration={2}&identifier=com.plexapp.plugins.library",
            self.key, self.time, self.duration
        );
        if let Err(err) = server.notify(&path) {
            if self.state != State::Stopped {
                return Err(err);
            }
            // Retry the final timeline only. A scrobble must never be replayed blindly.
            std::thread::sleep(Duration::from_millis(150));
            server.notify(&path)?;
        }
        // PMS normally marks the item watched itself. Don't increment its play
        // count again. Only repair a missing watched flag on actual EOF.
        if self.ended && !server.details(&self.key)?.watched {
            server.notify(&format!(
                "/:/scrobble?key={}&identifier=com.plexapp.plugins.library",
                self.key
            ))?;
        }
        Ok(())
    }
}
pub struct Session {
    pub item: Title,
    last: Option<(Instant, State, f64)>,
}
impl Session {
    pub fn new(item: Title) -> Self {
        Self { item, last: None }
    }
    fn sample(
        &mut self,
        now: Instant,
        position: f64,
        duration: f64,
        state: State,
        eof: bool,
    ) -> Option<Report> {
        let duration = if duration > 0. {
            duration
        } else {
            self.item.duration
        };
        if !duration.is_finite() || duration <= 0. || !position.is_finite() {
            return None;
        }
        let pos = position.clamp(0., duration);
        // An early end on a broken network stream must never count as a full watch.
        let ended = eof && state == State::Stopped && pos >= duration - 3. && pos >= duration * 0.9;
        if let Some((then, prev, old)) = self.last {
            let elapsed = now.duration_since(then).as_secs_f64();
            let expected = if prev == State::Playing { elapsed } else { 0. };
            let seek = (pos - old - expected).abs() > 1.5
                || (state == State::Paused && (pos - old).abs() > 0.25);
            if prev == state
                && elapsed < if state == State::Paused { 30. } else { 5. }
                && !(seek && elapsed >= 0.35)
            {
                return None;
            }
        }
        self.last = Some((now, state, pos));
        let duration = (duration * 1000.).round() as u64;
        Some(Report {
            recorded: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
            watched: self.item.watched,
            guid: self.item.guid.clone(),
            key: self.item.key.clone(),
            state,
            time: if ended {
                duration
            } else {
                (pos * 1000.).round() as u64
            },
            duration,
            ended,
        })
    }
}
enum Work {
    Notify(Report),
    Handoff(Report, Sender<plex::Result<()>>),
    Drain(Sender<bool>),
}
enum Outcome {
    Stopped(String),
    Failed(&'static str),
}
pub struct History {
    queue: Option<PathBuf>,
    pub(super) unsynced: usize,
    pub(super) conflicts: usize,
    tx: Sender<Work>,
    rx: Receiver<Outcome>,
    pub session: Option<Session>,
    read: Option<Receiver<Refresh>>,
    due: Instant,
    focus: bool,
    pending: usize,
    updated: Vec<String>,
}
struct Refresh {
    queue: RetrySummary,
    alternate: Option<Server>,
    ongoing: plex::Result<Vec<Title>>,
    items: Vec<Title>,
}
impl History {
    pub fn new(server: Server, ctx: &Context) -> Self {
        let (tx, queue) = mpsc::channel();
        let (results, rx) = mpsc::channel();
        let journal = (!cfg!(test)).then(|| journal(&server));
        let pending_path = journal.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut last_stop_saved = false;
            while let Ok(job) = queue.recv() {
                match job {
                    Work::Notify(report) => {
                        let result = deliver(&report, &server, pending_path.as_deref());
                        if let Err(e) = result {
                            let _ = results.send(Outcome::Failed(e));
                            ctx.request_repaint();
                        }
                        if report.state == State::Stopped {
                            last_stop_saved = result.is_ok();
                            let _ = results.send(Outcome::Stopped(report.key));
                            ctx.request_repaint();
                        }
                    }
                    Work::Handoff(report, ack) => {
                        let _ = ack.send(deliver(&report, &server, pending_path.as_deref()));
                        ctx.request_repaint();
                    }
                    Work::Drain(ack) => {
                        let _ = ack.send(last_stop_saved);
                    }
                }
            }
        });
        Self {
            unsynced: journal.as_ref().map_or(0, |dir| entries(dir).len()),
            conflicts: 0,
            queue: journal,
            tx,
            rx,
            session: None,
            read: None,
            due: Instant::now(),
            focus: true,
            pending: 0,
            updated: vec![],
        }
    }
    pub fn start(&mut self, item: Title) {
        self.read = None;
        self.session = Some(Session::new(item));
    }
    // The host died without sending its own final timeline. A heartbeat
    // never counts as EOF, even if it is close to the end of the video.
    pub(super) fn interrupted(&mut self, item: Title, pos: f64, duration: f64) {
        let mut session = Session::new(item);
        if let Some(report) = session.sample(Instant::now(), pos, duration, State::Stopped, false)
            && self.submit(report)
        {
            self.pending += 1;
        }
    }

    pub fn position(&mut self, p: &video::Player, stop: bool) -> Option<Title> {
        let session = self.session.as_mut()?;
        // A replacement stream can fail before its first frame. Close the
        // original session only if playback really began, at its saved offset.
        if (p.error || !p.ready || p.frames == 0) && (!stop || session.last.is_none()) {
            if stop {
                self.session = None
            }
            return None;
        }
        let state = if stop {
            State::Stopped
        } else if p.paused {
            State::Paused
        } else {
            State::Playing
        };
        let Some(report) = session.sample(
            Instant::now(),
            p.position,
            p.duration,
            state,
            p.finished && !p.error,
        ) else {
            if stop {
                self.session = None
            }
            return None;
        };
        let finished = report.ended;
        let offset = report.time as f64 / 1000.;
        self.submit(report);
        if !stop {
            return None;
        }
        self.pending += 1;
        let mut item = self.session.take()?.item;
        if !item.show_key.is_empty() {
            self.changed(item.show_key.clone());
        }
        item.watched |= finished;
        item.offset = if finished { 0. } else { offset };
        Some(item)
    }
    fn submit(&self, report: Report) -> bool {
        // A prior network call can outlive the 7s shutdown grace period.
        // Commit the final sample before enqueueing it behind those calls.
        if report.state == State::Stopped
            && let Some(dir) = &self.queue
        {
            let _ = checkpoint(dir, &report);
        }
        self.tx.send(Work::Notify(report)).is_ok()
    }
    pub(super) fn handoff(
        &mut self,
        position: f64,
        duration: f64,
    ) -> Option<Receiver<plex::Result<()>>> {
        let session = self.session.as_mut()?;
        // Bypass the periodic heartbeat window and acknowledge only this paused position.
        session.last = None;
        let report = session.sample(Instant::now(), position, duration, State::Paused, false)?;
        let (ack, rx) = mpsc::channel();
        self.tx.send(Work::Handoff(report, ack)).ok()?;
        Some(rx)
    }
    pub(super) fn changed(&mut self, key: String) {
        self.read = None;
        if !self.updated.contains(&key) {
            self.updated.push(key);
        }
        self.refresh_soon();
    }
    pub fn stopping(&self) -> bool {
        self.pending > 0
    }
    // A transient failure mid-playback needn't alarm the user if the final
    // position was saved. A timeout is unconfirmed, never a successful sync.
    pub fn flush(&self) -> bool {
        if self.pending == 0 {
            return true;
        }
        let (ack, rx) = mpsc::channel();
        let _ = self.tx.send(Work::Drain(ack));
        rx.recv_timeout(Duration::from_secs(7)).unwrap_or(false)
    }
    pub fn refresh_soon(&mut self) {
        self.due = Instant::now()
    }
}
const REFRESH_FAILED: &str = "Plex sync failed. Retry in Settings.";

fn update_sync(
    success: bool,
    last: &mut Option<std::time::SystemTime>,
    failed: &mut bool,
    notice: &mut String,
) {
    if success {
        *last = Some(std::time::SystemTime::now());
        if notice == REFRESH_FAILED {
            notice.clear();
        }
    } else if !*failed && notice.is_empty() {
        *notice = REFRESH_FAILED.into();
    }
    *failed = !success;
}

fn apply_progress(dst: &mut Title, t: &Title) {
    dst.offset = t.offset;
    dst.watched = t.watched;
    dst.last_viewed = dst.last_viewed.max(t.last_viewed);
    // Hub responses can omit episode totals. Preserve known counts until Plex sends a replacement.
    dst.remaining = t.remaining.or(dst.remaining);
}

fn refresh_items(server: &Server, mut keys: Vec<String>) -> Vec<Title> {
    keys.retain(|key| !key.is_empty() && key.bytes().all(|c| c.is_ascii_digit()));
    keys.sort();
    keys.dedup();
    let mut items = keys
        .iter()
        .filter_map(|k| server.details(k).ok())
        .collect::<Vec<_>>();
    // A handoff or a sparse item may only provide the episode key initially.
    let parents = items
        .iter()
        .map(|t| t.show_key.as_str())
        .filter(|key| {
            !key.is_empty()
                && key.bytes().all(|c| c.is_ascii_digit())
                && !keys.iter().any(|k| k == *key)
        })
        .collect::<std::collections::BTreeSet<_>>();
    let shows = parents
        .into_iter()
        .filter_map(|k| server.details(k).ok())
        .collect::<Vec<_>>();
    items.extend(shows);
    items
}

fn episode_path(detail: &Title) -> Option<String> {
    let child = match detail.kind.as_str() {
        "show" => "allLeaves",
        "season" => "children",
        _ => return None,
    };
    (!detail.key.is_empty() && detail.key.bytes().all(|c| c.is_ascii_digit()))
        .then(|| format!("/library/metadata/{}/{child}", detail.key))
}

impl Preview {
    pub fn update_history(&mut self, ctx: &Context) {
        let Some(history) = &mut self.history else {
            return;
        };
        while let Ok(result) = history.rx.try_recv() {
            match result {
                Outcome::Failed(e) => self.notice = e.into(),
                Outcome::Stopped(key) => {
                    history.pending = history.pending.saturating_sub(1);
                    history.changed(key);
                }
            }
        }
        let focused = ctx.input(|i| i.focused);
        if focused && !history.focus {
            history.refresh_soon()
        }
        history.focus = focused;
        if self.current.is_some() || self.busy || history.pending > 0 {
            return;
        }
        if let Some(channel) = &history.read {
            match channel.try_recv() {
                Ok(refresh) => {
                    history.read = None;
                    history.unsynced = refresh.queue.pending;
                    history.conflicts += refresh.queue.conflicts;
                    update_sync(
                        refresh.ongoing.is_ok(),
                        &mut self.last_sync,
                        &mut self.sync_failed,
                        &mut self.notice,
                    );
                    if let Ok(ongoing) = refresh.ongoing {
                        history.updated.clear();
                        self.disco = Default::default();
                        self.movies_cache = Default::default();
                        self.series_cache = Default::default();
                        self.lib.ongoing = ongoing;
                        for t in refresh.items.iter().chain(&self.lib.ongoing) {
                            for dst in self
                                .lib
                                .movies
                                .iter_mut()
                                .chain(&mut self.lib.shows)
                                .chain(&mut self.episodes)
                                .chain(&mut self.detail)
                            {
                                if dst.key == t.key {
                                    apply_progress(dst, t);
                                }
                            }
                            // A season detail page can sit above a cached series page.
                            // Returning to it must preserve the new counts and resume point.
                            for page in &mut self.trail {
                                for dst in std::iter::once(&mut page.item).chain(&mut page.episodes)
                                {
                                    if dst.key == t.key {
                                        apply_progress(dst, t);
                                    }
                                }
                            }
                        }
                    }
                    if self.prefs.cache.library
                        && self.qa.is_none()
                        && !self.sync_failed
                        && let Some(s) = self.server.as_ref()
                    {
                        self.cache.snapshot(s, &self.lib, ctx);
                    }
                    if let Some(local) = refresh.alternate {
                        let lan = offline::is_lan(&local);
                        self.use_local(local, ctx);
                        self.notice = if lan {
                            "Reconnected to Plex over your local network."
                        } else {
                            "Reconnected to Plex."
                        }
                        .into();
                        return;
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    history.read = None;
                    update_sync(
                        false,
                        &mut self.last_sync,
                        &mut self.sync_failed,
                        &mut self.notice,
                    );
                }
                Err(mpsc::TryRecvError::Empty) => {
                    // A worker exiting before it sends a response cannot wake the UI.
                    ctx.request_repaint_after(Duration::from_secs(1));
                    return;
                }
            }
        }
        let now = Instant::now();
        if now < history.due {
            ctx.request_repaint_after(history.due - now);
            return;
        }
        let Some(server) = self.server.clone() else {
            return;
        };
        // A refresh can be interrupted by playback. Retain the queue until a result is applied.
        let mut keys = history.updated.clone();
        if let Some(t) = &self.detail {
            keys.push(t.key.clone());
            if t.kind == "season" {
                keys.push(t.show_key.clone());
            }
        }
        let episodes_path = self.detail.as_ref().and_then(episode_path);
        let previous = self
            .lib
            .ongoing
            .iter()
            .map(|t| (t.key.clone(), t.show_key.clone()))
            .collect::<Vec<_>>();
        let (tx, rx) = mpsc::channel();
        let journal = history.queue.clone();
        history.read = Some(rx);
        ctx.request_repaint_after(Duration::from_secs(1));
        history.due = now + Duration::from_secs(30);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let (mut ongoing, alternate) =
                match offline::read_with_lan(&server, true, Server::continuing) {
                    Ok((row, alt)) => (Ok(row), alt),
                    Err(e) => (Err(e), None),
                };
            let server = alternate.as_ref().unwrap_or(&server);
            let mut items = Vec::new();
            let mut queue = RetrySummary::default();
            if let Some(dir) = journal {
                // Older servers may not expose either Continue Watching endpoint.
                // Reconciliation itself verifies the item directly before writing.
                queue = retry(&dir, server);
                if !queue.keys.is_empty() {
                    keys.extend(queue.keys.iter().cloned());
                    ongoing = server.continuing();
                }
            }
            if let Ok(row) = &ongoing {
                for (key, parent) in &previous {
                    if !row.iter().any(|t| &t.key == key) {
                        keys.extend([key.clone(), parent.clone()]);
                    }
                }
                for t in row {
                    if !t.show_key.is_empty() && !previous.iter().any(|(key, _)| key == &t.key) {
                        keys.push(t.show_key.clone());
                    }
                }
                items = refresh_items(server, keys);
                if let Some(path) = episodes_path
                    && let Ok(episodes) = server.list(&path)
                {
                    items.extend(episodes.into_iter().filter(|e| e.kind == "episode"));
                }
            }
            let _ = tx.send(Refresh {
                queue,
                alternate,
                ongoing,
                items,
            });
            ctx.request_repaint();
        });
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };
    #[test]
    fn replay_preserves_newer_remote_position_and_changed_editions() {
        let mut r = session()
            .sample(Instant::now(), 37., 100., State::Stopped, false)
            .unwrap();
        let mut t = Title {
            key: "42".into(),
            duration: 100.,
            ..Default::default()
        };
        assert_eq!(resolve(&r, &t), Resolution::Replay);
        t.last_viewed = r.recorded / 1000 + 1;
        assert_eq!(resolve(&r, &t), Resolution::Remote);
        t.last_viewed = 0;
        t.watched = true;
        assert_eq!(resolve(&r, &t), Resolution::Remote);
        r.ended = true;
        assert_eq!(resolve(&r, &t), Resolution::Confirmed);
        r.guid = "old-edition".into();
        assert_eq!(resolve(&r, &t), Resolution::Remote);
    }

    #[test]
    fn pending_coalesces_and_replay_does_not_duplicate_a_watched_eof() {
        let mut unique = [0; 8];
        getrandom::getrandom(&mut unique).unwrap();
        let dir =
            std::env::temp_dir().join(format!("preview-journal-{:x}", u64::from_ne_bytes(unique)));
        let mut r = session()
            .sample(Instant::now(), 100., 100., State::Stopped, true)
            .unwrap();
        checkpoint(&dir, &r).unwrap();
        r.recorded -= 1;
        r.ended = false;
        checkpoint(&dir, &r).unwrap();
        acknowledge(&dir, &r);
        assert_eq!(entries(&dir).len(), 1);
        let (s, http) = mock(vec![
            r#"{"MediaContainer":{"Metadata":[{"ratingKey":"42","viewCount":1}]}}"#,
        ]);
        let summary = retry(&dir, &s);
        assert_eq!(summary.pending, 0);
        assert_eq!(summary.keys, vec!["42"]);
        assert_eq!(http.join().unwrap().len(), 1);
        r.time = 22000;
        r.state = State::Playing;
        checkpoint(&dir, &r).unwrap();
        let (s, http) = mock(vec![
            r#"{"MediaContainer":{"Metadata":[{"ratingKey":"42","viewCount":0}]}}"#,
            "",
        ]);
        let summary = retry(&dir, &s);
        assert_eq!(summary.pending, 0);
        assert_eq!(summary.keys, vec!["42"]);
        let requests = http.join().unwrap();
        assert!(requests[1].contains("state=stopped&time=22000"));
        assert!(retry(&dir, &s).keys.is_empty());
        fs::remove_file(dir.join("write.lock")).unwrap();
        fs::remove_file(dir.join("replay.lock")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn season_refresh_updates_parent_and_reads_only_this_season() {
        let season = plex::parse(&serde_json::json!({
            "type":"season", "ratingKey":"88", "parentRatingKey":"6", "index":3
        }));
        assert_eq!(season.show_key, "6");
        assert_eq!(
            episode_path(&season).as_deref(),
            Some("/library/metadata/88/children")
        );
        let show = Title {
            key: season.show_key,
            kind: "show".into(),
            ..Default::default()
        };
        assert_eq!(
            episode_path(&show).as_deref(),
            Some("/library/metadata/6/allLeaves")
        );
    }

    #[test]
    fn refresh_failure_preserves_success_time_and_unrelated_notices() {
        let mut last = Some(std::time::SystemTime::UNIX_EPOCH);
        let mut failed = false;
        let mut notice = String::new();
        update_sync(false, &mut last, &mut failed, &mut notice);
        assert!(failed);
        assert_eq!(last, Some(std::time::SystemTime::UNIX_EPOCH));
        assert_eq!(notice, REFRESH_FAILED);
        update_sync(true, &mut last, &mut failed, &mut notice);
        assert!(!failed && notice.is_empty());
        assert_ne!(last, Some(std::time::SystemTime::UNIX_EPOCH));
        notice = "Unrelated message".into();
        update_sync(false, &mut last, &mut failed, &mut notice);
        update_sync(true, &mut last, &mut failed, &mut notice);
        assert_eq!(notice, "Unrelated message");
    }
    #[test]
    fn episode_refresh_updates_parent_poster_once() {
        let (server, http) = mock(vec![
            r#"{"MediaContainer":{"Metadata":[{"type":"episode","ratingKey":"42","grandparentRatingKey":"6"}]}}"#,
            r#"{"MediaContainer":{"Metadata":[{"type":"show","ratingKey":"6","leafCount":7,"viewedLeafCount":7}]}}"#,
        ]);
        let items = refresh_items(&server, vec!["42".into(), "42".into(), String::new()]);
        let mut poster = Title {
            remaining: Some(1),
            ..Default::default()
        };
        apply_progress(&mut poster, &items[1]);
        assert_eq!(poster.remaining, Some(0));
        assert!(poster.watched);
        let calls = http.join().unwrap();
        assert_eq!(calls.len(), 2);
        assert!(calls[1].contains("/library/metadata/6 "));
    }
    fn session() -> Session {
        Session::new(Title {
            key: "42".into(),
            duration: 100.,
            ..Title::default()
        })
    }
    #[test]
    fn report_state_changes_seek_and_heartbeat() {
        let mut s = session();
        let now = Instant::now();
        let at = |n| now + Duration::from_millis(n);
        assert_eq!(
            s.sample(now, 1.25, 0., State::Playing, false).unwrap().time,
            1250
        );
        assert!(
            s.sample(at(1000), 2.25, 100., State::Playing, false)
                .is_none()
        );
        assert!(
            s.sample(at(5000), 6.25, 100., State::Playing, false)
                .is_some()
        );
        assert!(
            s.sample(at(5100), 6.35, 100., State::Paused, false)
                .is_some()
        );
        assert!(
            s.sample(at(6100), 6.35, 100., State::Paused, false)
                .is_none()
        );
        assert_eq!(
            s.sample(at(6600), 40., 100., State::Paused, false)
                .unwrap()
                .time,
            40000
        );
        assert!(
            s.sample(at(6650), 40., 100., State::Playing, false)
                .is_some()
        );
        assert!(
            s.sample(at(6750), 62., 100., State::Playing, false)
                .is_none()
        );
        assert_eq!(
            s.sample(at(7100), 62., 100., State::Playing, false)
                .unwrap()
                .time,
            62000
        );
        let last = s
            .sample(at(7200), 62.1, 100., State::Stopped, false)
            .unwrap();
        assert_eq!(last.duration, 100000);
        assert!(!last.ended);
    }
    #[test]
    fn only_a_real_end_can_scrobble() {
        let now = Instant::now();
        assert!(
            !session()
                .sample(now, 20., 100., State::Stopped, true)
                .unwrap()
                .ended
        );
        assert!(
            !session()
                .sample(now, 99., 100., State::Stopped, false)
                .unwrap()
                .ended
        );
        let end = session()
            .sample(now, 99.8, 100., State::Stopped, true)
            .unwrap();
        assert!(end.ended);
        assert_eq!(end.time, 100000);
    }
    // Real HTTP on loopback. Never load a saved server or use an account in these tests.
    pub(crate) fn mock(
        replies: Vec<&'static str>,
    ) -> (Server, std::thread::JoinHandle<Vec<String>>) {
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", socket.local_addr().unwrap());
        socket.set_nonblocking(true).unwrap();
        let handle = std::thread::spawn(move || {
            let start = Instant::now();
            let mut lines = vec![];
            for body in replies {
                let mut stream = loop {
                    if let Ok((conn, _)) = socket.accept() {
                        break conn;
                    }
                    assert!(
                        start.elapsed() < Duration::from_secs(6),
                        "Missing mock request"
                    );
                    std::thread::sleep(Duration::from_millis(4))
                };
                // Accepted sockets can inherit non-blocking mode on Windows.
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut req = BufReader::new(&stream).lines().map(|l| l.unwrap());
                lines.push(req.next().unwrap());
                let headers = req
                    .take_while(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n")
                    .to_lowercase();
                assert!(headers.contains("x-plex-client-identifier: preview-test"));
                assert!(headers.contains("x-plex-token: dummy"));
                let status = if body.is_empty() {
                    "204 No Content"
                } else {
                    "200 OK"
                };
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
            lines
        });
        (
            Server {
                name: "test".into(),
                base,
                id: "preview-test".into(),
                token: "dummy".into(),
            },
            handle,
        )
    }
    #[test]
    fn final_save_determines_confirmation_even_after_a_failed_heartbeat() {
        let (server, http) = mock(vec![""]);
        let mut history = History::new(server, &Context::default());
        let report = Report {
            recorded: 1,
            watched: false,
            guid: String::new(),
            key: String::new(),
            state: State::Playing,
            time: 12_000,
            duration: 50_000,
            ended: false,
        };
        history.tx.send(Work::Notify(report.clone())).unwrap();
        history
            .tx
            .send(Work::Notify(Report {
                state: State::Stopped,
                key: "42".into(),
                ..report.clone()
            }))
            .unwrap();
        history.pending = 1;
        assert!(history.flush());
        history
            .tx
            .send(Work::Notify(Report {
                state: State::Stopped,
                ..report
            }))
            .unwrap();
        assert!(!history.flush());
        assert_eq!(http.join().unwrap().len(), 1);
    }

    #[test]
    fn updates_arrive_in_order_and_next_episode_is_read() {
        let (server, http) = mock(vec![
            "",
            "",
            "",
            r#"{"MediaContainer":{"Metadata":[{"ratingKey":"42","viewCount":0}]}}"#,
            "",
            r#"{"MediaContainer":{"Hub":[{"Metadata":[{"type":"episode","ratingKey":"43","viewOffset":3000}]}]}}"#,
        ]);
        let mut h = History::new(server.clone(), &Context::default());
        let mut s = session();
        for (state, pos, ended) in [
            (State::Playing, 10., false),
            (State::Paused, 40., false),
            (State::Stopped, 99.9, true),
        ] {
            let report = s.sample(Instant::now(), pos, 100., state, ended).unwrap();
            h.tx.send(Work::Notify(report)).unwrap();
        }
        h.pending = 1;
        assert!(h.flush());
        assert!(matches!(h.rx.try_recv(),Ok(Outcome::Stopped(key)) if key=="42"));
        let row = server.continuing().unwrap();
        assert_eq!(row[0].key, "43");
        assert_eq!(row[0].offset, 3.);
        let requests = http.join().unwrap();
        assert!(requests[0].starts_with("GET /:/timeline?ratingKey=42&key=%2Flibrary%2Fmetadata%2F42&state=playing&time=10000&duration=100000"));
        assert!(requests[1].contains("state=paused&time=40000"));
        assert!(requests[2].contains("state=stopped&time=100000"));
        assert!(requests[3].contains("/library/metadata/42"));
        assert!(requests[4].contains("/:/scrobble?key=42&identifier=com.plexapp.plugins.library"));
        assert!(requests[5].contains("/hubs/continueWatching"));
    }
    #[test]
    fn handoff_acknowledges_the_latest_position_in_order() {
        let (server, http) = mock(vec!["", ""]);
        let mut h = History::new(server, &Context::default());
        let mut s = session();
        h.tx.send(Work::Notify(
            s.sample(Instant::now(), 11., 100., State::Playing, false)
                .unwrap(),
        ))
        .unwrap();
        h.session = Some(s);
        h.handoff(41.123, 100.)
            .unwrap()
            .recv_timeout(Duration::from_secs(3))
            .unwrap()
            .unwrap();
        let calls = http.join().unwrap();
        assert!(calls[0].contains("state=playing&time=11000"));
        assert!(calls[1].contains("state=paused&time=41123"));
    }
    #[test]
    fn no_duplicate_scrobble_when_plex_already_marked_watched() {
        let (server, http) = mock(vec![
            "",
            r#"{"MediaContainer":{"Metadata":[{"ratingKey":"42","viewCount":1}]}}"#,
        ]);
        let end = session()
            .sample(Instant::now(), 99.9, 100., State::Stopped, true)
            .unwrap();
        end.send(&server).unwrap();
        assert_eq!(http.join().unwrap().len(), 2);
    }
}
