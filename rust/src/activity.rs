//! Aggregate player telemetry for this Windows profile only. No raw mpv
//! messages, titles, file names, server addresses or device names are logged.
use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
const DAY: u64 = 86400;

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
pub(super) struct Metrics {
    time_ms: u64,
    pub frames: u64,
    drops: u64,
    active: Option<Mode>,
    route: Option<Source>,
}

#[derive(Default, Serialize, Deserialize)]
struct Daily {
    day: u64,
    time_ms: u64,
    movies: u32,
    episodes: u32,
    plays: u32,
}

#[derive(Default, Serialize, Deserialize)]
struct Summary {
    days: Vec<Daily>,
    total: Daily,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Report {
    at: u64,
    metrics: Metrics,
    build: u32,
}

fn add_session(d: &mut Daily, metrics: Metrics, kind: &str, finished: bool) {
    d.time_ms = d.time_ms.saturating_add(metrics.time_ms);
    d.plays += 1;
    if finished {
        match kind {
            "movie" => d.movies += 1,
            "episode" => d.episodes += 1,
            _ => {}
        }
    }
}

impl Summary {
    fn record(&mut self, at: u64, metrics: Metrics, kind: &str, finished: bool) {
        if metrics.frames == 0 || metrics.time_ms < 1000 && !finished {
            return;
        }
        let day = at / DAY;
        self.days.retain(|d| d.day <= day && day - d.day < 30);
        if self.days.last().is_none_or(|d| d.day != day) {
            self.days.push(Daily {
                day,
                ..Default::default()
            });
        }
        add_session(self.days.last_mut().unwrap(), metrics, kind, finished);
        add_session(&mut self.total, metrics, kind, finished);
    }
    fn recent(&self, at: u64) -> [u64; 7] {
        let mut week = [0; 7];
        for d in &self.days {
            if let Some(ago) = (at / DAY).checked_sub(d.day)
                && ago < 7
            {
                week[6 - ago as usize] = d.time_ms;
            }
        }
        week
    }
}

#[derive(Default)]
pub(super) struct State {
    pub metrics: Metrics,
    last: Option<(Instant, f64)>,
    summary: Summary,
    reports: Vec<Report>,
    loaded: bool,
    file: PathBuf,
    confirm: Option<Instant>,
    error: bool,
}

fn elapsed_ms(seconds: f64, delta: f64) -> u64 {
    // Count movement in real time. Seeking forward doesn't count as watching,
    // and a long suspend, pause or a buffering interval adds no viewing time.
    if seconds <= 0. || seconds > 3. || delta <= 0. || delta > seconds + 0.6 {
        0
    } else {
        (1000. * delta.min(seconds)).round() as u64
    }
}
fn write_json<T: Serialize>(path: &std::path::Path, value: &T) -> bool {
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    serde_json::to_vec(value).is_ok_and(|bytes| {
        fs::write(&tmp, bytes)
            .and_then(|_| fs::rename(tmp, path))
            .is_ok()
    })
}
fn read_json<T: serde::de::DeserializeOwned + Default>(path: &std::path::Path) -> T {
    fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
fn reports_path() -> PathBuf {
    plex::dir().join("player-reports.json")
}

impl State {
    pub fn observe(&mut self, p: &video::Player, request: Option<&Playback>) {
        let now = Instant::now();
        if let Some((then, pos)) = self.last
            && !p.paused
        {
            self.metrics.time_ms +=
                elapsed_ms(now.duration_since(then).as_secs_f64(), p.position - pos);
        }
        self.last = Some((now, p.position));
        self.metrics.frames = p.frames;
        self.metrics.drops = p.quality.drops;
        self.metrics.active = Some(p.quality.active);
        self.metrics.route = request.map(|r| r.source);
    }
    fn load(&mut self, s: Option<&Server>, qa: bool) {
        if self.loaded || qa {
            return;
        }
        let key = s
            .map(offline::artwork_scope)
            .unwrap_or_else(|| "local".into());
        self.file = plex::dir().join(format!("activity-{key}.json"));
        self.summary = read_json(&self.file);
        self.reports = read_json(&reports_path());
        self.loaded = true;
    }
}

fn duration(ms: u64) -> String {
    let mins = ms / 60000;
    if mins >= 60 {
        format!("{}h {}m", mins / 60, mins % 60)
    } else if mins == 0 && ms > 0 {
        "< 1 min".into()
    } else {
        format!("{mins} min")
    }
}
fn block(ui: &mut Ui, h: f32) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover())
        .0
}

