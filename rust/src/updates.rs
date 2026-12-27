//! Public Windows releases only. The browser handles downloads and the user
//! chooses when to run the installer. No Plex client or account data is used.
use super::*;
use std::io::Read;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const LATEST: &str =
    "https://api.github.com/repos/minova-chromium/Minova-Cinema-Windows/releases/latest";
const DOWNLOADS: &str =
    "https://github.com/minova-chromium/Minova-Cinema-Windows/releases/download";
const INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const MAX_RESPONSE: u64 = 1024 * 1024;
const QA: bool = cfg!(feature = "qa");

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    state: String,
    size: u64,
    browser_download_url: String,
}

#[derive(Debug, PartialEq)]
struct Update {
    version: String,
    url: String,
}

// Only canonical stable versions are valid in the Windows installer filename.
fn version(v: &str) -> Option<[u32; 3]> {
    let mut parts = v.split('.');
    let mut result = [0; 3];
    for n in &mut result {
        let part = parts.next()?;
        if (part.len() > 1 && part.starts_with('0')) || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *n = part.parse().ok()?;
    }
    parts.next().is_none().then_some(result)
}

fn candidate(release: Release, installed: &str) -> Result<Option<Update>, ()> {
    if release.draft || release.prerelease {
        return Err(());
    }
    let tag = release.tag_name;
    let v = tag.strip_prefix('v').unwrap_or(&tag);
    if version(v).ok_or(())? <= version(installed).ok_or(())? {
        return Ok(None);
    }
    let name = format!("Minova-Cinema-Desktop-{v}-Setup.exe");
    let url = format!("{DOWNLOADS}/{tag}/{name}");
    let mut matches = release.assets.iter().filter(|a| a.name == name);
    let asset = matches.next().ok_or(())?;
    if matches.next().is_some()
        || asset.state != "uploaded"
        || asset.size == 0
        || asset.browser_download_url != url
    {
        return Err(());
    }
    // Never open a URL copied from a response, even for an official release.
    Ok(Some(Update {
        version: v.to_owned(),
        url,
    }))
}

fn latest() -> Result<Option<Update>, ()> {
    let response = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(10))
        .build()
        .get(LATEST)
        .set("Accept", "application/vnd.github+json")
        .set(
            "User-Agent",
            concat!("Minova-Cinema-Desktop/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(|_| ())?;
    if response.status() != 200 {
        return Err(());
    }
    let mut data = Vec::new();
    response
        .into_reader()
        .take(MAX_RESPONSE + 1)
        .read_to_end(&mut data)
        .map_err(|_| ())?;
    if data.len() as u64 > MAX_RESPONSE {
        return Err(());
    }
    candidate(serde_json::from_slice(&data).map_err(|_| ())?, VERSION)
}

enum Outcome {
    Checked {
        manual: bool,
        result: Result<Option<Update>, ()>,
    },
    Opened(bool),
}

pub(super) struct State {
    due: Instant,
    pending: Option<mpsc::Receiver<Outcome>>,
    offered: Option<String>,
    prompt: Option<Update>,
    status: String,
}

impl Default for State {
    fn default() -> Self {
        Self {
            due: Instant::now() + Duration::from_secs(12),
            pending: None,
            offered: None,
            prompt: None,
            status: "Check for new releases on GitHub.".into(),
        }
    }
}

impl State {
    pub(super) fn modal(&self) -> bool {
        self.prompt.is_some()
    }

    fn run(&mut self, ctx: &Context, worker: impl FnOnce() -> Outcome + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        if std::thread::Builder::new()
            .name("release-check".into())
            .spawn(move || {
                let _ = tx.send(worker());
                ctx.request_repaint();
            })
            .is_ok()
        {
            self.pending = Some(rx);
        } else {
            self.status = "Couldn’t start the update check. Try again later.".into();
        }
    }

    fn check(&mut self, ctx: &Context, manual: bool) {
        if QA || self.pending.is_some() {
            return;
        }
        self.due = Instant::now() + INTERVAL;
        self.status = "Checking GitHub…".into();
        self.run(ctx, move || Outcome::Checked {
            manual,
            result: latest(),
        });
    }

    fn finish(&mut self, result: Outcome, automatic: bool) {
        match result {
            Outcome::Checked {
                result: Ok(Some(update)),
                manual,
            } => {
                self.status = format!("Version {} is available.", update.version);
                if manual || (automatic && self.offered.as_ref() != Some(&update.version)) {
                    self.offered = Some(update.version.clone());
                    self.prompt = Some(update);
                }
            }
            Outcome::Checked {
                result: Ok(None), ..
            } => self.status = "You’re up to date.".into(),
            Outcome::Checked {
                result: Err(()), ..
            } => {
                self.status = "Couldn’t verify the latest release. Try again later.".into();
            }
            Outcome::Opened(true) => self.status = "Download opened in your browser.".into(),
            Outcome::Opened(false) => self.status = "Couldn’t open your browser. Try again.".into(),
        }
    }

    fn tick(&mut self, ctx: &Context, automatic: bool) {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(result) => self.finish(result, automatic),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.status = "Update check failed.".into()
                }
                Err(mpsc::TryRecvError::Empty) => return,
            }
            self.pending = None;
            ctx.request_repaint();
        }
        if automatic && !self.modal() {
            if self.due <= Instant::now() {
                self.check(ctx, false);
            }
            ctx.request_repaint_after(self.due.saturating_duration_since(Instant::now()));
        }
    }
}

