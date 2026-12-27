//! Keep alternate files distinct from sequential parts of one Plex movie.
use super::*;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Options {
    pub best: bool,
    // Both sides are opaque hashes. No file names, servers or account tokens on disk.
    overrides: BTreeMap<String, String>,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            best: true,
            overrides: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Version {
    pub media_index: usize,
    pub part_index: usize,
    part: String,
    width: u64,
    height: u64,
    tier: u64,
    hdr: String,
    bitrate: u64,
    codec: String,
    audio: String,
    channels: u64,
    duration_ms: u64,
}

fn rows(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn num(v: &Value) -> u64 {
    v.as_u64()
        .or_else(|| v.as_str()?.parse().ok())
        .unwrap_or_default()
}
fn codec(v: &Value) -> String {
    let c = v.as_str().unwrap_or_default();
    if c.len() <= 14
        && c.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        c.to_ascii_uppercase()
    } else {
        String::new()
    }
}

fn signal(v: &Value) -> &'static str {
    let yes = |flag: &Value| {
        flag.as_bool() == Some(true) || num(flag) > 0 || flag.as_str() == Some("true")
    };
    if [
        "DOVIPresent",
        "doviPresent",
        "DOVIProfile",
        "doviProfile",
        "DOVIRPUPresent",
    ]
    .iter()
    .any(|key| yes(&v[*key]))
    {
        return "Dolby Vision";
    }
    let mut result = "";
    for key in [
        "videoDynamicRange",
        "dynamicRange",
        "hdrFormat",
        "displayTitle",
        "extendedDisplayTitle",
        "colorTrc",
        "colorTransfer",
    ] {
        let Some(field) = v[key].as_str() else {
            continue;
        };
        let lower = field.to_ascii_lowercase();
        if lower.contains("dolby vision") || lower.contains("dovi") || lower == "dv" {
            return "Dolby Vision";
        }
        let name = if lower.contains("hdr10+") || lower.contains("hdr10 plus") {
            "HDR10+"
        } else if lower.contains("hdr10") {
            "HDR10"
        } else if lower.contains("hlg") || lower == "arib-std-b67" {
            "HLG"
        } else if lower.contains("hdr") || matches!(lower.as_str(), "pq" | "smpte2084") {
            "HDR"
        } else {
            continue;
        };
        if signal_rank(name) > signal_rank(result) {
            result = name;
        }
    }
    result
}
fn signal_rank(hdr: &str) -> u8 {
    match hdr {
        "Dolby Vision" => 5,
        "HDR10+" => 4,
        "HDR10" => 3,
        "HLG" => 2,
        "HDR" => 1,
        _ => 0,
    }
}
fn track(part: &Value, ty: u64) -> &Value {
    rows(&part["Stream"])
        .iter()
        .filter(|s| num(&s["streamType"]) == ty)
        .min_by_key(|s| !(num(&s["selected"]) == 1 || s["selected"] == true))
        .unwrap_or(&Value::Null)
}
fn signal_of(media: &Value, part: &Value, video: &Value) -> &'static str {
    [video, media, part]
        .into_iter()
        .map(signal)
        .max_by_key(|s| signal_rank(s))
        .unwrap_or_default()
}

/// Report the best signal Plex advertises for this library item. The player
/// overrides this with metadata for the chosen file, even when it is SDR.
pub(crate) fn hdr(item: &Value) -> String {
    std::iter::once(signal(item))
        .chain(rows(&item["Media"]).iter().flat_map(|m| {
            std::iter::once(signal(m)).chain(
                rows(&m["Part"])
                    .iter()
                    .map(move |p| signal_of(m, p, track(p, 1))),
            )
        }))
        .max_by_key(|s| signal_rank(s))
        .unwrap_or_default()
        .into()
}

fn resolution(media: &Value, width: u64, height: u64) -> u64 {
    let declared = match media["videoResolution"]
        .as_str()
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "4k" | "uhd" => 2160,
        "8k" => 4320,
        value => value
            .trim_end_matches('p')
            .parse::<u64>()
            .unwrap_or_else(|_| num(&media["videoResolution"])),
    };
    if (100..=9000).contains(&declared) {
        return declared;
    }
    match width {
        7680.. => 4320,
        3840.. => 2160,
        1920.. => 1080,
        1280.. => 720,
        _ => height,
    }
}