impl Preview {
    pub(super) fn record_activity(
        &mut self,
        request: &Playback,
        mut metrics: Metrics,
        finished: bool,
        crash: bool,
    ) {
        if self.qa.is_some() {
            return;
        }
        let state = &mut self.activity;
        state.load(self.server.as_ref(), false);
        if crash {
            metrics.route.get_or_insert(request.source);
            metrics.active.get_or_insert(self.prefs.quality);
            state.reports.insert(
                0,
                Report {
                    at: now(),
                    build: 1,
                    metrics,
                },
            );
            state.reports.truncate(12);
            state.error |= !write_json(&reports_path(), &state.reports);
        }
        if !request.trailer && metrics.frames > 0 {
            let kind = request.item.as_ref().map_or("local", |t| &t.kind);
            state.summary.record(now(), metrics, kind, finished);
            state.error |= !write_json(&state.file, &state.summary);
        }
    }

    pub(super) fn activity_options(&mut self, ui: &mut Ui) {
        let s = &mut self.activity;
        s.load(self.server.as_ref(), self.qa.is_some());
        let today = now();
        let week = s.summary.recent(today);
        let b = block(ui, 44.);
        settings::heading(ui, b.left_center(), "Viewing on this PC");
        let counters = block(ui, 90.);
        let cw = (counters.width() - 24.) / 3.;
        let total = &s.summary.total;
        for (i, (label, value)) in [
            ("Time watched", duration(total.time_ms)),
            ("Movies finished", total.movies.to_string()),
            ("Episodes finished", total.episodes.to_string()),
        ]
        .iter()
        .enumerate()
        {
            let b = boxat(
                counters.left() + i as f32 * (cw + 12.),
                counters.top(),
                cw,
                90.,
            );
            fill(ui, b, 14, PANEL);
            text(ui, b.min + vec2(17., 23.), label, 15., DIM, "semibold");
            text(ui, b.min + vec2(17., 57.), value, 25., WHITE, "bold");
        }
        ui.add_space(12.);
        let graph = block(ui, 182.);
        fill(ui, graph, 14, Color32::from_rgb(12, 21, 32));
        text(
            ui,
            graph.min + vec2(18., 26.),
            "Last seven days",
            17.,
            WHITE,
            "semibold",
        );
        let week_ms = week.iter().sum();
        let label = format!("{} watched", duration(week_ms));
        ui.painter().text(
            graph.right_top() + vec2(-18., 26.),
            Align2::RIGHT_CENTER,
            label,
            font(15., "semibold"),
            TEAL,
        );
        let max = week.iter().copied().max().unwrap_or(0).max(1) as f32;
        let width = (graph.width() - 36.) / 7.;
        for (i, ms) in week.iter().enumerate() {
            let n = (today / DAY + 4 + i as u64 - 6) % 7;
            let name = if i == 6 {
                "Today"
            } else {
                ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][n as usize]
            };
            let x = graph.left() + 18. + (i as f32 + 0.5) * width;
            let bottom = graph.bottom() - 42.;
            let h = (*ms as f32 / max * 68.).max(3.);
            let bar = boxat(x - width * 0.32, bottom - h, width * 0.64, h);
            fill(
                ui,
                bar,
                5,
                if *ms == 0 {
                    LINE
                } else if i == 6 {
                    CYAN
                } else {
                    Color32::from_rgb(28, 139, 172)
                },
            );
            if *ms > 0 {
                center(
                    ui,
                    pos2(x, bar.top() - 13.),
                    &duration(*ms),
                    12.,
                    WHITE,
                    "semibold",
                );
            }
            center(ui, pos2(x, bottom + 20.), name, 13., DIM, "semibold");
        }
        ui.add_space(7.);
        let b = block(ui, 52.);
        lines(
            ui,
            b.min,
            "Activity is stored on this PC. Days use UTC. Clearing this data leaves your Plex watch history intact.",
            b.width(),
            2,
            15.,
            DIM,
            "body",
        );
        let b = block(ui, 44.);
        settings::heading(ui, b.left_center(), "Player crash reports");
        if !s.reports.is_empty()
            && action(
                ui,
                boxat(b.right() - 162., b.top(), 162., 40.),
                "Copy latest",
                "",
                false,
            )
            && let Ok(summary) = serde_json::to_string_pretty(&s.reports[0])
        {
            ui.ctx().copy_text(summary);
            self.notice = "Copied the latest local report.".into();
        }
        let b = block(ui, 48.);
        lines(
            ui,
            b.min,
            "Only the last 12 unexpected player exits are kept on this PC. Reports exclude titles, file paths and account details.",
            b.width(),
            2,
            15.,
            DIM,
            "body",
        );
        if s.reports.is_empty() {
            let b = block(ui, 54.);
            fill(ui, b, 10, PANEL);
            glyph(ui, b.left_center() + vec2(24., 0.), CHECK, 19., TEAL);
            text(
                ui,
                b.left_center() + vec2(48., 0.),
                "No player crashes recorded",
                15.,
                WHITE,
                "semibold",
            );
        } else {
            for report in &s.reports {
                let b = block(ui, 48.);
                let m = report.metrics;
                let label = format!(
                    "{}   ·   {}   ·   {} dropped frames   ·   {} min ago",
                    m.route.map_or("Player", |r| r.label()),
                    m.active.map_or("Starting", |m| m.name()),
                    m.drops,
                    (today.saturating_sub(report.at)) / 60
                );
                text(ui, b.left_center(), &label, 15., WHITE, "semibold");
            }
        }
        if s.error {
            ui.colored_label(DIM, "Couldn’t save activity on this PC.");
        }
        ui.add_space(16.);
        let b = block(ui, 43.);
        let confirm = s
            .confirm
            .is_some_and(|at| at.elapsed() < Duration::from_secs(8));
        if action(
            ui,
            boxat(b.left(), b.top(), 235., 42.),
            if confirm {
                "Confirm clear"
            } else {
                "Clear activity and reports"
            },
            "",
            false,
        ) {
            if confirm {
                s.summary = Default::default();
                s.reports.clear();
                s.confirm = None;
                if self.qa.is_none() {
                    s.error = !write_json(&s.file, &s.summary)
                        || !write_json(&reports_path(), &s.reports);
                }
            } else {
                s.confirm = Some(Instant::now());
                ui.ctx().request_repaint_after(Duration::from_secs(8));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seeks_and_suspends_do_not_count_as_viewing() {
        assert_eq!(elapsed_ms(0.75, 10.), 0);
        assert_eq!(elapsed_ms(0.75, -1.), 0);
        assert_eq!(elapsed_ms(0.75, 0.), 0);
        assert_eq!(elapsed_ms(10., 10.), 0);
        assert_eq!(elapsed_ms(0.75, 0.8), 750);
    }
    #[test]
    fn history_rolls_over_without_losing_totals() {
        let mut s = Summary::default();
        for day in 1..=42 {
            s.record(
                day * DAY,
                Metrics {
                    time_ms: 10000,
                    frames: 40,
                    ..Default::default()
                },
                "episode",
                true,
            );
        }
        assert_eq!(s.days.len(), 30);
        assert_eq!(s.recent(42 * DAY), [10000; 7]);
        assert_eq!(s.total.episodes, 42);
        assert_eq!(s.recent(49 * DAY), [0; 7]);
    }
}
