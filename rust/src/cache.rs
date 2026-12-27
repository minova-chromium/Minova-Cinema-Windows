//! A protected catalog is a read-through snapshot, never a new account or
//! evidence that a previously seen network address is still trusted.
use super::*;
use std::io::Write;
use std::path::Path;
use std::time::SystemTime;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Options {
    pub(super) library: bool,
    prefetch: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            library: true,
            prefetch: false,
        }
    }
}

const CAP: u64 = 128 * 1024 * 1024;
pub(super) fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > CAP {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    let data = plex::protect(&bytes, false).ok()?;
    serde_json::from_slice(&data).ok()
}
pub(super) fn write<T: Serialize>(path: &Path, value: &T) -> Option<()> {
    let data = serde_json::to_vec(value).ok()?;
    if data.len() as u64 > CAP {
        return None;
    }
    let protected = plex::protect(&data, true).ok()?;
    if protected.len() as u64 > CAP {
        return None;
    }
    fs::create_dir_all(path.parent()?).ok()?;
    let mut random = [0u8; 8];
    getrandom::getrandom(&mut random).ok()?;
    let tmp = path.with_extension(format!("{:x}.tmp", u64::from_ne_bytes(random)));
    let mut file = fs::File::create_new(&tmp).ok()?;
    let saved = file.write_all(&protected).and_then(|_| file.sync_all());
    drop(file);
    if saved.and_then(|_| fs::rename(&tmp, path)).is_err() {
        let _ = fs::remove_file(tmp);
        return None;
    }
    Some(())
}
fn location(s: &Server) -> PathBuf {
    plex::dir()
        .join("catalog")
        .join(format!("{}.bin", offline::artwork_scope(s)))
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    scope: String,
    updated: SystemTime,
    library: Library,
}

pub(super) fn available(s: &Server) -> bool {
    !cfg!(test) && location(s).is_file()
}

fn restore(s: &Server) -> Option<Snapshot> {
    let snap: Snapshot = read(&location(s))?;
    (snap.scope == offline::artwork_scope(s) && valid(&snap.library)).then_some(snap)
}
fn valid(lib: &Library) -> bool {
    !lib.movies.is_empty() || !lib.shows.is_empty()
}

type ResultChannel = mpsc::Receiver<plex::Result<(Server, Library, Option<Server>)>>;

#[derive(Default)]
pub(super) struct State {
    scope: Option<String>,
    refresh: Option<ResultChannel>,
    retry: Option<Instant>,
    stored: Option<mpsc::Receiver<bool>>,
    saved: bool,
    failed: bool,
    // Snapshot I/O runs off the UI thread, in order. Never let a superseded
    // save recreate a file after its owner has disabled caching.
    revision: Arc<std::sync::atomic::AtomicU64>,
    fingerprint: Option<u64>,
}

fn signature(lib: &Library) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    for t in lib.ongoing.iter().chain(&lib.movies).chain(&lib.shows) {
        (
            &t.key,
            t.offset.to_bits(),
            t.watched,
            t.last_viewed,
            t.remaining,
        )
            .hash(&mut hasher);
    }
    hasher.finish()
}

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
impl State {
    pub(super) fn snapshot(&mut self, s: &Server, lib: &Library, ctx: &Context) {
        if !valid(lib) {
            return;
        }
        let sig = signature(lib);
        if self.fingerprint == Some(sig) {
            return;
        }
        self.fingerprint = Some(sig);
        self.failed = false;
        let s = s.clone();
        let data = lib.clone();
        let serial = self.revision.clone();
        let ticket = serial.fetch_add(1, Ordering::AcqRel) + 1;
        let (tx, rx) = mpsc::channel();
        self.stored = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _guard = SERIAL.lock().unwrap();
            if serial.load(Ordering::Acquire) != ticket {
                return;
            }
            let snap = Snapshot {
                scope: offline::artwork_scope(&s),
                updated: SystemTime::now(),
                library: data,
            };
            let _ = tx.send(write(&location(&s), &snap).is_some());
            ctx.request_repaint();
        });
    }
}
const WAIT: &str = "Browsing saved titles while Plex reconnects…";
const LOST: &str = "Plex is offline. Browsing saved titles. We’ll retry automatically.";

