use super::*;
use serde_json::Value;
use url::Url;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub(crate) enum Source {
    DirectPlay,
    Trailer,
    PlexStream,
    Local,
}

impl Source {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::DirectPlay => "Direct Play",
            Self::PlexStream => "Plex stream",
            Self::Local => "Local file",
            Self::Trailer => "Trailer",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Decision {
    #[default]
    Unknown,
    Copy,
    Transcode,
}

impl Decision {
    fn parse(value: &Value) -> Self {
        match value
            .as_str()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "copy" | "directstream" => Self::Copy,
            "transcode" => Self::Transcode,
            _ => Self::Unknown,
        }
    }

    fn action(self) -> Option<&'static str> {
        match self {
            Self::Copy => Some("Copied"),
            Self::Transcode => Some("Converted"),
            Self::Unknown => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub(super) struct Diagnostics {
    pub limit: Limit,
    overall: Decision,
    video: Decision,
    audio: Decision,
}

// Only retain normalized decisions. A raw Plex response can contain paths,
// server names and credentials that should never reach the playback overlay.
fn selected_flag(item: &Value) -> Option<bool> {
    let flag = &item["selected"];
    if flag.is_null() {
        return None;
    }
    Some(
        flag.as_bool() == Some(true)
            || flag.as_i64() == Some(1)
            || matches!(flag.as_str(), Some("1" | "true")),
    )
}

fn selected<'a>(items: impl Iterator<Item = &'a Value>) -> Option<&'a Value> {
    let mut first = None;
    for item in items {
        match selected_flag(item) {
            Some(true) => return Some(item),
            None if first.is_none() => first = Some(item),
            _ => {}
        }
    }
    first
}

fn entries(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

// Plex may return all originals with no selected flag, or only the negotiated
// one. Prefer explicit flags and otherwise follow the requested indexes.
fn selected_at<'a>(items: impl Iterator<Item = &'a Value>, index: usize) -> Option<&'a Value> {
    let mut matched = None;
    let mut count = 0;
    let mut single = None;
    for (i, item) in items.enumerate() {
        count += 1;
        match selected_flag(item) {
            Some(true) => return Some(item),
            Some(false) => continue,
            None => {
                single = Some(item);
                if i == index {
                    matched = Some(item);
                }
            }
        }
    }
    if count == 1 { single } else { matched }
}

impl Diagnostics {
    fn read_decision(&mut self, reply: &Value, media_index: usize, part_index: usize) {
        let Some(media) = selected_at(
            entries(&reply["MediaContainer"]["Metadata"]).flat_map(|item| entries(&item["Media"])),
            media_index,
        ) else {
            return;
        };
        let Some(part) = selected_at(entries(&media["Part"]), part_index) else {
            return;
        };
        let track = |kind: u64, field: &str| {
            let item = selected(entries(&part["Stream"]).filter(|s| {
                let ty = &s["streamType"];
                ty.as_u64().or_else(|| ty.as_str()?.parse().ok()) == Some(kind)
            }));
            for value in [
                item.map(|s| &s["decision"]),
                part.get(field),
                media.get(field),
            ]
            .into_iter()
            .flatten()
            {
                let d = Decision::parse(value);
                if d != Decision::Unknown {
                    return d;
                }
            }
            Decision::Unknown
        };
        self.video = track(1, "videoDecision");
        self.audio = track(2, "audioDecision");
        let container = Decision::parse(&part["decision"]);
        let untyped_conversion = entries(&part["Stream"]).any(|track| {
            track["streamType"].is_null()
                && selected_flag(track) != Some(false)
                && Decision::parse(&track["decision"]) == Decision::Transcode
        });
        self.overall = if untyped_conversion
            || [self.video, self.audio, container].contains(&Decision::Transcode)
        {
            Decision::Transcode
        } else if container == Decision::Copy
            || (self.video == Decision::Copy && self.audio == Decision::Copy)
        {
            Decision::Copy
        } else {
            Decision::Unknown
        };
    }

    pub fn video_action(self) -> Option<&'static str> {
        self.video.action()
    }
    pub fn audio_action(self) -> Option<&'static str> {
        self.audio.action()
    }
}

