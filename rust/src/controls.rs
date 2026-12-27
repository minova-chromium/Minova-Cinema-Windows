use super::*;
use video::Player;

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Debug)]
pub(super) enum Shadow {
    #[default]
    Off,
    Low,
    Medium,
    High,
}

impl Shadow {
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
        }
    }

    pub fn shader(self) -> Option<PathBuf> {
        if self == Self::Off {
            return None;
        }
        let name = format!("ShadowDetail_{}.glsl", self.label().to_lowercase());
        let exe = std::env::current_exe().ok()?;
        let folder = exe.parent()?;
        let path = folder.join("shaders").join(&name);
        if path.is_file() {
            return Some(path);
        }
        let dev = folder.parent()?.parent()?.join("assets/shaders").join(name);
        dev.is_file().then_some(dev)
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct PreferencesData {
    device: String,
    recent: Vec<MediaPrefs>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct MediaPrefs {
    key: String,
    shadow: Shadow,
    audio: Option<Signature>,
    subtitles: Option<Signature>,
    subtitles_off: bool,
}

impl PreferencesData {
    fn remember(&mut self, key: &str) -> &mut MediaPrefs {
        let entry = if let Some(i) = self.recent.iter().position(|v| v.key == key) {
            self.recent.remove(i)
        } else {
            MediaPrefs {
                key: key.to_owned(),
                ..Default::default()
            }
        };
        self.recent.insert(0, entry);
        self.recent.truncate(250);
        &mut self.recent[0]
    }
}

fn media_key(base: &str, item: &Title) -> String {
    if item.kind == "episode" && !item.show_key.is_empty() {
        format!("{base}/show/{}", item.show_key)
    } else {
        format!("{base}/{}/{}", item.kind, item.key)
    }
}

// Track numbers are local to a file. Match language and role across episodes,
// then use the remaining characteristics to break ties.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Signature {
    language: String,
    role: String,
    title: String,
    channels: String,
    codec: String,
    external: bool,
}

fn language(code: &str) -> String {
    let lower = code.trim().to_ascii_lowercase();
    match lower.split(['-', '_']).next().unwrap_or_default() {
        "und" => "",
        "eng" => "en",
        "dut" | "nld" => "nl",
        "ger" | "deu" => "de",
        "fre" | "fra" => "fr",
        "spa" => "es",
        "ita" => "it",
        "jpn" => "ja",
        other => other,
    }
    .to_owned()
}

pub(super) fn seek_button(ui: &Ui, at: Pos2, forward: bool, mini: bool) -> bool {
    let tooltip = if forward {
        "Forward 10 seconds"
    } else {
        "Back 10 seconds"
    };
    let side = if mini { 32. } else { 40. };
    let b = Rect::from_center_size(at, Vec2::splat(side));
    let a = hit(ui, b, ("seek-ten", forward)).on_hover_text(tooltip);
    a.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, tooltip));
    let hot = a.hovered() || a.has_focus();
    if hot || mini {
        ui.painter().circle_filled(
            at,
            side / 2.,
            if hot {
                RAISED
            } else {
                Color32::from_black_alpha(95)
            },
        );
    }
    let ink = if hot { CYAN } else { WHITE };
    let radius = if mini { 10. } else { 11.5 };
    let dir = if forward { 1. } else { -1. };
    let c = at + vec2(0., 1.);
    let stroke = Stroke::new(1.65_f32, ink);
    let arc = (0..=32)
        .map(|i| {
            let t = -std::f32::consts::FRAC_PI_2 - i as f32 * (std::f32::consts::TAU - 0.92) / 32.;
            c + vec2(t.cos() * dir, t.sin()) * radius
        })
        .collect();
    ui.painter().add(Shape::line(arc, stroke));
    let tip = c - vec2(0., radius);
    ui.painter().add(Shape::line(
        vec![
            tip + vec2(-3.3 * dir, -3.1),
            tip,
            tip + vec2(-3.3 * dir, 3.1),
        ],
        stroke,
    ));
    center(ui, c, "10", if mini { 10. } else { 11. }, ink, "bold");
    a.clicked()
}

