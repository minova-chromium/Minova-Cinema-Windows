//! Playback tuning stays local to the player. Never change Windows audio,
//! passthrough formats, display modes or the quality selected by the user.
use super::*;
use video::Player;

#[derive(Clone, Copy, Serialize, Deserialize, Debug, Default, PartialEq, Eq)]
enum Tint {
    #[default]
    White,
    Cream,
    Yellow,
    Cyan,
    Black,
    Navy,
}

impl Tint {
    const ALL: [Self; 6] = [
        Self::White,
        Self::Cream,
        Self::Yellow,
        Self::Cyan,
        Self::Black,
        Self::Navy,
    ];
    fn value(self) -> (&'static str, &'static str) {
        match self {
            Self::White => ("White", "#FFFFFF"),
            Self::Cream => ("Cream", "#FFF4D1"),
            Self::Yellow => ("Yellow", "#FFE45A"),
            Self::Cyan => ("Cyan", "#5AECEC"),
            Self::Black => ("Black", "#000000"),
            Self::Navy => ("Navy", "#112540"),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(default)]
struct Captions {
    delay: i32,
    position: i32,
    text: Tint,
    edge: Tint,
    outline: i32,
}

impl Default for Captions {
    fn default() -> Self {
        Self {
            delay: 0,
            position: 100,
            text: Tint::White,
            edge: Tint::Black,
            outline: 165,
        }
    }
}

impl Captions {
    fn apply(self, p: &Player) {
        p.set(
            "sub-delay",
            &(self.delay.clamp(-10000, 10000) as f64 / 1000.).to_string(),
        );
        p.set("sub-pos", &self.position.clamp(50, 100).to_string());
        p.set("sub-color", self.text.value().1);
        p.set("sub-outline-color", self.edge.value().1);
        p.set(
            "sub-outline-size",
            &(self.outline.clamp(0, 600) as f64 / 100.).to_string(),
        );
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
struct Output {
    volume: f64,
    delay: i32,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Options {
    autosync: bool,
    adaptive: bool,
    captions: Captions,
    devices: std::collections::BTreeMap<String, Output>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            autosync: true,
            adaptive: true,
            captions: Captions::default(),
            devices: Default::default(),
        }
    }
}

impl Options {
    fn profile(&self, id: &str, previous: f64) -> Output {
        // Never carry a speaker boost across a switch to an unknown headset.
        // On first launch preserve the existing global volume for migration.
        let fallback = if self.devices.is_empty() {
            previous
        } else {
            previous.min(75.)
        };
        let saved = self.devices.get(id).copied().unwrap_or(Output {
            volume: fallback,
            delay: 0,
        });
        Output {
            volume: saved.volume.clamp(0., 250.),
            delay: saved.delay.clamp(-1000, 1000),
        }
    }
}

#[derive(Default)]
struct Drift {
    last: Option<Instant>,
    settle: Option<Instant>,
    since: Option<Instant>,
    positive: bool,
    attempts: u8,
}

impl Drift {
    fn reset(&mut self, now: Instant) {
        self.since = None;
        self.settle = Some(self.settle.unwrap_or(now).max(now + Duration::from_secs(5)));
    }

    fn observe(&mut self, now: Instant, seconds: Option<f64>) -> bool {
        if self
            .last
            .replace(now)
            .is_none_or(|t| now.duration_since(t) > Duration::from_secs(1))
        {
            self.reset(now);
        }
        let Some(delta) = seconds.filter(|n| n.is_finite() && n.abs() >= 0.160) else {
            self.since = None;
            return false;
        };
        if self.attempts >= 2 || self.settle.is_some_and(|t| t > now) {
            return false;
        }
        if self.positive != delta.is_sign_positive() {
            self.since = None;
            self.positive = delta.is_sign_positive();
        }
        if now.duration_since(*self.since.get_or_insert(now)) < Duration::from_secs(4) {
            return false;
        }
        self.attempts += 1;
        self.since = None;
        self.settle = Some(now + Duration::from_secs(60));
        true
    }
}

#[derive(Default)]
struct Buffer {
    level: u8,
    stalls: u32,
    previous: bool,
    changed: Option<Instant>,
}

impl Buffer {
    fn observe(&mut self, now: Instant, stalled: bool) -> bool {
        let before = self.level;
        if stalled && !self.previous {
            self.stalls += 1;
            self.level = (self.level + 1).min(2);
            self.changed = Some(now);
        } else if !stalled
            && self.level > 0
            && self
                .changed
                .is_some_and(|t| now.duration_since(t) >= Duration::from_secs(120))
        {
            self.level -= 1;
            self.changed = Some(now);
        }
        self.previous = stalled;
        before != self.level
    }

    fn apply(&self, p: &Player) {
        // The default mpv forward buffer is 150 MiB. Increase its budget only
        // after real underruns. Do not delay initial playback or force a seek.
        let (mb, seconds) = match self.level {
            1 => (192, 2),
            2 => (240, 4),
            _ => (150, 1),
        };
        p.set("demuxer-max-bytes", &(mb * 1024 * 1024).to_string());
        p.set("cache-pause-wait", &seconds.to_string());
    }
}

#[derive(Default)]
pub(super) struct State {
    device: String,
    delay: i32,
    network: bool,
    video: Option<f64>,
    audio: Option<f64>,
    download: Option<f64>,
    buffered: Option<f64>,
    buffer: Buffer,
    drift: Drift,
    position: Option<f64>,
    tick: Option<Instant>,
    display: Option<String>,
    display_tick: Option<Instant>,
    pending: Option<mpsc::Receiver<Option<String>>>,
    mapping: bool,
}

fn number(p: &Player, property: &str) -> Option<f64> {
    p.get(property)
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

fn mbps(bits: f64) -> String {
    if bits > 0. && bits < 1_000_000. {
        format!("{:.0} kbps", bits / 1_000.)
    } else {
        format!("{:.1} Mbps", bits / 1_000_000.)
    }
}

impl State {
    pub fn begin(&mut self, options: &mut Options, p: &mut Player, request: &Playback) {
        let previous = self.device.clone();
        let id = p.get("audio-device");
        *self = Self {
            network: request.source != Source::Local,
            mapping: p.tone_mapping,
            ..Self::default()
        };
        let id = if id.is_empty() { "auto" } else { &id };
        self.activate(options, p, id, previous == id);
        options.captions.apply(p);
        self.buffer.apply(p);
    }

    fn activate(&mut self, options: &Options, p: &mut Player, id: &str, preserve_volume: bool) {
        let profile = options.profile(id, p.volume);
        if !preserve_volume {
            p.change_volume(profile.volume);
        }
        self.device = id.to_owned();
        self.delay = profile.delay;
        self.apply_delay(p);
    }

    fn apply_delay(&mut self, p: &Player) {
        p.set("audio-delay", &(self.delay as f64 / 1000.).to_string());
        self.drift.reset(Instant::now());
    }

    pub fn remember(&self, options: &mut Options, p: &Player) {
        if !self.device.is_empty() {
            options.devices.insert(
                self.device.clone(),
                Output {
                    volume: p.volume,
                    delay: self.delay,
                },
            );
        }
    }

    pub fn update(
        &mut self,
        options: &mut Options,
        controls: &mut controls::Controls,
        p: &mut Player,
        ctx: &Context,
    ) {
        if !p.ready || p.error || p.finished {
            return;
        }
        let now = Instant::now();
        if !controls.device.is_empty() && self.device != controls.device {
            self.remember(options, p);
            self.activate(options, p, &controls.device, false);
        }
        if p.restarted || p.paused {
            self.drift.reset(now);
        }
        if self
            .tick
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(450))
        {
            return;
        }
        self.tick = Some(now);
        // DXGI enumeration is only needed while the user is inspecting the
        // diagnostics. Never keep waking the graphics adapter during a movie.
        if self.pending.is_some()
            || ctx.data_mut(|d| {
                d.remove_temp::<bool>(Id::new("inspect-display"))
                    .unwrap_or_default()
            })
        {
            self.check_display(p.hwnd, now);
        }
        self.video = number(p, "video-bitrate");
        self.audio = number(p, "audio-bitrate");
        let seeking = p.get("seeking") == "yes";
        let stalled = p.get("paused-for-cache") == "yes";
        if self.network {
            self.download = number(p, "cache-speed").map(|v| v * 8.);
            self.buffered = number(p, "demuxer-cache-duration").filter(|v| *v >= 0.);
            if !seeking && !p.paused && self.buffer.observe(now, stalled) && options.adaptive {
                self.buffer.apply(p);
            }
        }
        let advanced = self
            .position
            .replace(p.position)
            .is_some_and(|pos| (0.01..1.5).contains(&(p.position - pos)));
        // mpv's avsync is the residual error after its configured audio delay.
        // Never rewrite that delay, speed, passthrough mode or speaker layout.
        let safe = options.autosync
            && advanced
            && !p.paused
            && !stalled
            && !seeking
            && p.position > 5.
            && p.position < p.duration - 8.
            && p.get("seekable") == "yes"
            && p.get("aid") != "no";
        if !safe {
            self.drift.reset(now);
            return;
        }
        if self.drift.observe(now, number(p, "avsync")) && p.try_resync() {
            controls.notify("Resyncing audio and video");
        }
    }

    fn check_display(&mut self, hwnd: isize, now: Instant) {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(mode) => self.display = mode,
                Err(mpsc::TryRecvError::Disconnected) => self.display = None,
                Err(mpsc::TryRecvError::Empty) => return,
            }
            self.pending = None;
        }
        if self
            .display_tick
            .is_some_and(|t| now.duration_since(t) < Duration::from_secs(8))
        {
            return;
        }
        self.display_tick = Some(now);
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(quality::display_mode(hwnd));
        });
    }

    pub fn info(&self, ui: &mut Ui) {
        use playback::info_row;
        ui.data_mut(|d| d.insert_temp(Id::new("inspect-display"), true));
        info_row(ui, "Audio delay", &format!("{:+} ms", self.delay));
        info_row(
            ui,
            "Windows mode",
            self.display.as_deref().unwrap_or(
                if self.pending.is_some() || self.display_tick.is_none() {
                    "Checking…"
                } else {
                    "Unavailable"
                },
            ),
        );
        info_row(
            ui,
            "Player output",
            if self.mapping {
                "SDR · BT.2390 for HDR"
            } else {
                "SDR · Automatic"
            },
        );
        if let Some(bits) = self.video {
            info_row(ui, "Video bitrate", &mbps(bits));
        }
        if let Some(bits) = self.audio {
            info_row(ui, "Audio bitrate", &mbps(bits));
        }
        if self.network {
            if let Some(bits) = self.download {
                info_row(ui, "Network read", &mbps(bits));
            }
            if let Some(sec) = self.buffered {
                info_row(ui, "Buffered", &format!("~{sec:.1} s"));
            }
            info_row(ui, "Buffer stalls", &self.buffer.stalls.to_string());
        }
    }

    pub fn menu(&mut self, ui: &mut Ui, menu: &str, p: &mut Player, options: &mut Options) -> bool {
        match menu {
            "Output" if !matches!(p.get("aid").as_str(), "no" | "" | "0") => {
                ui.separator();
                note(ui, "Volume and delay are saved for this output.");
                let mut changed = false;
                let mut volume = p.volume.round() as i32;
                if stepper(ui, "Volume", &format!("{volume}%"), true, |d| {
                    volume = (volume + 5 * d).clamp(0, 250);
                }) {
                    p.change_volume(volume as f64);
                    changed = true;
                }
                if stepper(
                    ui,
                    "Audio delay",
                    &format!("{:+} ms", self.delay),
                    true,
                    |d| {
                        self.delay = (self.delay + 25 * d).clamp(-1000, 1000);
                    },
                ) {
                    self.apply_delay(p);
                    changed = true;
                }
                note(ui, "Positive values play audio later.");
                if reset_button(ui, "Reset this output", true) {
                    self.delay = 0;
                    self.apply_delay(p);
                    p.change_volume(100.);
                    changed = true;
                }
                if changed {
                    self.remember(options, p);
                }
                changed
            }
            "Subtitles" if !matches!(p.get("sid").as_str(), "no" | "" | "0") => {
                ui.separator();
                let changed = caption_ui(ui, &mut options.captions, true);
                if changed {
                    options.captions.apply(p);
                }
                changed
            }
            _ => false,
        }
    }
}