pub(crate) fn parse(item: &Value) -> Vec<Version> {
    rows(&item["Media"])
        .iter()
        .enumerate()
        .filter_map(|(media_index, m)| {
            // Part[1] can be the second half of a film. Offer one choice per Media,
            // keeping the actual Plex indexes even if earlier entries are unusable.
            let (part_index, p, path) =
                rows(&m["Part"]).iter().enumerate().find_map(|(i, p)| {
                    if ["exists", "accessible"].iter().any(|k| {
                        p[*k] == false
                            || p[*k] == 0
                            || matches!(p[*k].as_str(), Some("0" | "false"))
                    }) {
                        return None;
                    }
                    let key = stream::original_path(p["key"].as_str()?).ok()?;
                    Some((i, p, key))
                })?;
            let video = track(p, 1);
            let audio = track(p, 2);
            let first = |a, b| if a > 0 { a } else { b };
            let width = first(num(&m["width"]), num(&video["width"]));
            let height = first(num(&m["height"]), num(&video["height"]));
            let codec_of = |field: &str, source: &Value| {
                if source["codec"].is_string() {
                    codec(&source["codec"])
                } else {
                    codec(&m[field])
                }
            };
            Some(Version {
                media_index,
                part_index,
                part: path.into(),
                width,
                height,
                tier: resolution(m, width, height),
                hdr: signal_of(m, p, video).into(),
                bitrate: first(num(&m["bitrate"]), num(&video["bitrate"])),
                codec: codec_of("videoCodec", video),
                audio: codec_of("audioCodec", audio),
                channels: first(num(&audio["channels"]), num(&m["audioChannels"])),
                duration_ms: num(&m["duration"]),
            })
        })
        .collect()
}

impl Version {
    fn fingerprint(&self) -> String {
        // A Plex part ID survives media reordering and changes to its timestamp.
        let id = self
            .part
            .strip_prefix("/library/parts/")
            .and_then(|tail| tail.split('/').next())
            .unwrap_or_default();
        offline::digest(&["version", id])
    }
    fn quality(&self) -> (u64, u64, bool, u64, u64, std::cmp::Reverse<usize>) {
        (
            self.tier,
            self.bitrate,
            !self.hdr.is_empty(),
            self.channels,
            self.width.saturating_mul(self.height),
            std::cmp::Reverse(self.media_index),
        )
    }
    pub fn resolution(&self) -> String {
        match self.tier {
            0 => format!("Version {}", self.media_index + 1),
            2160 => "4K".into(),
            4320 => "8K".into(),
            n => format!("{n}p"),
        }
    }
    pub fn label(&self) -> String {
        let mut parts = vec![self.resolution()];
        if !self.hdr.is_empty() {
            parts.push(self.hdr.clone());
        }
        if !self.codec.is_empty() {
            parts.push(self.codec.clone());
        }
        if self.bitrate > 0 {
            parts.push(format!("{:.1} Mbps", self.bitrate as f64 / 1000.));
        }
        let mut audio = self.audio.clone();
        let channels = match self.channels {
            0 => String::new(),
            1 => "Mono".into(),
            2 => "Stereo".into(),
            6 => "5.1".into(),
            8 => "7.1".into(),
            n => format!("{n} ch"),
        };
        if !channels.is_empty() {
            audio.push(' ');
            audio.push_str(&channels);
        }
        if !audio.is_empty() {
            parts.push(audio.trim().into());
        }
        parts.join(" · ")
    }
}
pub(crate) fn current(t: &Title) -> Option<&Version> {
    let path = stream::original_path(&t.part).ok()?;
    t.versions.iter().find(|v| v.part == path)
}

impl Options {
    fn identity(scope: &str, key: &str) -> String {
        offline::digest(&["version-choice", scope, key])
    }
    fn automatic<'a>(&self, versions: &'a [Version]) -> Option<&'a Version> {
        if self.best {
            versions.iter().max_by_key(|v| v.quality())
        } else {
            versions.first()
        }
    }
    fn selected<'a>(&self, id: &str, versions: &'a [Version]) -> Option<&'a Version> {
        let saved = self.overrides.get(id)?;
        versions.iter().find(|v| v.fingerprint() == *saved)
    }
    fn save(&mut self, id: String, choice: Option<&Version>) {
        if let Some(v) = choice {
            self.overrides.insert(id, v.fingerprint());
        } else {
            self.overrides.remove(&id);
        }
    }

    pub(super) fn remember(&mut self, server: &Server, key: &str, v: &Version) {
        self.save(
            Self::identity(&offline::artwork_scope(server), key),
            Some(v),
        );
    }

    pub(super) fn select(&self, server: &Server, t: &mut Title) {
        if t.versions.is_empty() {
            return;
        }
        let requested = if self.overrides.is_empty() {
            None
        } else {
            self.selected(
                &Self::identity(&offline::artwork_scope(server), &t.key),
                &t.versions,
            )
        }
        .or_else(|| self.automatic(&t.versions));
        if let Some(v) = requested {
            t.part = v.part.clone();
            t.original_width = v.width;
            t.original_height = v.height;
            t.hdr = v.hdr.clone();
            if v.duration_ms > 0 {
                t.duration = v.duration_ms as f64 / 1000.;
            }
        }
    }
}