impl Preview {
    pub(super) fn update_settings(&mut self, ui: &mut Ui) -> bool {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 196.), Sense::hover());
        settings::heading(ui, r.min + vec2(0., 14.), "App updates");
        let row = boxat(r.left(), r.top() + 34., r.width(), 87.);
        let changed = settings::switch(
            ui,
            row,
            RELOAD,
            "Check automatically",
            "Check GitHub while browsing. You choose when to download.",
            &mut self.prefs.automatic_updates,
        );
        let pos = r.min + vec2(0., 144.);
        text(
            ui,
            pos,
            concat!("Minova Cinema ", env!("CARGO_PKG_VERSION")),
            17.,
            WHITE,
            "semibold",
        );
        lines(
            ui,
            pos + vec2(0., 14.),
            &self.updates.status,
            r.width() - 192.,
            2,
            14.,
            DIM,
            "body",
        );
        let button = boxat(r.right() - 172., r.top() + 137., 172., 42.);
        if QA || self.qa.is_some() || self.updates.pending.is_some() {
            center(
                ui,
                button.center(),
                if QA || self.qa.is_some() {
                    "Offline test"
                } else {
                    "Please wait…"
                },
                15.,
                DIM,
                "semibold",
            );
        } else if details::pill(ui, button, "Check for updates", "", false) {
            self.updates.check(ui.ctx(), true);
        }
        changed
    }

    pub(super) fn update_dialog(&mut self, ctx: &Context) {
        if QA
            || self.qa.is_some()
            || self.host_session.child
            || self.server.is_none()
            || self.current.is_some()
            || self.next.is_some()
            || self.load.is_some()
            || self.after_stop.is_some()
            || self.profiles.switching
            || self.lists.modal()
        {
            return;
        }
        if !self.updates.modal() {
            // Text fields can hold focus while editing. A keyboard-focused
            // Check button, on the other hand, must still receive its result.
            if self.busy || ctx.output(|o| o.ime.is_some()) || ctx.memory(|m| m.any_popup_open()) {
                return;
            }
            self.updates.tick(ctx, self.prefs.automatic_updates);
        }
        let Some(update) = &self.updates.prompt else {
            return;
        };
        let modal = egui::Modal::new(Id::new("desktop-update"))
            .backdrop_color(Color32::from_black_alpha(185))
            .frame(
                egui::Frame::new()
                    .fill(INK)
                    .stroke(Stroke::new(1_f32, LINE))
                    .corner_radius(18)
                    .inner_margin(28),
            )
            .show(ctx, |ui| {
                let (r, _) = ui.allocate_exact_size(vec2(440., 208.), Sense::hover());
                prism(ui, r.min + vec2(16., 16.), 32.);
                text(ui, r.min + vec2(46., 16.), "MINOVA CINEMA", 14., CYAN, "bold");
                text(ui, r.min + vec2(0., 65.), "An update is available", 28., WHITE, "bold");
                lines(ui, r.min + vec2(0., 91.),
                    &format!("Download version {} from GitHub in your browser. Run the installer when you’re ready.", update.version),
                    r.width(), 3, 16., DIM, "body");
                let now = details::pill(ui, boxat(r.left(), r.bottom() - 46., 226., 46.), "Download update", LINK, true);
                let dismiss = details::pill(ui, boxat(r.left() + 238., r.bottom() - 46., 130., 46.), "Not now", "", false);
                (now, dismiss)
            });
        if modal.inner.0 {
            let update = self.updates.prompt.take().unwrap();
            self.updates.status = "Opening your browser…".into();
            self.updates.run(ctx, move || {
                Outcome::Opened(webbrowser::open(&update.url).is_ok())
            });
        } else if modal.inner.1 || modal.should_close() {
            self.updates.prompt = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(v: &str) -> Release {
        let name = format!("Minova-Cinema-Desktop-{v}-Setup.exe");
        Release {
            tag_name: format!("v{v}"),
            draft: false,
            prerelease: false,
            assets: vec![Asset {
                browser_download_url: format!("{DOWNLOADS}/v{v}/{name}"),
                state: "uploaded".into(),
                size: 2,
                name,
            }],
        }
    }

    #[test]
    fn compares_stable_versions_numerically() {
        let next = candidate(release("2.0.10"), "2.0.9").unwrap().unwrap();
        assert_eq!(
            next.url,
            "https://github.com/minova-chromium/Minova-Cinema-Windows/releases/download/v2.0.10/Minova-Cinema-Desktop-2.0.10-Setup.exe"
        );
        assert_eq!(candidate(release("1.1.5"), "2.0.0"), Ok(None));
        assert_eq!(candidate(release("2.0.0"), "2.0.0"), Ok(None));
        for bad in [
            "3.0",
            "03.0.0",
            "3.0.0-beta",
            "3.0.0+build",
            "+3.0.1",
            "3.0.1/../",
            "3.0.1.0",
            "3.0.",
            "3.0.99999999999",
        ] {
            assert!(candidate(release(bad), "2.0.0").is_err());
        }
    }

    #[test]
    fn rejects_drafts_early_builds_and_mismatched_downloads() {
        let test = |change: fn(&mut Release)| {
            let mut r = release("2.0.1");
            change(&mut r);
            assert!(candidate(r, "2.0.0").is_err());
        };
        test(|r| r.draft = true);
        test(|r| r.prerelease = true);
        test(|r| r.assets.clear());
        test(|r| r.assets.extend(release("2.0.1").assets));
        test(|r| r.assets[0].size = 0);
        test(|r| r.assets[0].state = "open".into());
        test(|r| r.assets[0].name = "Minova-Cinema-Desktop-2.0.1-Update.exe".into());
        test(|r| {
            r.assets[0]
                .browser_download_url
                .push_str("?redirect=elsewhere")
        });
        test(|r| r.assets[0].browser_download_url = "https://github.com.example.com".into());
        test(|r| {
            r.assets[0].browser_download_url =
                release("1.1.5").assets.remove(0).browser_download_url
        });
    }

    #[test]
    fn dismissal_lasts_for_session_unless_explicitly_checked_or_version_changes() {
        let mut state = State::default();
        let available = |manual, v| Outcome::Checked {
            manual,
            result: candidate(release(v), "2.0.0"),
        };
        state.finish(available(false, "2.0.1"), false);
        assert!(!state.modal());
        state.finish(available(false, "2.0.1"), true);
        assert!(state.modal());
        state.prompt = None;
        state.finish(available(false, "2.0.1"), true);
        assert!(!state.modal());
        state.finish(available(true, "2.0.1"), false);
        assert!(state.modal());
        state.prompt = None;
        state.finish(available(false, "2.0.2"), true);
        assert!(state.modal());
    }
}