pub(super) fn language_name(code: &str) -> String {
    let name = match language(code).as_str() {
        "" => return String::new(),
        "en" => "English",
        "nl" => "Dutch",
        "de" => "German",
        "fr" => "French",
        "es" => "Spanish",
        "it" => "Italian",
        "ja" => "Japanese",
        "pt" | "por" => "Portuguese",
        "zh" | "chi" | "zho" => "Chinese",
        "ko" | "kor" => "Korean",
        "ru" | "rus" => "Russian",
        "pl" | "pol" => "Polish",
        "tr" | "tur" => "Turkish",
        "ar" | "ara" => "Arabic",
        "cs" | "ces" | "cze" => "Czech",
        "da" | "dan" => "Danish",
        "sv" | "swe" => "Swedish",
        "no" | "nor" | "nb" | "nob" => "Norwegian",
        "fi" | "fin" => "Finnish",
        "hu" | "hun" => "Hungarian",
        "el" | "ell" | "gre" => "Greek",
        "ro" | "ron" | "rum" => "Romanian",
        "hi" | "hin" => "Hindi",
        "uk" | "ukr" => "Ukrainian",
        "he" | "heb" => "Hebrew",
        "th" | "tha" => "Thai",
        "vi" | "vie" => "Vietnamese",
        "id" | "ind" => "Indonesian",
        "ca" | "cat" => "Catalan",
        "hr" | "hrv" => "Croatian",
        "sk" | "slk" | "slo" => "Slovak",
        "bg" | "bul" => "Bulgarian",
        "sr" | "srp" => "Serbian",
        "fa" | "fas" | "per" => "Persian",
        _ => return code.trim().to_ascii_uppercase(),
    };
    if let Some((_, region)) = code.split_once(['-', '_']) {
        format!("{name} ({})", region.to_ascii_uppercase())
    } else {
        name.to_owned()
    }
}

impl Signature {
    fn read(p: &Player, i: usize) -> Self {
        let get = |key: &str| p.get(&format!("track-list/{i}/{key}"));
        let title = get("title").trim().to_lowercase();
        let role = if title.contains("commentary") {
            "commentary"
        } else if get("forced") == "yes" || title.contains("forced") {
            "forced"
        } else if get("hearing-impaired") == "yes"
            || title.contains("sdh")
            || title.contains("closed caption")
        {
            "hearing-impaired"
        } else if get("visual-impaired") == "yes"
            || title.contains("audio description")
            || title.contains("descriptive audio")
        {
            "descriptive"
        } else {
            "regular"
        };
        Self {
            language: language(&get("lang")),
            title,
            role: role.to_owned(),
            channels: get("audio-channels"),
            codec: get("codec"),
            external: get("external") == "yes",
        }
    }

    fn score(&self, candidate: &Self) -> Option<u8> {
        if self.role != candidate.role {
            return None;
        }
        let title = !self.title.is_empty() && self.title == candidate.title;
        if self.language.is_empty() && !title
            || !self.language.is_empty() && self.language != candidate.language
        {
            return None;
        }
        Some(
            8 * u8::from(title)
                + 4 * u8::from(self.external == candidate.external)
                + 2 * u8::from(!self.channels.is_empty() && self.channels == candidate.channels)
                + u8::from(!self.codec.is_empty() && self.codec == candidate.codec),
        )
    }
}

fn restore_track(p: &Player, count: usize, kind: &str, prop: &str, preferred: &Signature) {
    let mut ranked = (0..count)
        .filter(|i| p.get(&format!("track-list/{i}/type")) == kind)
        .filter_map(|i| {
            preferred
                .score(&Signature::read(p, i))
                .map(|score| (score, i))
        })
        .collect::<Vec<_>>();
    ranked.sort_unstable_by(|a, b| b.cmp(a));
    if let Some(&(score, i)) = ranked.first()
        && ranked.get(1).is_none_or(|v| v.0 < score)
    {
        let id = p.get(&format!("track-list/{i}/id"));
        if !id.is_empty() && p.get(prop) != id {
            p.set(prop, &id);
        }
    }
}

fn device_present(p: &Player, id: &str) -> bool {
    id.starts_with("wasapi/")
        && (0..p
            .get("audio-device-list/count")
            .parse::<usize>()
            .unwrap_or(0)
            .min(60))
            .any(|i| p.get(&format!("audio-device-list/{i}/name")) == id)
}

#[derive(Default)]
pub(super) struct Controls {
    pub(super) device: String,
    key: Option<String>,
    restored: bool,
    device_check: Option<Instant>,
    notice: Option<(Instant, &'static str)>,
}

impl Controls {
    pub fn begin(
        &mut self,
        data: &mut PreferencesData,
        request: &Playback,
        server: Option<&Server>,
        p: &mut Player,
    ) {
        *self = Self::default();
        if !request.trailer
            && let (Some(t), Some(s)) = (&request.item, server)
        {
            // Share the account-scoped server identity with the artwork cache.
            // Switching between the saved address and the LAN address should
            // not reset a series' language or picture preferences.
            let key = media_key(&offline::artwork_scope(s), t);
            if let Some(pref) = data.recent.iter().find(|m| m.key == key)
                && !p.set_shadow(pref.shadow)
            {
                self.notify("Shadow filter unavailable");
            }
            self.key = Some(key);
        }
        self.output(p, &data.device);
    }