fn prefetch_jobs(lib: &Library) -> Vec<(String, u32)> {
    // Match the exact cache keys requested by cards. Warm Continue Watching
    // first, then recent arrivals, without downloading the whole collection.
    let mut keys = vec![];
    let mut add = |path: &str, width| {
        if !path.is_empty() && !keys.iter().any(|(p, w)| p == path && *w == width) {
            keys.push((path.to_owned(), width))
        }
    };
    for t in lib.ongoing.iter().take(20) {
        add(
            if t.wide.is_empty() {
                &t.poster
            } else {
                &t.wide
            },
            640,
        );
        if !t.poster.is_empty() {
            add(&t.poster, 360)
        }
    }
    let mut recent = lib.movies.iter().chain(&lib.shows).collect::<Vec<_>>();
    recent.sort_by_key(|t| std::cmp::Reverse(t.added));
    for t in recent.into_iter().take(72) {
        add(
            if t.poster.is_empty() {
                &t.wide
            } else {
                &t.poster
            },
            360,
        );
    }
    keys
}
impl Preview {
    pub(super) fn start_cached(&mut self, server: Server, ctx: &Context) {
        let Some(snap) = self.prefs.cache.library.then(|| restore(&server)).flatten() else {
            self.connect(vec![server]);
            return;
        };
        offline::guard_cached(&server);
        self.home = Default::default();
        self.lists = Default::default();
        self.activity = Default::default();
        self.cache.scope = Some(snap.scope);
        self.lib = snap.library;
        self.last_sync = Some(snap.updated);
        self.preferred = Some(server.clone());
        self.art = Some(art::Art::new(
            server.clone(),
            ctx.clone(),
            self.prefs.cache_art,
        ));
        self.server = Some(server);
        self.cache.saved = true;
        self.cache.retry = Some(Instant::now());
        self.notice = WAIT.into();
        self.cache_tick(ctx);
    }
    fn warm_art(&mut self, ctx: &Context) {
        if let (Some(art), Some(server)) = (&mut self.art, &self.server) {
            if self.prefs.cache_art
                && self.prefs.cache.prefetch
                && self.qa.is_none()
                && !offline::awaiting_verification(server)
            {
                art.prefetch(server.clone(), prefetch_jobs(&self.lib), ctx.clone());
            } else {
                art.stop_prefetch();
            }
        }
    }
    pub(super) fn cache_connected(&mut self, ctx: &Context) {
        let Some(server) = &self.server else { return };
        offline::verified(server);
        self.cache.revision.fetch_add(1, Ordering::AcqRel);
        self.cache = State::default();
        if self.prefs.cache.library {
            self.cache.saved = available(server);
            self.cache.snapshot(server, &self.lib, ctx);
        }
        self.warm_art(ctx);
    }
    pub(super) fn cache_tick(&mut self, ctx: &Context) {
        if let Some(rx) = &self.cache.stored {
            match rx.try_recv() {
                Ok(ok) => {
                    self.cache.stored = None;
                    self.cache.saved |= ok;
                    self.cache.failed = !ok;
                    if !ok {
                        self.cache.fingerprint = None
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.cache.stored = None;
                    self.cache.failed = true;
                    self.cache.fingerprint = None;
                }
                Err(_) => ctx.request_repaint_after(Duration::from_secs(1)),
            }
        }
        if self.server.is_none() || self.busy || self.current.is_some() || self.profiles.switching {
            return;
        }
        if let Some(when) = self.cache.retry {
            if when > Instant::now() {
                ctx.request_repaint_after(when.saturating_duration_since(Instant::now()));
                return;
            }
            self.cache.retry = None;
            let (tx, rx) = mpsc::channel();
            self.cache.refresh = Some(rx);
            let server = self.server.clone().unwrap();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(offline::connect(vec![server], true));
                ctx.request_repaint();
            });
        }
        let Some(rx) = &self.cache.refresh else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok((s, lib, original))) if valid(&lib) => {
                if self
                    .cache
                    .scope
                    .as_ref()
                    .is_none_or(|scope| *scope != offline::artwork_scope(&s))
                {
                    self.cache.refresh = None;
                    self.notice =
                        "The saved server changed. Check your connection in Settings.".into();
                    self.sync_failed = true;
                    return;
                }
                // Refresh in place. Never force the user back to Home mid-browse.
                self.lan = original.is_some() && offline::is_lan(&s);
                offline::verified(&s);
                self.history = Some(history::History::new(s.clone(), ctx));
                self.saved.load(&s, ctx);
                self.art = Some(art::Art::new(s.clone(), ctx.clone(), self.prefs.cache_art));
                // This background job only refreshes a saved profile.
                // Never re-save credentials or modify profile selection here.
                self.server = Some(s);
                self.lib = lib;
                self.hero = 0;
                self.reset_discovery();
                self.last_sync = Some(SystemTime::now());
                self.sync_failed = false;
                if matches!(self.notice.as_str(), WAIT | LOST) {
                    self.notice.clear()
                }
                self.cache_connected(ctx);
            }
            Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_secs(1)),
            _ => {
                self.sync_failed = true;
                self.cache.refresh = None;
                self.cache.retry = Some(Instant::now() + Duration::from_secs(30));
                if self.notice == WAIT {
                    self.notice = LOST.into()
                }
                ctx.request_repaint_after(Duration::from_secs(30));
            }
        }
    }
    pub(super) fn cache_options(&mut self, ui: &mut Ui) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 300.), Sense::hover());
        let row = |y| boxat(r.left(), r.top() + y, r.width(), 88.);
        let cached = if self.cache.failed {
            "Couldn’t update the saved copy"
        } else if self.cache.stored.is_some() {
            "Saving…"
        } else if self.cache.refresh.is_some() {
            "Checking Plex…"
        } else if self.cache.retry.is_some() {
            "Offline · Retrying automatically"
        } else if self.art.as_ref().is_some_and(art::Art::prefetching) {
            ui.ctx().request_repaint_after(Duration::from_secs(2));
            "Saving artwork…"
        } else if self.cache.saved {
            "Saved on this PC"
        } else {
            ""
        };
        settings::heading(ui, r.min + vec2(0., 15.), "Offline browsing");
        let galley =
            ui.painter()
                .layout_no_wrap(cached.to_string(), FontId::proportional(14.), DIM);
        ui.painter()
            .galley(r.right_top() - vec2(galley.size().x, -6.), galley, DIM);
        let catalog = settings::switch(
            ui,
            row(34.),
            FOLDER,
            "Save library on this PC",
            "Open faster with an encrypted copy of your catalog. Playback still needs Plex.",
            &mut self.prefs.cache.library,
        );
        if !self.prefs.cache_art {
            self.prefs.cache.prefetch = false;
        }
        let warm = settings::switch(
            ui,
            row(122.),
            TV,
            "Prepare artwork in the background",
            "Save posters for recent titles and Continue Watching. Uses the artwork cache.",
            &mut self.prefs.cache.prefetch,
        );
        if self.qa.is_none() && (catalog || warm) {
            if catalog && let Some(server) = &self.server {
                if self.prefs.cache.library {
                    self.cache.snapshot(server, &self.lib, ui.ctx());
                } else {
                    self.cache.revision.fetch_add(1, Ordering::AcqRel);
                    self.cache.fingerprint = None;
                    self.cache.stored = None;
                    let path = location(server);
                    let _guard = SERIAL.lock().unwrap();
                    self.cache.failed = path.exists() && fs::remove_file(path).is_err();
                    self.cache.saved = self.cache.failed;
                }
            }
            if warm {
                if self.prefs.cache.prefetch && !self.prefs.cache_art {
                    self.prefs.cache_art = true;
                    if let Some(art) = &mut self.art {
                        art.set_cache(true);
                    }
                }
                self.warm_art(ui.ctx());
            }
            self.prefs.write();
        }
        let count = self.history.as_ref().map_or(0, |h| h.unsynced);
        let conflicts = self.history.as_ref().map_or(0, |h| h.conflicts);
        let title = if count == 1 {
            "1 playback update waiting".into()
        } else if count > 0 {
            format!("{count} playback updates waiting")
        } else if self.cache.retry.is_some() || self.cache.refresh.is_some() {
            "Waiting for Plex".into()
        } else {
            "Playback progress".into()
        };
        let hint = if conflicts > 0 {
            if conflicts == 1 {
                "Kept Plex history for one conflicting title.".into()
            } else {
                format!("Kept Plex history for {conflicts} conflicting titles.")
            }
        } else {
            "Updates retry automatically when Plex reconnects.".into()
        };
        text(ui, r.min + vec2(0., 236.), &title, 17., WHITE, "semibold");
        text(ui, r.min + vec2(0., 265.), &hint, 14., DIM, "body");
        if !self.busy
            && self.cache.refresh.is_none()
            && action(
                ui,
                boxat(r.right() - 137., r.top() + 227., 137., 42.),
                "Sync now",
                RELOAD,
                false,
            )
            && self.qa.is_none()
        {
            if self.cache.retry.is_some() {
                self.cache.retry = Some(Instant::now())
            } else if let Some(h) = &mut self.history {
                h.refresh_soon()
            }
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encrypted_roundtrip_and_bad_file_are_safe() {
        let mut random = [0u8; 8];
        getrandom::getrandom(&mut random).unwrap();
        let path = std::env::temp_dir().join(format!(
            "preview-cache-{:x}.bin",
            u64::from_ne_bytes(random)
        ));
        let mut lib = Library::default();
        lib.movies.push(Title {
            name: "Private title".into(),
            ..Default::default()
        });
        write(&path, &lib).unwrap();
        assert!(
            !fs::read(&path)
                .unwrap()
                .windows(13)
                .any(|s| s == b"Private title")
        );
        assert_eq!(
            read::<Library>(&path).unwrap().movies[0].name,
            "Private title"
        );
        fs::write(&path, b"invalid").unwrap();
        assert!(read::<Library>(&path).is_none());
        fs::remove_file(path).unwrap();
    }
    #[test]
    fn artwork_queue_is_recent_bounded_and_deduped() {
        let mut lib = Library {
            movies: (0..200)
                .map(|i| Title {
                    added: i,
                    poster: format!("/{i}"),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        lib.ongoing.push(Title {
            poster: "/199".into(),
            wide: "/hero".into(),
            ..Default::default()
        });
        let jobs = prefetch_jobs(&lib);
        assert_eq!(jobs.len(), 73);
        assert_eq!(jobs[0], ("/hero".into(), 640));
        assert_eq!(jobs[1], ("/199".into(), 360));
        assert_eq!(jobs.last(), Some(&("/128".into(), 360)));
    }
}