impl Playback {
    pub(super) fn delivery_label(&self) -> &'static str {
        match (self.source, self.diagnostics.overall) {
            (Source::PlexStream, Decision::Copy) => "Direct Stream",
            (Source::PlexStream, Decision::Transcode) => "Transcode",
            _ => self.source.label(),
        }
    }

    pub(super) fn delivery_hint(&self) -> &'static str {
        match self.source {
            Source::DirectPlay => "Original file from Plex. Picture enhancement runs on this PC.",
            Source::PlexStream => match self.diagnostics.overall {
                Decision::Copy => "Plex repackaged the original tracks for streaming.",
                Decision::Transcode
                    if self.diagnostics.video == Decision::Copy
                        && self.diagnostics.audio == Decision::Transcode =>
                {
                    "Plex kept the original video and converted the audio."
                }
                Decision::Transcode => {
                    "Plex is converting this stream. Open Playback info for details."
                }
                Decision::Unknown => {
                    "Plex did not report whether it copied or converted the stream."
                }
            },
            Source::Local => "Playing a file opened on this PC.",
            Source::Trailer => "Playing a trailer from Plex.",
        }
    }
}

// Describe the selected video stream, never the display mode. PQ by itself
// does not prove HDR10+, and a 10-bit pixel format does not imply HDR.
pub(super) fn video_signal(gamma: &str, matrix: &str, profile: &str) -> &'static str {
    if matrix == "dolbyvision" || profile.parse::<u8>().is_ok_and(|n| n > 0) {
        return "Dolby Vision";
    }
    match gamma {
        "pq" => "PQ HDR",
        "hlg" => "HLG HDR",
        "bt.1886" | "srgb" | "gamma1.8" | "gamma2.0" | "gamma2.2" | "gamma2.4" | "gamma2.6"
        | "gamma2.8" | "prophoto" => "SDR",
        _ => "Unknown",
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Limit {
    #[default]
    Original,
    Uhd,
    Hd,
    Hd720,
    Sd,
}
impl Limit {
    pub const ALL: [Limit; 5] = [Self::Original, Self::Uhd, Self::Hd, Self::Hd720, Self::Sd];
    pub fn label(self) -> &'static str {
        match self {
            Self::Original => "No limit",
            Self::Uhd => "4K · 40 Mbps",
            Self::Hd => "1080p · 12 Mbps",
            Self::Hd720 => "720p · 4 Mbps",
            Self::Sd => "480p · 2 Mbps",
        }
    }
    pub fn apply(self, request: &mut Playback) {
        if request.source != Source::PlexStream {
            return;
        }
        let (res, bitrate) = match self {
            Self::Original => return,
            Self::Uhd => ("3840x2160", "40000"),
            Self::Hd => ("1920x1080", "12000"),
            Self::Hd720 => ("1280x720", "4000"),
            Self::Sd => ("854x480", "2000"),
        };
        if let Ok(mut url) = Url::parse(&request.path) {
            url.query_pairs_mut()
                .append_pair("videoResolution", res)
                .append_pair("maxVideoBitrate", bitrate);
            request.path = url.into();
            request.diagnostics.limit = self;
        }
    }
}
fn numeric(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|c| c.is_ascii_digit())
}

pub(super) fn original_path(part: &str) -> plex::Result<&str> {
    // Only the part file is an original. Indexes under the same prefix can
    // reference seek thumbnails. Never forward a token from a metadata URL.
    let path = part.split(['?', '#']).next().unwrap_or_default();
    let invalid = "No playable original file on this server.";
    let tail = path.strip_prefix("/library/parts/").ok_or(invalid)?;
    let (id, rest) = tail.split_once('/').ok_or(invalid)?;
    let file = match rest.split_once('/') {
        None => rest,
        Some((timestamp, file)) if numeric(timestamp) => file,
        _ => return Err(invalid),
    };
    if !numeric(id)
        || file.is_empty()
        || file.contains(['/', '\\'])
        || file.chars().any(char::is_control)
    {
        return Err(invalid);
    }
    Ok(path)
}

fn original(server: &Server, part: &str) -> plex::Result<String> {
    let url = server.url(original_path(part)?)?;
    // URL normalization may remove encoded dot segments.
    if url.ends_with('/') {
        return Err("No playable original file on this server.");
    }
    Ok(url)
}

fn session_id() -> plex::Result<String> {
    let mut bytes = [0; 16];
    getrandom::getrandom(&mut bytes).map_err(|_| "Could not create a Plex playback session.")?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = format!("{:032x}", u128::from_be_bytes(bytes));
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    ))
}