    fn output(&mut self, p: &Player, id: &str) -> bool {
        // Never send the old endpoint's boosted volume to an unknown new
        // endpoint, even during the short interval before its profile loads.
        let next = if device_present(p, id) { id } else { "auto" };
        let lower = p.ready && !self.device.is_empty() && self.device != next && p.volume > 75.;
        if lower && !p.set("volume", "75") {
            self.notify("Could not switch audio output");
            return false;
        }
        if next != "auto" && p.set("audio-device", next) {
            self.device = id.to_owned();
            self.device_check = Some(Instant::now());
            return true;
        }
        self.device_check = None;
        if !p.set("audio-device", "auto") {
            if lower {
                p.set("volume", &p.volume.to_string());
            }
            self.notify("Could not switch audio output");
            return false;
        }
        if lower && self.device == "auto" {
            p.set("volume", &p.volume.to_string());
        }
        self.device = "auto".into();
        if id.is_empty() || id == "auto" {
            return true;
        }
        self.notify("Output unavailable  ·  Using Windows default");
        false
    }

    pub fn update(&mut self, data: &PreferencesData, p: &Player) {
        if !p.ready || p.error {
            return;
        }
        if self
            .device_check
            .is_some_and(|last| last.elapsed() > Duration::from_secs(3))
        {
            self.device_check = Some(Instant::now());
            if !device_present(p, &data.device) {
                self.device_check = None;
                if self.output(p, "auto") {
                    self.notify("Output unavailable  ·  Using Windows default");
                }
            }
        }
        if self.restored {
            return;
        }
        let count = p
            .get("track-list/count")
            .parse::<usize>()
            .unwrap_or(0)
            .min(150);
        if count == 0 {
            return;
        }
        self.restored = true;
        if let Some(key) = &self.key
            && let Some(pref) = data.recent.iter().find(|m| m.key == *key)
        {
            if let Some(audio) = &pref.audio {
                restore_track(p, count, "audio", "aid", audio);
            }
            if pref.subtitles_off {
                p.set("sid", "no");
            } else if let Some(sub) = &pref.subtitles {
                restore_track(p, count, "sub", "sid", sub);
            }
        }
    }

    pub fn select(
        &mut self,
        p: &Player,
        data: &mut PreferencesData,
        prop: &str,
        id: &str,
        index: Option<usize>,
    ) -> bool {
        if prop == "audio-device" {
            if !self.output(p, id) {
                return false;
            }
            data.device = id.into();
            return true;
        }
        let signature = index.map(|i| Signature::read(p, i));
        if !p.set(prop, id) {
            self.notify("Track unavailable");
            return false;
        }
        if let Some(key) = &self.key {
            let pref = data.remember(key);
            if prop == "aid" {
                pref.audio = signature;
            } else {
                pref.subtitles_off = id == "no";
                pref.subtitles = signature;
            }
        }
        true
    }

    pub(super) fn scope_note(&self) -> &'static str {
        if self.key.as_ref().is_some_and(|k| k.contains("/show/")) {
            "Saved for this series."
        } else if self.key.is_some() {
            "Saved for this title."
        } else {
            "For this playback only."
        }
    }