fn note(ui: &mut Ui, label: &str) {
    ui.label(RichText::new(label).font(font(13., "body")).color(DIM));
}

fn stepper(ui: &mut Ui, title: &str, value: &str, menu: bool, adjust: impl FnOnce(i32)) -> bool {
    let (row, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), if menu { 42. } else { 54. }),
        Sense::hover(),
    );
    text(ui, row.left_center(), title, 15., WHITE, "semibold");
    center(
        ui,
        row.right_center() - vec2(84., 0.),
        value,
        14.,
        CYAN,
        "semibold",
    );
    let mut delta = 0;
    for (by, offset, icon) in [(-1, 152., "\u{e738}"), (1, 16., "\u{e710}")] {
        let b = Rect::from_center_size(row.right_center() - vec2(offset, 0.), vec2(32., 32.));
        let response = hit(ui, b, (title, by));
        if menu {
            playback::menu_focus(ui, &response);
        }
        fill(
            ui,
            b,
            8,
            if response.hovered() || response.has_focus() {
                RAISED
            } else {
                PANEL
            },
        );
        if response.has_focus() {
            border(ui, b, 8, CYAN);
        }
        glyph(ui, b.center(), icon, 14., WHITE);
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            delta = by;
        }
    }
    if delta != 0 {
        adjust(delta);
    }
    delta != 0
}

