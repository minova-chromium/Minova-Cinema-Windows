//! Player and library operations that must survive a change of page.
use super::*;
use std::sync::mpsc::{Receiver, TryRecvError};

type Retry = plex::Result<(Playback, Option<Server>)>;
#[derive(Default)]
pub(super) struct Actions {
    watched: Option<Receiver<plex::Result<Title>>>,
    handoff: Option<(f64, Receiver<plex::Result<()>>)>,
    retry: Option<Receiver<Retry>>,
    recovery: Recovery,
}
#[derive(Default)]
struct Recovery {
    tried_lan: bool,
    failed_direct: bool,
    stream_retried: bool,
    trailer_retried: bool,
    manual: bool,
    exhausted: bool,
}
impl Recovery {
    fn attempt(&mut self, source: Source, trailer: bool) -> bool {
        if self.exhausted {
            return false;
        }
        if self.manual {
            return true;
        }
        if trailer {
            return !std::mem::replace(&mut self.trailer_retried, true);
        }
        match source {
            Source::DirectPlay => {
                self.failed_direct = true;
                true
            }
            Source::PlexStream => !std::mem::replace(&mut self.stream_retried, true),
            _ => false,
        }
    }
    fn message(&self, source: Source, trailer: bool) -> &'static str {
        if !self.exhausted {
            return if trailer {
                "Trying the trailer again…"
            } else {
                "Reconnecting to Plex…"
            };
        }
        if trailer {
            return "Plex couldn’t open this trailer.";
        }
        match source {
            Source::PlexStream if self.failed_direct => {
                "Direct Play and Plex streaming both failed."
            }
            Source::PlexStream => "Plex couldn’t play this stream.",
            Source::DirectPlay => "Direct Play failed and Plex couldn’t prepare a stream.",
            Source::Local => "This file couldn’t play. Check that it’s still available.",
            Source::Trailer => "Plex couldn’t open this trailer.",
        }
    }
}
impl Actions {
    pub(super) fn reset_player(&mut self) {
        self.handoff = None;
        self.retry = None;
        self.recovery = Recovery::default();
    }
    pub(super) fn exhausted(&self) -> bool {
        self.recovery.exhausted
    }
    pub(super) fn stream_retried(&self) -> bool {
        self.recovery.stream_retried
    }
    pub(super) fn failure_text(&self, p: &Playback) -> &'static str {
        self.recovery.message(p.source, p.trailer)
    }
    pub(super) fn request_retry(&mut self) {
        self.recovery = Recovery {
            manual: true,
            failed_direct: self.recovery.failed_direct,
            ..Default::default()
        };
    }
}

fn playable(server: &Server, mut t: Title, direct: bool, trailer: bool) -> plex::Result<Playback> {
    let (path, source) = if trailer && t.part.starts_with("/services/iva/assets/") {
        (server.trailer(&t.part)?, Source::Trailer)
    } else {
        stream::resolve(server, &t, direct).or_else(|e| {
            if !trailer && direct && t.part.is_empty() {
                stream::resolve(server, &t, false)
            } else {
                Err(e)
            }
        })?
    };
    let reason = match source {
        Source::Trailer => "Plex trailer",
        Source::DirectPlay => "Original file",
        Source::PlexStream if direct => "Plex did not provide an original file",
        _ => "Prefer Direct Play is off",
    };
    let title = if t.extra.is_empty() {
        t.name.clone()
    } else {
        format!("{}   ·   {}", t.name, t.extra)
    };
    if trailer {
        t.offset = 0.;
    }
    Ok(Playback {
        diagnostics: Default::default(),
        title,
        path,
        source,
        reason: reason.into(),
        trailer,
        offset: t.offset,
        trailer_item: trailer.then(|| Box::new(t.clone())),
        item: (!trailer).then_some(t),
    })
}

pub(super) fn prepare(
    s: Server,
    t: Title,
    direct: bool,
    trailer: bool,
    live: bool,
    limit: stream::Limit,
) -> plex::Result<Message> {
    // The isolated player may have exited unexpectedly. Reuse the same
    // original when the library restarts it, even if Plex reordered Media.
    let mut options = editions::Options::default();
    if !trailer && let Some(previous) = editions::current(&t) {
        options.remember(&s, &t.key, previous);
    }
    prepare_with(s, t, direct, trailer, live, limit, &options)
}