    pub fn shadow_menu(&mut self, ui: &mut Ui, p: &mut Player, data: &mut PreferencesData) -> bool {
        let mut changed = false;
        for mode in [Shadow::Off, Shadow::Low, Shadow::Medium, Shadow::High] {
            let (r, a) = ui.allocate_exact_size(vec2(347., 39.), Sense::click());
            playback::menu_focus(ui, &a);
            let active = mode == p.shadow;
            if a.hovered() || a.has_focus() || active {
                fill(
                    ui,
                    r,
                    9,
                    if active {
                        Color32::from_rgb(10, 55, 64)
                    } else {
                        RAISED
                    },
                );
            }
            if active {
                glyph(ui, r.left_center() + vec2(17., 0.), CHECK, 14., CYAN);
            }
            text(
                ui,
                r.left_center() + vec2(36., 0.),
                mode.label(),
                15.,
                if active { CYAN } else { WHITE },
                "semibold",
            );
            if a.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                if p.set_shadow(mode) {
                    if let Some(key) = &self.key {
                        data.remember(key).shadow = mode;
                    }
                    changed = true;
                } else {
                    self.notify("Shadow filter unavailable");
                }
            }
        }
        ui.add_space(8.);
        let (r, _) = ui.allocate_exact_size(vec2(345., 48.), Sense::hover());
        let save = self.scope_note();
        lines(
            ui,
            r.min + vec2(4., 0.),
            &format!("Brightens dark scenes while preserving deep blacks and highlights. {save}"),
            338.,
            3,
            14.,
            DIM,
            "body",
        );
        changed
    }

    pub fn notify(&mut self, msg: &'static str) {
        self.notice = Some((Instant::now(), msg));
    }

    pub fn toast(&self, ui: &Ui, r: Rect) {
        if let Some((at, msg)) = self.notice
            && at.elapsed() < Duration::from_secs(3)
        {
            let width = ui
                .painter()
                .layout_no_wrap(msg.into(), font(14., "semibold"), WHITE)
                .size()
                .x
                + 36.;
            let b = Rect::from_center_size(pos2(r.center().x, r.top() + 115.), vec2(width, 36.));
            fill(ui, b, 18, PANEL);
            center(ui, b.center(), msg, 14., WHITE, "semibold");
            ui.ctx()
                .request_repaint_after(Duration::from_secs(3).saturating_sub(at.elapsed()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn episode_settings_follow_show_and_server() {
        let mut t = Title {
            key: "34".into(),
            kind: "episode".into(),
            show_key: "16".into(),
            ..Default::default()
        };
        let a = media_key("a", &t);
        t.key = "35".into();
        assert_eq!(a, media_key("a", &t));
        assert_ne!(a, media_key("b", &t));
        t.show_key = "15".into();
        assert_ne!(a, media_key("a", &t));
    }

    #[test]
    fn restore_only_matching_language_and_role() {
        let sig = |lang: &str, role: &str| Signature {
            language: language(lang),
            role: role.to_owned(),
            ..Default::default()
        };
        let s = sig("nld", "regular");
        assert!(s.score(&sig("nl-NL", "regular")).is_some());
        assert_eq!(s.score(&sig("eng", "regular")), None);
        assert_eq!(s.score(&sig("dut", "commentary")), None);
        assert_eq!(s.score(&sig("nl", "forced")), None);
        assert_eq!(sig("und", "regular").score(&sig("und", "regular")), None);
    }

    #[test]
    fn track_names_resolve_aliases_without_losing_regions() {
        assert_eq!(language_name("nld"), "Dutch");
        assert_eq!(language_name("DUT"), "Dutch");
        assert_eq!(language_name("pt-BR"), "Portuguese (BR)");
        assert_eq!(language_name("und"), "");
        assert_eq!(language_name("xyz"), "XYZ");
    }

    #[test]
    fn numbered_seeks_have_independent_click_targets_at_both_sizes() {
        let ctx = Context::default();
        style(&ctx);
        for mini in [false, true] {
            let at = pos2(100., 100.);
            let next = at + vec2(if mini { 37. } else { 48. }, 0.);
            let frame = |pos: Pos2, press: Option<bool>| {
                let mut raw = RawInput::default();
                raw.events.push(Event::PointerMoved(pos));
                if let Some(pressed) = press {
                    raw.events.push(Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    });
                }
                let mut results = (false, false);
                let _ = ctx.run(raw, |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        results = (
                            seek_button(ui, at, false, mini),
                            seek_button(ui, next, true, mini),
                        );
                    });
                });
                results
            };
            for (p, expected) in [(at, (true, false)), (next, (false, true))] {
                frame(p, None);
                frame(p, Some(true));
                assert_eq!(frame(p, Some(false)), expected);
            }
        }
    }

    #[test]
    fn settings_round_trip_and_retention() {
        let mut data = PreferencesData::default();
        for i in 0..250 {
            data.remember(&i.to_string());
        }
        data.remember("0").shadow = Shadow::Low;
        data.remember("251").subtitles_off = true;
        let encoded = serde_json::to_string(&data).unwrap();
        let saved: PreferencesData = serde_json::from_str(&encoded).unwrap();
        assert_eq!(saved.recent.len(), 250);
        assert!(saved.recent[0].subtitles_off);
        assert_eq!(saved.recent[1].shadow, Shadow::Low);
        assert!(!saved.recent.iter().any(|v| v.key == "1"));
    }
}
