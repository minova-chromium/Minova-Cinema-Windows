use super::*;

const DELAY: Duration = Duration::from_secs(10);

pub struct NextUp {
    server: String,
    from: String,
    lookup: Option<mpsc::Receiver<plex::Result<Option<Title>>>>,
    episode: Option<Title>,
    start: Option<Instant>,
    autoplay: bool,
}

#[derive(Default)]
pub(super) struct Preload(Option<NextUp>);

// Respect the server's episode order, including crossing season boundaries.
// A missing current episode must not restart the show from the beginning.
fn following(items: &[Title], current: &Title) -> Option<Title> {
    let same_show = |t: &Title| {
        t.kind == "episode"
            && (current.show_key.is_empty()
                || t.show_key.is_empty()
                || t.show_key == current.show_key)
    };
    let i = items
        .iter()
        .position(|t| t.key == current.key && same_show(t))?;
    items[i + 1..]
        .iter()
        .find(|t| {
            same_show(t)
                && !t.key.is_empty()
                && t.key != current.key
                && (current.season == 0 || t.season != 0)
        })
        .cloned()
}

impl Preload {
    // Queue at most one still while the player is starting. Never open a
    // second media session or cache a stale resume position.
    pub(super) fn prime_art(&self, art: Option<&mut art::Art>, spoilers: bool) {
        if let (Some(next), Some(art)) = (self.0.as_ref().and_then(|n| n.episode.as_ref()), art) {
            if editions::protected(next, spoilers) || next.wide.is_empty() {
                art.get(&next.poster, 360);
            } else {
                art.get(&next.wide, 1920);
            }
        }
    }

    // Resolve only the episode metadata during playback. Do not start a
    // stream, advance Plex progress or open another player until requested.
    pub(super) fn begin(
        &mut self,
        item: Option<&Title>,
        server: Option<&Server>,
        episodes: &[Title],
    ) {
        self.0 = None;
        let (Some(episode), Some(server)) = (item, server) else {
            return;
        };
        if episode.kind != "episode" || episode.key.is_empty() {
            return;
        }
        let mut next = NextUp {
            server: server.base.clone(),
            from: episode.key.clone(),
            lookup: None,
            episode: None,
            start: None,
            autoplay: false,
        };
        if episodes.iter().any(|t| t.key == episode.key) {
            next.episode = following(episodes, episode);
            if next.episode.is_none() {
                return;
            }
        } else {
            if episode.show_key.is_empty() || !episode.show_key.bytes().all(|b| b.is_ascii_digit())
            {
                return;
            }
            let server = server.clone();
            let current = episode.clone();
            let (tx, rx) = mpsc::channel();
            next.lookup = Some(rx);
            std::thread::spawn(move || {
                let path = format!("/library/metadata/{}/allLeaves", current.show_key);
                let result = server.list(&path).map(|items| following(&items, &current));
                let _ = tx.send(result);
            });
        }
        self.0 = Some(next);
    }
    fn finish(&mut self, episode: &Title, server: Option<&Server>) -> Option<NextUp> {
        self.0.take().filter(|n| {
            episode.kind == "episode"
                && n.from == episode.key
                && server.is_some_and(|s| s.base == n.server)
        })
    }
}

impl NextUp {
    // Both the end screen toggle and the main Settings switch must start a new
    // timer. In particular switching off at the last frame cancels autoplay.
    fn remaining(&mut self, now: Instant, autoplay: bool) -> Option<Duration> {
        if self.autoplay != autoplay {
            self.start = None;
            self.autoplay = autoplay;
        }
        // Track the initial draw in both modes. Manual offers have no deadline.
        let elapsed = now.saturating_duration_since(*self.start.get_or_insert(now));
        autoplay.then(|| DELAY.saturating_sub(elapsed))
    }
}