pub(super) fn prepare_with(
    s: Server,
    t: Title,
    direct: bool,
    trailer: bool,
    live: bool,
    limit: stream::Limit,
    options: &editions::Options,
) -> plex::Result<Message> {
    let (mut item, alternate) = if trailer && !t.part.is_empty() {
        (t, None)
    } else {
        offline::read_with_lan(&s, live, |endpoint| endpoint.details(&t.key))?
    };
    let mut play = if trailer {
        // A failed redirect should offer the same retry UI as a decoder error.
        playable(alternate.as_ref().unwrap_or(&s), item.clone(), direct, true).unwrap_or_else(
            |_| Playback {
                diagnostics: Default::default(),
                title: item.name.clone(),
                item: None,
                trailer: true,
                trailer_item: Some(Box::new(item)),
                source: Source::Trailer,
                reason: "Plex trailer".into(),
                path: String::new(),
                offset: 0.,
            },
        )
    } else {
        options.select(&s, &mut item);
        playable(alternate.as_ref().unwrap_or(&s), item, direct, false)?
    };
    stream::negotiate(alternate.as_ref().unwrap_or(&s), &mut play, limit);
    Ok(Message::Start(Box::new(play), alternate))
}

fn mark(s: &Server, mut t: Title) -> plex::Result<Title> {
    let key = t
        .key
        .parse::<u64>()
        .map_err(|_| "This item has no Plex ID.")?;
    let action = if t.watched { "unscrobble" } else { "scrobble" };
    s.notify(&format!(
        "/:/{action}?key={key}&identifier=com.plexapp.plugins.library"
    ))?;
    t.watched = !t.watched;
    t.offset = 0.;
    Ok(t)
}

fn affected(dst: &Title, t: &Title) -> bool {
    if t.key.is_empty() {
        return false;
    }
    dst.key == t.key
        || (t.kind == "show" && dst.show_key == t.key)
        || (t.kind == "season"
            && dst.kind == "episode"
            && if dst.season_key.is_empty() {
                !t.show_key.is_empty() && dst.show_key == t.show_key && dst.season == t.season
            } else {
                dst.season_key == t.key
            })
}

fn apply_watch(dst: &mut Title, t: &Title) {
    if affected(dst, t) {
        dst.watched = t.watched;
        if matches!(dst.kind.as_str(), "show" | "season") {
            dst.remaining = t.watched.then_some(0);
        }
        dst.offset = 0.;
    } else if dst.key == t.show_key && !t.watched {
        dst.watched = false;
        dst.remaining = None;
    }
}

fn recover(server: &Server, item: Title, source: Source, lan: bool) -> Retry {
    if lan
        && server.get("/identity").is_err()
        && let Some(local) = offline::fallback(server)
    {
        let play = playable(&local, item, source == Source::DirectPlay, false)?;
        return Ok((play, Some(local)));
    }
    if source == Source::PlexStream {
        std::thread::sleep(Duration::from_millis(650));
    }
    Ok((playable(server, item, false, false)?, None))
}