fn reset_button(ui: &mut Ui, label: &str, menu: bool) -> bool {
    let (b, a) = ui.allocate_exact_size(vec2(ui.available_width(), 36.), Sense::click());
    if menu {
        playback::menu_focus(ui, &a);
    }
    fill(
        ui,
        b,
        8,
        if a.hovered() || a.has_focus() {
            RAISED
        } else {
            PANEL
        },
    );
    if a.has_focus() {
        border(ui, b, 8, CYAN);
    }
    center(ui, b.center(), label, 14., WHITE, "semibold");
    a.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn tint(ui: &mut Ui, name: &str, selected: &mut Tint, menu: bool) {
    stepper(ui, name, selected.value().0, menu, |by| {
        let i = Tint::ALL
            .iter()
            .position(|v| v == selected)
            .unwrap_or_default();
        *selected = Tint::ALL[(i as i32 + by).rem_euclid(Tint::ALL.len() as i32) as usize];
    });
}

fn caption_ui(ui: &mut Ui, c: &mut Captions, menu: bool) -> bool {
    let before = *c;
    note(
        ui,
        "Positive delay shows subtitles later. Style applies to plain text subtitles.",
    );
    stepper(
        ui,
        "Subtitle delay",
        &format!("{:+} ms", c.delay),
        menu,
        |by| {
            c.delay = (c.delay + 100 * by).clamp(-10000, 10000);
        },
    );
    stepper(ui, "Position", &format!("{}%", c.position), menu, |by| {
        c.position = (c.position + 2 * by).clamp(50, 100);
    });
    tint(ui, "Text color", &mut c.text, menu);
    tint(ui, "Outline color", &mut c.edge, menu);
    stepper(
        ui,
        "Outline width",
        &format!("{:.2}", c.outline as f32 / 100.),
        menu,
        |by| {
            c.outline = (c.outline + 25 * by).clamp(0, 600);
        },
    );
    if reset_button(ui, "Reset subtitle style and timing", menu) {
        *c = Captions::default();
    }
    before != *c
}

impl Preview {
    pub(super) fn tuning_options(&mut self, ui: &mut Ui) -> bool {
        let opts = &mut self.prefs.tuning;
        let width = ui.available_width();
        let (r, _) = ui.allocate_exact_size(vec2(width, 229.), Sense::hover());
        settings::heading(ui, r.min + vec2(0., 18.), "Playback tuning");
        let mut changed = settings::switch(
            ui,
            boxat(r.left(), r.top() + 43., width, 93.),
            RELOAD,
            "Automatic A/V sync",
            "Realign audio and video if playback stays out of sync for several seconds.",
            &mut opts.autosync,
        );
        changed |= settings::switch(
            ui,
            boxat(r.left(), r.top() + 136., width, 93.),
            LINK,
            "Adaptive buffering",
            "Allow extra buffering after a network stall. Keeps your current video quality.",
            &mut opts.adaptive,
        );
        let (r, _) = ui.allocate_exact_size(vec2(width, 56.), Sense::hover());
        settings::heading(ui, r.min + vec2(0., 28.), "Subtitle style and timing");
        changed |= caption_ui(ui, &mut opts.captions, false);
        if changed && self.qa.is_none() {
            self.prefs.write();
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_needs_consistent_drift_then_obeys_cooldown_and_budget() {
        let start = Instant::now();
        let mut d = Drift::default();
        let mut fixes = Vec::new();
        for i in 0..400 {
            let now = start + Duration::from_millis(i * 500);
            if d.observe(now, Some(0.25)) {
                fixes.push(i);
            }
        }
        assert_eq!(fixes, vec![18, 146]);
    }

    #[test]
    fn no_correction_for_brief_or_alternating_jitter_seeks_and_missing_timestamps() {
        let start = Instant::now();
        let mut d = Drift::default();
        for i in 0..160 {
            let now = start + Duration::from_millis(i * 500);
            if i >= 100 && i % 10 == 0 {
                d.reset(now);
            }
            let drift = match i {
                0..=39 => Some(0.08),
                40..=59 if i % 2 == 0 => Some(-0.2),
                60..=99 if i % 4 == 0 => None,
                _ => Some(0.25),
            };
            assert!(!d.observe(now, drift));
        }
    }

    #[test]
    fn adaptive_cache_changes_on_stalls_and_decays_after_stability() {
        let mut b = Buffer::default();
        let t = Instant::now();
        assert!(b.observe(t, true));
        assert!(!b.observe(t, true));
        assert!(!b.observe(t, false));
        assert!(b.observe(t, true));
        assert_eq!((b.level, b.stalls), (2, 2));
        assert!(b.observe(t + Duration::from_secs(120), false));
        assert!(b.observe(t + Duration::from_secs(240), false));
        assert_eq!(b.level, 0);
    }

    #[test]
    fn output_profiles_survive_roundtrip_without_crossing_devices() {
        let mut opts: Options = serde_json::from_str("{}").unwrap();
        assert!(opts.autosync && opts.adaptive);
        assert_eq!(opts.profile("auto", 129.).volume, 129.);
        let speaker = Output {
            volume: 140.,
            delay: 175,
        };
        opts.devices.insert("speaker".into(), speaker);
        let saved: Options = serde_json::from_slice(&serde_json::to_vec(&opts).unwrap()).unwrap();
        assert_eq!(saved.profile("speaker", 30.), speaker);
        assert_eq!(
            saved.profile("headset", 140.),
            Output {
                volume: 75.,
                delay: 0
            }
        );
        assert_eq!(saved.profile("auto", 22.).volume, 22.);
    }

    #[test]
    fn correct_network_and_stream_rate_units() {
        assert_eq!(mbps(192000.), "192 kbps");
        assert_eq!(mbps(1500000. * 8.), "12.0 Mbps");
    }
}