fn background(ui: &Ui, r: Rect, art: Option<&mut art::Art>, episode: Option<&Title>) {
    let (w, h) = (r.width(), r.height());
    fade(ui, r, INK, Color32::from_rgb(12, 39, 57), true);
    if let (Some(art), Some(t)) = (art, episode) {
        // Plex supplies the episode still in wide, falling back to series art.
        // Shift its centre to the right of the copy, keeping faces in view.
        if let Some(image) = art.get(&t.wide, 1920) {
            let frame = boxat(r.left() + w * 0.24, r.top(), w * 0.76, h);
            picture(ui, frame, &image, 0);
            fade(ui, frame, INK, CLEAR, true);
            fade(
                ui,
                boxat(frame.left(), r.top(), w * 0.43, h),
                INK,
                CLEAR,
                true,
            );
        } else if let Some(image) = art.get(&t.poster, 360) {
            let width = (w * 0.24).min(h * 0.46);
            let poster =
                Rect::from_center_size(r.center() + vec2(w * 0.257, 0.), vec2(width, width * 1.5));
            picture(ui, poster, &image, 12);
            border(ui, poster, 12, Color32::from_white_alpha(34));
        }
    }
    fade(ui, boxat(r.left(), r.top(), w, h * 0.23), INK, CLEAR, false);
    fade(
        ui,
        boxat(r.left(), r.top() + h * 0.6, w, h * 0.4),
        CLEAR,
        INK,
        false,
    );
}

fn autoplay_switch(ui: &Ui, r: Rect, enabled: bool) -> bool {
    let a = hit(ui, r, "autoplay-next").on_hover_text("Change autoplay for future episodes");
    a.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, enabled, "Autoplay"));
    if a.hovered() || a.has_focus() {
        fill(ui, r, 9, RAISED);
    }
    if a.has_focus() {
        border(ui, r, 9, CYAN);
    }
    let switch = r.left_center() + vec2(30., 0.);
    fill(
        ui,
        Rect::from_center_size(switch, vec2(40., 22.)),
        11,
        if enabled { CYAN } else { DIM },
    );
    ui.painter()
        .circle_filled(switch + vec2(if enabled { 9. } else { -9. }, 0.), 8., INK);
    text(
        ui,
        switch + vec2(31., 0.),
        if enabled {
            "Autoplay on"
        } else {
            "Autoplay off"
        },
        15.,
        WHITE,
        "semibold",
    );
    a.clicked()
}

impl Preview {
    fn cancel_autoplay(&mut self, ctx: &Context) {
        self.host_session.continue_fullscreen = None;
        self.cinema.sleep = Default::default();
        self.lists.stop();
        ctx.request_repaint();
    }

    pub fn schedule_next(&mut self, episode: &Title) {
        self.next = self.preload_next.finish(episode, self.server.as_ref());
    }

    pub fn up_next(&mut self, ui: &mut Ui, r: Rect) {
        let Some(mut next) = self.next.take() else {
            return;
        };
        if self.cinema.sleep.tick(ui.ctx()) {
            self.cancel_autoplay(ui.ctx());
            return;
        }
        if self.current.is_some()
            || self.busy
            || self.load.is_some()
            || self.after_stop.is_some()
            || self.server.as_ref().is_none_or(|s| s.base != next.server)
            || ui.input(|i| i.key_pressed(Key::Escape))
        {
            ui.ctx().request_repaint();
            return;
        }
        let x = r.left() + (r.width() * 0.07).clamp(48., 180.);
        if let Some(rx) = &next.lookup {
            match rx.try_recv() {
                Ok(Ok(Some(t))) => {
                    next.episode = Some(t);
                    next.lookup = None;
                }
                Ok(Ok(None)) => {
                    self.cancel_autoplay(ui.ctx());
                    return;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    background(ui, r, None, None);
                    let y = r.center().y;
                    text(
                        ui,
                        pos2(x, y - 32.),
                        "Finding the next episode…",
                        24.,
                        WHITE,
                        "bold",
                    );
                    playback::navigate(ui, &[ui.id().with(("details", "Cancel this time"))], true);
                    if details::pill(
                        ui,
                        boxat(x, y + 12., 184., 48.),
                        "Cancel this time",
                        CLOSE,
                        false,
                    ) {
                        self.cancel_autoplay(ui.ctx());
                    } else {
                        ui.ctx().request_repaint_after(Duration::from_millis(100));
                        self.next = Some(next);
                    }
                    return;
                }
                Ok(Err(_)) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.notice = "Could not load the next episode from Plex.".into();
                    self.cancel_autoplay(ui.ctx());
                    return;
                }
            }
        }
        let initial = next.start.is_none();
        let autoplay = self.prefs.autoplay;
        let remaining = next.remaining(Instant::now(), autoplay);
        let Some(t) = next.episode.as_ref() else {
            self.cancel_autoplay(ui.ctx());
            return;
        };