impl Preview {
    pub(super) fn reset_discovery(&mut self) {
        self.disco = Default::default();
        self.movies_cache = Default::default();
        self.series_cache = Default::default();
    }
    pub(super) fn use_local(&mut self, s: Server, ctx: &Context) {
        self.art = Some(art::Art::new(s.clone(), ctx.clone(), self.prefs.cache_art));
        if self.qa.is_none() {
            self.history = Some(history::History::new(s.clone(), ctx));
        }
        self.lan = offline::is_lan(&s);
        self.server = Some(s);
    }
    pub(super) fn play_trailer(&mut self, t: Title) {
        let Some(server) = self.server.clone() else {
            return;
        };
        let live = self.qa.is_none();
        self.send_job(move |_, _| prepare(server, t, true, true, live, stream::Limit::Original));
    }
    pub(super) fn toggle_watched(&mut self, t: Title) {
        if self.qa.is_some() || self.actions.watched.is_some() {
            return;
        }
        if self
            .history
            .as_ref()
            .is_some_and(history::History::stopping)
        {
            self.notice = "Plex is still saving your last playback. Try again in a moment.".into();
            return;
        }
        let Some(s) = self.server.clone() else { return };
        let (tx, rx) = mpsc::channel();
        self.actions.watched = Some(rx);
        self.notice = "Updating watch history…".into();
        std::thread::spawn(move || {
            let _ = tx.send(mark(&s, t));
        });
    }
    pub(super) fn action_results(&mut self, ctx: &Context) {
        if self.server.is_none() {
            self.actions.watched = None;
            return;
        }
        let Some(rx) = &self.actions.watched else {
            return;
        };
        let result = match rx.try_recv() {
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(80));
                return;
            }
            Err(_) => Err("Could not update Plex."),
            Ok(result) => result,
        };
        self.actions.watched = None;
        match result {
            Err(e) => self.notice = e.into(),
            Ok(t) => {
                self.notice = if t.watched {
                    "Marked as watched."
                } else {
                    "Marked as unwatched."
                }
                .into();
                for dst in self
                    .lib
                    .movies
                    .iter_mut()
                    .chain(&mut self.lib.shows)
                    .chain(&mut self.episodes)
                    .chain(&mut self.detail)
                {
                    apply_watch(dst, &t);
                }
                for page in &mut self.trail {
                    for child in &mut page.episodes {
                        apply_watch(child, &t);
                    }
                    apply_watch(&mut page.item, &t);
                    if page.item.kind == "show"
                        && page.item.key == t.show_key
                        && !page.episodes.is_empty()
                    {
                        let left = page.episodes.iter().filter(|e| !e.watched).count() as u64;
                        page.item.remaining = Some(left);
                        page.item.watched = left == 0;
                    }
                }
                self.lib.ongoing.retain(|d| !affected(d, &t));
                self.reset_discovery();
                if let Some(h) = &mut self.history {
                    if !t.show_key.is_empty() {
                        h.changed(t.show_key)
                    }
                    h.changed(t.key);
                }
            }
        }
    }
    pub(super) fn handoff(&mut self) {
        if self.actions.handoff.is_some() {
            return;
        }
        let (Some(h), Some(p)) = (&mut self.history, &mut self.player) else {
            return;
        };
        if !p.ready || p.error || p.frames == 0 || p.duration <= 0. || p.finished {
            return;
        }
        if !p.paused {
            p.toggle()
        }
        if p.paused
            && let Some(rx) = h.handoff(p.position, p.duration)
        {
            self.actions.handoff = Some((p.position, rx));
            self.controls.notify("Saving your position to Plex…");
        }
    }
    pub(super) fn player_actions(&mut self, ui: &Ui) {
        let (Some(current), Some(p)) = (&self.current, &self.player) else {
            self.actions.reset_player();
            return;
        };
        if let Some((pos, rx)) = &self.actions.handoff {
            if !p.paused || (p.position - *pos).abs() > 1. || p.error {
                self.actions.handoff = None;
            } else {
                match rx.try_recv() {
                    Ok(Ok(())) => {
                        self.actions.handoff = None;
                        if let Some(h) = &mut self.history
                            && let Some(session) = h.session.take()
                        {
                            h.changed(session.item.key);
                        }
                        self.host_session.handoff = true;
                        self.leave_player(ui);
                        self.notice =
                            "Position saved. Open Continue Watching on your other device.".into();
                        return;
                    }
                    Err(TryRecvError::Empty) => {
                        ui.ctx().request_repaint_after(Duration::from_millis(50))
                    }
                    _ => {
                        self.actions.handoff = None;
                        self.controls
                            .notify("Plex couldn’t save your position. Try again.");
                    }
                }
            }
        }
        if !p.error || self.actions.exhausted() {
            return;
        }
        if self.actions.retry.is_none() {
            let state = &mut self.actions.recovery;
            let source = current.source;
            if !state.attempt(source, current.trailer) {
                state.exhausted = true;
                ui.ctx().request_repaint();
                return;
            }
            let manual = std::mem::take(&mut state.manual);
            let position = if p.position.is_finite() && p.position > 0. {
                p.position
            } else {
                current.offset
            };
            if source == Source::Local {
                let mut local = current.clone();
                local.offset = position;
                self.load = Some(local);
                ui.ctx().request_repaint();
                return;
            }
            let (Some(mut item), Some(s)) = (
                current
                    .item
                    .as_ref()
                    .or(current.trailer_item.as_deref())
                    .cloned(),
                self.server.clone(),
            ) else {
                state.exhausted = true;
                return;
            };
            let allow_lan = self.qa.is_none() && !state.tried_lan;
            state.tried_lan = !manual;
            let trailer = current.trailer;
            let direct = state.failed_direct && self.prefs.prefer_direct;
            item.offset = position;
            let (tx, rx) = mpsc::channel();
            self.actions.retry = Some(rx);
            let limit = self.prefs.stream_limit;
            std::thread::spawn(move || {
                let mut result = if trailer || manual {
                    if !manual {
                        std::thread::sleep(Duration::from_millis(500));
                    }
                    playable(&s, item, trailer || direct, trailer).map(|mut play| {
                        play.offset = position;
                        (play, None)
                    })
                } else {
                    recover(&s, item, source, allow_lan)
                };
                if let Ok((play, alt)) = &mut result {
                    stream::negotiate(alt.as_ref().unwrap_or(&s), play, limit);
                }
                let _ = tx.send(result);
            });
        }
        match self.actions.retry.as_ref().unwrap().try_recv() {
            Err(TryRecvError::Empty) => {
                ui.ctx().request_repaint_after(Duration::from_millis(50));
                return;
            }
            Ok(Ok((mut play, alternate))) => {
                if play.source == Source::PlexStream {
                    // A second HLS attempt must retain the reason for leaving the
                    // original file, independently from the current stream cap.
                    play.reason = match current.source {
                        Source::DirectPlay => {
                            p.failure_reason.unwrap_or("Direct Play unavailable").into()
                        }
                        Source::PlexStream => current.reason.clone(),
                        _ => play.reason,
                    };
                }
                self.end_stream(false);
                if let Some(local) = alternate {
                    self.use_local(local, ui.ctx());
                    if let Some(h) = &mut self.history
                        && let Some(t) = &play.item
                    {
                        h.start(t.clone());
                    }
                }
                self.load = Some(play);
                self.menu.clear();
            }
            _ => self.actions.recovery.exhausted = true,
        }
        self.actions.retry = None;
        ui.ctx().request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn server() -> Server {
        Server {
            name: "test".into(),
            base: "http://localhost:32400".into(),
            id: "test".into(),
            token: String::new(),
        }
    }
    #[test]
    fn fallback_preserves_offset_and_cannot_repeat() {
        let t = Title {
            key: "41".into(),
            offset: 215.5,
            ..Default::default()
        };
        let (p, local) = recover(&server(), t.clone(), Source::DirectPlay, false).unwrap();
        assert_eq!(p.source, Source::PlexStream);
        assert!(local.is_none() && !p.path.contains("videoResolution"));
        assert_eq!(p.offset, 215.5);
        let mut recovery = Recovery::default();
        assert!(recovery.attempt(Source::DirectPlay, false));
        assert!(recovery.attempt(Source::PlexStream, false));
        assert!(!recovery.attempt(Source::PlexStream, false));
        recovery.exhausted = true;
        assert!(
            recovery
                .message(Source::PlexStream, false)
                .starts_with("Direct Play and Plex")
        );
        let mut actions = Actions {
            recovery,
            ..Default::default()
        };
        actions.request_retry();
        assert!(actions.recovery.attempt(Source::PlexStream, false));
        assert!(!actions.exhausted());
    }
    #[test]
    fn original_version_survives_fallback_and_a_player_process_restart() {
        let response = r#"{"MediaContainer":{"Metadata":[{"type":"movie","ratingKey":"71","viewOffset":24000,
            "Media":[
                {"width":1920,"height":1080,"Part":[{"key":"/library/parts/80/123/file.mp4"}]},
                {"width":3840,"height":1608,"Part":[{},{"key":"/library/parts/85/456/file.mkv"}]}
            ]
        }]}}"#;
        let (s, http) = history::tests::mock(vec![response, response, response]);
        let launch = |options: &editions::Options| {
            let t = Title {
                key: "71".into(),
                ..Default::default()
            };
            let Message::Start(play, _) =
                prepare_with(s.clone(), t, true, false, false, stream::Limit::Hd, options).unwrap()
            else {
                panic!()
            };
            *play
        };
        let mut options = editions::Options::default();
        let best = launch(&options);
        assert_eq!(best.source, Source::DirectPlay);
        assert!(best.path.ends_with("/library/parts/85/456/file.mkv"));
        let item = best.item.unwrap();
        options.remember(&s, &item.key, &item.versions[0]);
        let (fallback, _) = recover(&s, item, Source::DirectPlay, false).unwrap();
        assert!(fallback.path.contains("mediaIndex=1&partIndex=1"));
        assert_eq!(fallback.offset, 24.);
        let manual = launch(&options);
        assert!(manual.path.ends_with("/library/parts/80/123/file.mp4"));
        let Message::Start(retry, _) = prepare(
            s,
            manual.item.unwrap(),
            true,
            false,
            false,
            stream::Limit::Original,
        )
        .unwrap() else {
            panic!()
        };
        assert_eq!(retry.path, manual.path);
        assert_eq!(http.join().unwrap().len(), 3);
    }

    #[test]
    fn trailers_have_no_history_or_resume() {
        let t = Title {
            part: "/library/parts/23/file.mp4".into(),
            key: "23".into(),
            offset: 5.,
            ..Default::default()
        };
        let p = playable(&server(), t, true, true).unwrap();
        assert!(p.item.is_none() && p.trailer && p.offset == 0.);
        let mut recovery = Recovery::default();
        assert!(recovery.attempt(p.source, true));
        assert!(!recovery.attempt(p.source, true));
        assert!(!recovery.failed_direct);
        assert!(p.trailer_item.is_some());
    }
    #[test]
    fn watched_and_unwatched_use_opposite_plex_actions() {
        let (s, requests) = history::tests::mock(vec!["", ""]);
        let t = Title {
            key: "42".into(),
            offset: 75.,
            ..Default::default()
        };
        let watched = mark(&s, t).unwrap();
        assert!(watched.watched);
        assert_eq!(watched.offset, 0.);
        assert!(!mark(&s, watched).unwrap().watched);
        let lines = requests.join().unwrap();
        assert!(
            lines[0].starts_with("GET /:/scrobble?key=42&identifier=com.plexapp.plugins.library ")
        );
        assert!(
            lines[1]
                .starts_with("GET /:/unscrobble?key=42&identifier=com.plexapp.plugins.library ")
        );
    }
    #[test]
    fn season_action_respects_server_ids_and_falls_back_to_series_and_index() {
        let season = Title {
            key: "9".into(),
            kind: "season".into(),
            show_key: "1".into(),
            season: 2,
            watched: true,
            ..Default::default()
        };
        for (key, show, index, matches) in [
            ("9", "1", 2, true),
            ("10", "1", 2, false),
            ("", "1", 2, true),
            ("", "1", 1, false),
            ("", "5", 2, false),
        ] {
            let mut ep = Title {
                key: "28".into(),
                kind: "episode".into(),
                season_key: key.into(),
                show_key: show.into(),
                season: index,
                offset: 28.,
                ..Default::default()
            };
            apply_watch(&mut ep, &season);
            assert_eq!(ep.watched, matches);
            assert_eq!(ep.offset, if matches { 0. } else { 28. });
        }
    }
    #[test]
    fn mark_show_affects_only_matching_episodes() {
        let show = Title {
            kind: "show".into(),
            key: "28".into(),
            watched: true,
            ..Default::default()
        };
        let mut ep = Title {
            key: "29".into(),
            offset: 23.,
            show_key: "28".into(),
            ..Default::default()
        };
        let mut other = Title {
            key: "30".into(),
            show_key: "27".into(),
            ..Default::default()
        };
        apply_watch(&mut ep, &show);
        apply_watch(&mut other, &show);
        assert!(ep.watched && !other.watched);
        assert_eq!(ep.offset, 0.);
        assert!(
            mark(
                &server(),
                Title {
                    key: "2&key=3".into(),
                    ..show
                }
            )
            .is_err()
        );
    }
}