pub(crate) fn resolve(
    server: &Server,
    t: &Title,
    prefer_direct: bool,
) -> plex::Result<(String, Source)> {
    if prefer_direct {
        return Ok((original(server, &t.part)?, Source::DirectPlay));
    }
    if !numeric(&t.key) {
        return Err("Invalid Plex title.");
    }
    let session = session_id()?;
    let (media, part) = editions::current(t)
        .map(|v| (v.media_index, v.part_index))
        .unwrap_or_default();
    let (media, part) = (media.to_string(), part.to_string());
    let path = format!("http://127.0.0.1:32400/library/metadata/{}", t.key);
    let mut url = Url::parse(&server.url("/video/:/transcode/universal/start.m3u8")?)
        .map_err(|_| "Invalid Plex stream address.")?;
    // Ask for a remux without the desktop app's fallback bitrate/resolution
    // ceiling. Plex may still convert tracks, so never claim a verified copy.
    // libmpv sends authentication headers and seeks to the resume point.
    url.query_pairs_mut().extend_pairs([
        ("path", path.as_str()),
        ("mediaIndex", media.as_str()),
        ("partIndex", part.as_str()),
        ("protocol", "hls"),
        ("offset", "0"),
        ("fastSeek", "1"),
        ("directPlay", "0"),
        ("directStream", "1"),
        ("directStreamAudio", "1"),
        ("videoQuality", "100"),
        ("skipSubtitles", "1"),
        ("location", "lan"),
        ("session", session.as_str()),
        ("X-Plex-Session-Identifier", session.as_str()),
        ("X-Plex-Client-Identifier", server.id.as_str()),
        ("X-Plex-Product", "Minova Cinema"),
        ("X-Plex-Version", env!("CARGO_PKG_VERSION")),
        ("X-Plex-Platform", "Windows"),
        ("X-Plex-Client-Profile-Name", "Generic"),
        (
            "X-Plex-Client-Profile-Extra",
            concat!(
                "add-transcode-target(type=videoProfile&context=streaming&protocol=hls&",
                "container=mpegts&videoCodec=h264,hevc&audioCodec=aac,ac3,eac3,dca,mp3&",
                "subtitleCodec=webvtt&replace=true)"
            ),
        ),
    ]);
    Ok((url.into(), Source::PlexStream))
}

/// Ask Plex to negotiate the same profile, limits and session that libmpv
/// will open. Some servers reject start.m3u8 without that decision. Keep
/// start.m3u8 usable on older servers that don't expose the decision route.
pub(super) fn negotiate(server: &Server, play: &mut Playback, limit: Limit) {
    if play.source != Source::PlexStream {
        return;
    }
    limit.apply(play);
    if let Some(path) = decision_path(&play.path) {
        let reply = server.get(&path);
        if let Ok(data) = &reply {
            let (m, p) = play
                .item
                .as_ref()
                .and_then(editions::current)
                .map(|v| (v.media_index, v.part_index))
                .unwrap_or_default();
            play.diagnostics.read_decision(data, m, p);
        }
        if cfg!(feature = "qa") {
            eprintln!("QA event: Plex decision ok={}", reply.is_ok());
        }
    }
}

fn decision_path(path: &str) -> Option<String> {
    let url = Url::parse(path).ok()?;
    if url.path() != "/video/:/transcode/universal/start.m3u8" {
        return None;
    }
    Some(format!(
        "/video/:/transcode/universal/decision?{}",
        url.query()?
    ))
}