        let hidden = editions::protected(t, self.prefs.spoilers).then(|| editions::masked(t));
        let t = hidden.as_ref().unwrap_or(t);
        background(ui, r, self.art.as_mut(), Some(t));
        let compact = r.height() < 710. || r.width() < 1100.;
        let logo = if compact { 119. } else { 145. };
        let logo_y = r.top() + (r.height() * 0.086).clamp(55., 93.);
        picture(
            ui,
            boxat(x - logo * 0.056, logo_y - logo * 0.19, logo, logo * 0.38),
            &self.logo,
            0,
        );

        // Measure the actual copy so the buttons stay together for short
        // titles, multi-line names and episodes with no synopsis.
        let width = (r.width() * 0.48).min(740.);
        let title_size = (r.width() * 0.046).clamp(38., 74.).min(r.height() * 0.079);
        let mut title =
            text::LayoutJob::simple(t.name.clone(), font(title_size, "display"), WHITE, width);
        title.wrap.max_rows = 2;
        let title = ui.painter().layout_job(title);
        let mut summary = text::LayoutJob::simple(
            t.summary.trim().to_owned(),
            font(if compact { 16. } else { 18. }, "body"),
            Color32::from_rgb(213, 223, 233),
            width.min(596.),
        );
        summary.wrap.max_rows = 3;
        let summary = (!summary.text.is_empty()).then(|| ui.painter().layout_job(summary));
        let summary_h = summary.as_ref().map_or(0., |s| s.size().y + 13.);
        let content_h = 34. + title.size().y + summary_h + 30. + 50. + 14. + 40.;
        let top = (r.center().y + r.height() * 0.036 - content_h * 0.5).max(logo_y + 46.);
        let label = text(ui, pos2(x, top + 10.), "UP NEXT", 14., CYAN, "bold");
        let mx = label.right() + 16.;
        fill(
            ui,
            boxat(mx, top + 3., 1., 16.),
            0,
            Color32::from_white_alpha(84),
        );
        let caption = t.caption();
        let caption = caption.trim_start_matches([' ', '·']);
        let subtitle = if t.duration > 0. && !t.extra.is_empty() {
            format!("{caption}   ·   {:.0} min", (t.duration / 60.).max(1.))
        } else {
            caption.to_owned()
        };
        lines(
            ui,
            pos2(mx + 16., top),
            &subtitle,
            width - (mx - x) - 16.,
            1,
            16.,
            WHITE,
            "semibold",
        );
        let mut y = top + 34.;
        let title_h = title.size().y;
        ui.painter().galley(pos2(x - 2., y), title, WHITE);
        y += title_h;
        if let Some(galley) = summary {
            ui.painter().galley(pos2(x, y + 13.), galley, WHITE);
            y += summary_h;
        }
        y += 30.;

        // Keep keyboard navigation inside this offer while it is visible.
        let play_label = "Play now";
        let buttons = [
            ui.id().with(("details", play_label)),
            ui.id().with(("details", "Cancel this time")),
            ui.id().with("autoplay-next"),
        ];
        if initial {
            ui.memory_mut(|m| m.request_focus(buttons[0]));
        }
        playback::navigate(ui, &buttons, true);
        let play = details::pill(ui, boxat(x, y, 162., 50.), play_label, PLAY, true);
        let dismiss = details::pill(
            ui,
            boxat(x + 175., y, 184., 50.),
            "Cancel this time",
            CLOSE,
            false,
        );
        let switch = boxat(x - 10., y + 64., 164., 40.);
        let toggle = autoplay_switch(ui, switch, autoplay);
        if let Some(remaining) = remaining {
            let center_y = switch.center().y;
            let track = boxat(x + 169., center_y - 2., 65., 4.);
            fill(ui, track, 2, LINE);
            let fraction = remaining.as_secs_f32() / DELAY.as_secs_f32();
            fill(
                ui,
                Rect::from_min_size(track.min, vec2(track.width() * fraction, 4.)),
                2,
                CYAN,
            );
            let seconds = remaining.as_secs_f32().ceil() as u32;
            text(
                ui,
                pos2(track.right() + 14., center_y),
                &format!("Plays in {seconds}s"),
                15.,
                CYAN,
                "semibold",
            );
        }