pub(crate) fn protected(t: &Title, enabled: bool) -> bool {
    enabled && t.kind == "episode" && !t.watched
}

pub(crate) fn masked(t: &Title) -> Title {
    let mut display = t.clone();
    display.name = if t.episode == 0 {
        "Episode".into()
    } else {
        format!("Episode {}", t.episode)
    };
    display.summary.clear();
    display.tagline.clear();
    display.wide.clear();
    display.clear_logo.clear();
    display.cast.clear();
    display
}

impl Options {
    /// Returns true only if a preference actually changed. Loading Plex's
    /// available versions or hovering a row must never write to disk.
    pub(super) fn picker(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        s: &Server,
        t: &Title,
        versions: &[Version],
    ) -> bool {
        if versions.len() < 2 || !ui.is_rect_visible(area) {
            return false;
        }
        let scope_id = Id::new(("version-scope", &s.id, &s.base, &s.token));
        let scope = ui.data_mut(|d| {
            d.get_temp_mut_or_insert_with::<String>(scope_id, || offline::artwork_scope(s))
                .clone()
        });
        let id = Self::identity(&scope, &t.key);
        let saved = self.selected(&id, versions);
        let auto = self.automatic(versions).unwrap();
        let selected = saved.unwrap_or(auto);
        let caption = if selected.tier == 0 {
            selected.resolution()
        } else if saved.is_some() {
            format!("V{} · {}", selected.media_index + 1, selected.resolution())
        } else {
            format!("Auto · {}", selected.resolution())
        };
        let mut change = None;
        library::select_menu(ui, area, &id, &caption, |ui| {
            ui.set_min_width(360.);
            ui.spacing_mut().interact_size.y = 36.;
            let title = if t.kind == "episode" {
                format!("Version for S{} E{}", t.season, t.episode)
            } else {
                "Playback version".into()
            };
            ui.label(RichText::new(title).font(font(17., "bold")));
            let default = if self.best {
                "Best available"
            } else {
                "Plex order"
            };
            if ui
                .selectable_label(
                    saved.is_none(),
                    RichText::new(format!("Auto · {default} · {}", auto.resolution()))
                        .font(font(15., "semibold")),
                )
                .clicked()
            {
                change = Some(None);
            }
            ui.separator();
            for v in versions {
                let chosen = saved.is_some_and(|s| s.media_index == v.media_index);
                let label = format!("{}   {}", v.media_index + 1, v.label());
                if ui
                    .selectable_label(chosen, RichText::new(label).font(font(14., "body")))
                    .clicked()
                {
                    change = Some(Some(v));
                }
            }
            ui.label(
                RichText::new(if t.kind == "episode" {
                    "Saved for this episode on this PC."
                } else {
                    "Saved for this movie on this PC."
                })
                .font(font(13., "body"))
                .color(DIM),
            );
        });
        if ui.rect_contains_pointer(area) && !ui.memory(|m| m.any_popup_open()) {
            ui.interact(area, ui.id().with(("version-hint", &id)), Sense::hover())
                .on_hover_text(format!("Choose a version · {}", selected.label()));
        }
        if let Some(choice) = change
            && choice.map(|v| v.media_index) != saved.map(|v| v.media_index)
        {
            self.save(id, choice);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn fixture() -> (Server, Title) {
        let server = Server {
            base: "https://example.invalid:32400".into(),
            name: "Test".into(),
            token: "dummy-media-token".into(),
            id: "dummy-client".into(),
        };
        let item = plex::parse(&json!({
            "type":"movie","ratingKey":"71","viewOffset":61000,
            "Media":[
                {"width":4096,"height":2160,"Part":[{"key":"//foreign/file"}]},
                {"width":1920,"height":1080,"bitrate":8000,"Part":[{"key":"/library/parts/80/123/file.mp4"}]},
                {"width":"3840","height":"1608","duration":"7200000","bitrate":"40000","videoResolution":"4k",
                 "Part":[{"id":"84"},{"key":"/library/parts/85/456/file.mkv?X-Plex-Token=private","Stream":[
                    {"streamType":1,"codec":"hevc","DOVIPresent":true,"displayTitle":"4K DoVi/HDR10 (HEVC Main 10)"},
                    {"streamType":"2","codec":"eac3","channels":"6"}
                 ]},{"key":"/library/parts/86/456/file.mkv"}]},
                {"width":3840,"height":2160,"videoDynamicRange":"HDR10","bitrate":2000,"Part":[{"key":"/library/parts/87/other.mkv"}]}
            ]
        }));
        (server, item)
    }

    #[test]
    fn best_original_and_stream_keep_the_same_part_and_dimensions() {
        let (s, mut t) = fixture();
        assert_eq!(t.versions.len(), 3);
        Options::default().select(&s, &mut t);
        assert_eq!(t.part, "/library/parts/85/456/file.mkv");
        assert_eq!((t.original_width, t.original_height), (3840, 1608));
        assert_eq!(t.duration, 7200.);
        assert_eq!(t.offset, 61.);
        assert_eq!(t.hdr, "Dolby Vision");
        assert_eq!(
            current(&t).unwrap().label(),
            "4K · Dolby Vision · HEVC · 40.0 Mbps · EAC3 5.1"
        );
        let (direct, _) = stream::resolve(&s, &t, true).unwrap();
        assert_eq!(direct, format!("{}{}", s.base, t.part));
        let (path, _) = stream::resolve(&s, &t, false).unwrap();
        assert!(path.contains("mediaIndex=2&partIndex=1"));
        assert!(!path.contains("private"));
    }

    #[test]
    fn manual_choice_follows_the_part_in_a_reordered_library_and_is_scoped() {
        let (s, mut t) = fixture();
        let mut options = Options::default();
        options.remember(&s, &t.key, &t.versions[0]);
        let raw = serde_json::to_string(&options).unwrap();
        assert!(!raw.contains(&s.base) && !raw.contains(&s.token) && !raw.contains("/library/"));
        let options: Options = serde_json::from_str(&raw).unwrap();
        t.versions.reverse();
        t.versions[2].part = "/library/parts/80/9999/file.mp4".into();
        options.select(&s, &mut t);
        assert_eq!(t.part, "/library/parts/80/9999/file.mp4");
        assert_eq!((t.original_width, t.original_height), (1920, 1080));
        assert!(t.hdr.is_empty());
        let other = Server {
            token: "another-profile".into(),
            ..s.clone()
        };
        options.select(&other, &mut t);
        assert_eq!(t.part, "/library/parts/85/456/file.mkv");
        t.versions.pop();
        options.select(&s, &mut t);
        assert_eq!(t.part, "/library/parts/85/456/file.mkv");
    }

    #[test]
    fn disabling_best_uses_first_playable_and_ten_bit_alone_does_not_claim_hdr() {
        let (s, mut t) = fixture();
        Options {
            best: false,
            ..Default::default()
        }
        .select(&s, &mut t);
        assert_eq!(t.part, "/library/parts/80/123/file.mp4");
        assert!(hdr(&json!({"Media":[{"videoProfile":"main 10","bitDepth":10}]})).is_empty());
        assert_eq!(
            hdr(&json!({"Media":[{"videoDynamicRange":"HDR10+"}]})),
            "HDR10+"
        );
        assert_eq!(
            hdr(
                &json!({"Media":[{"Part":[{"Stream":[{"streamType":"1","colorTrc":"smpte2084"}]}]}]})
            ),
            "HDR"
        );
    }

    #[test]
    fn hiding_spoilers_keeps_the_episode_address_and_its_progress() {
        let mut t = Title {
            kind: "episode".into(),
            key: "7".into(),
            episode: 4,
            name: "Spoiler".into(),
            summary: "Twist".into(),
            wide: "/thumb".into(),
            poster: "/series".into(),
            tagline: "Secret".into(),
            offset: 79.,
            ..Default::default()
        };
        assert!(protected(&t, true));
        assert!(!protected(&t, false));
        let hidden = masked(&t);
        assert_eq!(hidden.name, "Episode 4");
        assert!(hidden.summary.is_empty() && hidden.wide.is_empty() && hidden.tagline.is_empty());
        assert_eq!(hidden.poster, "/series");
        assert_eq!(hidden.offset, 79.);
        assert_eq!(hidden.key, "7");
        assert_eq!(t.name, "Spoiler");
        t.watched = true;
        assert!(!protected(&t, true));
        t.kind = "movie".into();
        t.watched = false;
        assert!(!protected(&t, true));
    }
}