/// Release only the HLS job allocated for this particular playback.
pub(super) fn stop_path(path: &str) -> Option<String> {
    let url = Url::parse(path).ok()?;
    if url.path() != "/video/:/transcode/universal/start.m3u8" {
        return None;
    }
    let (_, session) = url.query_pairs().find(|(k, _)| k == "session")?;
    if session.len() != 36 || !session.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-') {
        return None;
    }
    Some(format!(
        "/video/:/transcode/universal/stop?session={session}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> (Server, Title) {
        (
            Server {
                base: "https://example.org:32400".into(),
                name: "Test".into(),
                id: "client".into(),
                token: "secret-test-value".into(),
            },
            Title {
                key: "42".into(),
                part: "/library/parts/71/12345/file.mkv?X-Plex-Token=secret-test-value".into(),
                ..Default::default()
            },
        )
    }

    #[test]
    fn direct_is_only_the_original_server_part() {
        let (s, mut t) = fixture();
        let (url, source) = resolve(&s, &t, true).unwrap();
        assert_eq!(source, Source::DirectPlay);
        assert_eq!(
            url,
            "https://example.org:32400/library/parts/71/12345/file.mkv"
        );
        for invalid in [
            "",
            "//foreign",
            "/library/parts/71/%2e%2e",
            "/library/parts/71/indexes/sd/0",
            "/video/:/transcode/universal/start.m3u8",
        ] {
            t.part = invalid.into();
            assert!(resolve(&s, &t, true).is_err());
        }
    }

    #[test]
    fn signal_reflects_the_selected_video_not_a_guessed_display_mode() {
        assert_eq!(video_signal("pq", "bt.2020-ncl", "8"), "Dolby Vision");
        assert_eq!(video_signal("pq", "dolbyvision", ""), "Dolby Vision");
        assert_eq!(video_signal("pq", "", "0"), "PQ HDR");
        assert_eq!(video_signal("hlg", "", ""), "HLG HDR");
        assert_eq!(video_signal("bt.1886", "", ""), "SDR");
        assert_eq!(video_signal("srgb", "", ""), "SDR");
        for gamma in ["", "auto", "s-log2", "future-transfer"] {
            assert_eq!(video_signal(gamma, "", ""), "Unknown");
        }
    }

    fn decoded(part: Value) -> Diagnostics {
        let mut d = Diagnostics::default();
        d.read_decision(
            &json!({"MediaContainer":{"Metadata":[{"Media":[
                {"Part":[{"decision":"transcode"}]},
                {"selected":"1","Part":[{"decision":"transcode"},part]}
            ]}]}}),
            0,
            0,
        );
        d
    }

    #[test]
    fn unflagged_decision_uses_negotiated_version_not_first_original() {
        let mut d = Diagnostics::default();
        d.read_decision(
            &json!({"MediaContainer":{"Metadata":[{"Media":[
                {"Part":[{"decision":"transcode"}]},
                {"Part":[{"decision":"transcode"},{"decision":"copy","videoDecision":"copy"}]}
            ]}]}}),
            1,
            1,
        );
        assert_eq!(d.overall, Decision::Copy);
        assert_eq!(d.video_action(), Some("Copied"));
        let mut single = Diagnostics::default();
        single.read_decision(
            &json!({"MediaContainer":{"Metadata":[{"Media":[
                {"Part":[{"decision":"transcode"}]}
            ]}]}}),
            1,
            1,
        );
        assert_eq!(single.overall, Decision::Transcode);
    }

    #[test]
    fn selected_media_part_and_tracks_win_over_unused_alternates() {
        let d = decoded(json!({"selected":true,"decision":"directstream","Stream":[
            {"streamType":1,"decision":"copy"},
            {"streamType":2,"decision":"transcode","selected":false},
            {"streamType":"2","decision":"copy","selected":1},
            {"streamType":3,"decision":"transcode","selected":false}
        ]}));
        assert_eq!(d.overall, Decision::Copy);
        assert_eq!(d.audio_action(), Some("Copied"));
        assert_eq!(d.video_action(), Some("Copied"));
    }

    #[test]
    fn mixed_track_conversion_is_not_mislabeled_as_a_remux() {
        let d = decoded(json!({"selected":true,"decision":"copy","Stream":[
            {"streamType":1,"decision":"copy"},
            {"streamType":2,"decision":"transcode"}
        ]}));
        assert_eq!(d.overall, Decision::Transcode);
        assert_eq!(d.audio_action(), Some("Converted"));
        assert_eq!(d.video_action(), Some("Copied"));
    }

    #[test]
    fn partial_decisions_do_not_claim_a_full_copy() {
        let d = decoded(json!({"selected":1,"videoDecision":"copy"}));
        assert_eq!(d.overall, Decision::Unknown);
        assert_eq!(d.video_action(), Some("Copied"));
        assert_eq!(d.audio_action(), None);
        let d = decoded(json!({"selected":1,"decision":"transcode"}));
        assert_eq!(d.overall, Decision::Transcode);
        assert_eq!(d.video_action(), None);
        let d =
            decoded(json!({"selected":1,"decision":"copy","Stream":[{"decision":"transcode"}]}));
        assert_eq!(d.overall, Decision::Transcode);
        assert_eq!(d.audio_action(), None);
        let d = decoded(json!({"selected":1,"decision":"other","Stream":[]}));
        assert_eq!(d.overall, Decision::Unknown);
    }

    #[test]
    fn decision_precedes_stream_and_keeps_the_same_limited_session() {
        let (s, requests) = history::tests::mock(vec![
            r#"{"MediaContainer":{"Metadata":[{"Media":[{"Part":[{"decision":"copy"}]}]}]}}"#,
        ]);
        let (_, t) = fixture();
        let (path, source) = resolve(&s, &t, false).unwrap();
        let mut p = Playback {
            diagnostics: Default::default(),
            source,
            path,
            item: Some(t),
            offset: 255.,
            trailer: false,
            trailer_item: None,
            title: "Test".into(),
            reason: "test".into(),
        };
        negotiate(&s, &mut p, Limit::Hd720);
        assert_eq!(p.delivery_label(), "Direct Stream");
        assert_eq!(p.diagnostics.limit, Limit::Hd720);
        assert_eq!(p.reason, "test");
        p.source = Source::DirectPlay;
        assert_eq!(p.delivery_label(), "Direct Play");
        let sent = requests.join().unwrap();
        assert_eq!(
            sent,
            [format!("GET {} HTTP/1.1", decision_path(&p.path).unwrap())]
        );
        assert!(sent[0].contains("videoResolution=1280x720"));
        assert!(!sent[0].contains(&s.token));
        assert_eq!(p.offset, 255.);
    }

    #[test]
    fn stream_caps_leave_the_original_file_and_session_alone() {
        let (s, t) = fixture();
        for (limit, dimensions, rate) in [
            (Limit::Uhd, "3840x2160", "40000"),
            (Limit::Hd, "1920x1080", "12000"),
            (Limit::Hd720, "1280x720", "4000"),
            (Limit::Sd, "854x480", "2000"),
        ] {
            for direct in [true, false] {
                let (path, source) = resolve(&s, &t, direct).unwrap();
                let mut p = Playback {
                    diagnostics: Default::default(),
                    source,
                    path: path.clone(),
                    offset: 48.5,
                    item: None,
                    trailer: false,
                    trailer_item: None,
                    title: String::new(),
                    reason: "test".into(),
                };
                Limit::Original.apply(&mut p);
                assert_eq!(p.path, path);
                limit.apply(&mut p);
                assert_eq!(p.offset, 48.5);
                if direct {
                    assert!(decision_path(&p.path).is_none());
                } else {
                    let decision = decision_path(&p.path).unwrap();
                    assert!(decision.starts_with("/video/:/transcode/universal/decision?"));
                    assert_eq!(
                        decision.split_once('?').unwrap().1,
                        p.path.split_once('?').unwrap().1
                    );
                }
                if direct {
                    assert_eq!(p.path, path);
                } else {
                    assert_eq!(stop_path(&p.path), stop_path(&path));
                    let url = Url::parse(&p.path).unwrap();
                    let q = url
                        .query_pairs()
                        .collect::<std::collections::HashMap<_, _>>();
                    assert_eq!(q["maxVideoBitrate"], rate);
                    assert_eq!(q["videoResolution"], dimensions);
                }
            }
        }
    }

    #[test]
    fn opt_out_requests_an_uncapped_stream_with_a_distinct_session() {
        let (s, mut t) = fixture();
        let (url, source) = resolve(&s, &t, false).unwrap();
        assert_eq!(source, Source::PlexStream);
        assert!(!url.contains(&s.token));
        let parsed = Url::parse(&url).unwrap();
        assert_eq!(parsed.origin().ascii_serialization(), s.base);
        assert_eq!(parsed.path(), "/video/:/transcode/universal/start.m3u8");
        let query = parsed
            .query_pairs()
            .collect::<std::collections::HashMap<_, _>>();
        assert_eq!(query["path"], "http://127.0.0.1:32400/library/metadata/42");
        assert_eq!(query["directPlay"], "0");
        assert_eq!(query["directStream"], "1");
        assert_eq!(query["directStreamAudio"], "1");
        assert!(!query.contains_key("videoResolution"));
        assert!(!query.contains_key("maxVideoBitrate"));
        assert_eq!(query["session"], query["X-Plex-Session-Identifier"]);
        assert_eq!(
            stop_path(&url),
            Some(format!(
                "/video/:/transcode/universal/stop?session={}",
                query["session"]
            ))
        );
        assert!(stop_path(&resolve(&s, &t, true).unwrap().0).is_none());
        assert_ne!(url, resolve(&s, &t, false).unwrap().0);
        t.key = "1&path=bad".into();
        assert!(resolve(&s, &t, false).is_err());
    }
}