        if dismiss {
            self.cancel_autoplay(ui.ctx());
            return;
        }
        if toggle {
            self.prefs.autoplay = !autoplay;
            if self.qa.is_none() {
                self.prefs.write();
            }
            let _ = next.remaining(Instant::now(), self.prefs.autoplay);
            ui.ctx().request_repaint();
        } else if play || remaining.is_some_and(|time| time.is_zero()) {
            // Only the display copy has spoilers masked.
            if let Some(item) = next.episode.take() {
                self.play(item);
            }
            ui.ctx().request_repaint();
            return;
        } else if let Some(remaining) = remaining {
            ui.ctx()
                .request_repaint_after(Duration::from_millis(80).min(remaining));
        }
        self.next = Some(next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn episode(key: &str, season: u64) -> Title {
        Title {
            key: key.into(),
            kind: "episode".into(),
            show_key: "45".into(),
            season,
            ..Title::default()
        }
    }

    #[test]
    fn continues_across_seasons_without_specials_or_duplicates() {
        let current = episode("9", 1);
        let items = [
            current.clone(),
            current.clone(),
            episode("10", 0),
            episode("11", 2),
        ];
        assert_eq!(following(&items, &current).unwrap().key, "11");
    }

    #[test]
    fn respects_specials_when_already_watching_them() {
        let items = [episode("17", 0), episode("18", 0)];
        assert_eq!(following(&items, &items[0]).unwrap().key, "18");
    }

    #[test]
    fn no_wrap_or_cross_series_playback() {
        let mut other = episode("12", 1);
        other.show_key = "46".into();
        let items = [episode("11", 2), other];
        assert!(following(&items, &items[0]).is_none());
        assert!(following(&items, &items[1]).is_none());
        assert!(following(&items, &episode("99", 2)).is_none());
    }
    fn test_server() -> Server {
        Server {
            base: "http://localhost:32400".into(),
            token: String::new(),
            id: String::new(),
            name: String::new(),
        }
    }
    #[test]
    fn prefetch_rejects_stale_results_or_unrelated_playback() {
        let mut preload = Preload::default();
        let s = test_server();
        let list = [episode("21", 1), episode("22", 2)];
        preload.begin(Some(&list[0]), Some(&s), &list);
        assert!(preload.finish(&list[1], Some(&s)).is_none());
        preload.begin(Some(&list[0]), Some(&s), &list);
        preload.begin(None, None, &[]);
        assert!(preload.finish(&list[0], Some(&s)).is_none());
        preload.begin(Some(&list[0]), Some(&s), &list);
        let other = Server {
            base: "http://another.example".into(),
            ..s.clone()
        };
        assert!(preload.finish(&list[0], Some(&other)).is_none());
        preload.begin(Some(&list[1]), Some(&s), &list);
        assert!(preload.finish(&list[1], Some(&s)).is_none());
    }
    #[test]
    fn manual_offer_never_expires_and_switching_restarts_clock() {
        let mut preload = Preload::default();
        let s = test_server();
        let list = [episode("21", 1), episode("22", 2)];
        preload.begin(Some(&list[0]), Some(&s), &list);
        let mut offer = preload.finish(&list[0], Some(&s)).unwrap();
        assert_eq!(offer.episode.as_ref().unwrap().key, "22");
        assert!(offer.start.is_none());
        let start = Instant::now();
        assert_eq!(offer.remaining(start, false), None);
        let change = start + Duration::from_secs(60 * 60);
        assert_eq!(offer.remaining(change, false), None);
        assert_eq!(offer.remaining(change, true), Some(DELAY));
        assert_eq!(offer.remaining(change + DELAY, true), Some(Duration::ZERO));
        assert_eq!(offer.remaining(change + DELAY, false), None);
        assert_eq!(offer.remaining(change + DELAY * 2, false), None);
        assert_eq!(offer.remaining(change + DELAY * 2, true), Some(DELAY));
    }
}
