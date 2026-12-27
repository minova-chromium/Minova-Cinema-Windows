//! Session-scoped features of the native player. All stills come from the
//! active Plex server and only visible rows request thumbnails.
use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Default, Serialize, Deserialize, Clone, Copy)]
#[serde(default)]
pub(super) struct Options {
    pub intro: bool,
    pub credits: bool,
}

impl Preview {
    pub(super) fn cinema_options(&mut self, ui: &mut Ui) {
        let w = ui.available_width();
        let (r, _) = ui.allocate_exact_size(vec2(w, 222.), Sense::hover());
        settings::heading(ui, r.min + vec2(0., 20.), "Automatic skipping");
        let mut changed = settings::switch(
            ui,
            boxat(r.left(), r.top() + 40., w, 90.),
            NEXT,
            "Skip intros",
            "Jump past opening titles when Plex supplies an intro marker.",
            &mut self.prefs.cinema.intro,
        );
        changed |= settings::switch(
            ui,
            boxat(r.left(), r.top() + 130., w, 90.),
            "\u{e8fd}",
            "Skip credits",
            "Skip marked credits only. Scenes between credit sections still play.",
            &mut self.prefs.cinema.credits,
        );
        if changed && self.qa.is_none() {
            self.prefs.write();
        }
    }
}

// Epoch seconds cross process boundaries. Never persist a timer to preferences.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub(super) enum Sleep {
    #[default]
    Off,
    End,
    Until(u64),
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Sleep {
    fn expired(&mut self, at: u64) -> bool {
        if matches!(*self, Self::Until(deadline) if at >= deadline) {
            *self = Self::Off;
            return true;
        }
        false
    }
    pub(super) fn stop_next(&mut self) -> bool {
        if *self == Self::End {
            *self = Self::Off;
            true
        } else {
            self.expired(now())
        }
    }

    pub(super) fn tick(&mut self, ctx: &Context) -> bool {
        if let Self::Until(deadline) = *self {
            let at = now();
            if self.expired(at) {
                return true;
            }
            ctx.request_repaint_after(Duration::from_secs((deadline - at).min(60)));
        }
        false
    }
    pub(super) fn label(self) -> String {
        match self {
            Self::Off => "Off".to_owned(),
            Self::End => "End of this video".to_owned(),
            Self::Until(end) => format!("{} min remaining", end.saturating_sub(now()).div_ceil(60)),
        }
    }
    pub(super) fn menu(&mut self, ui: &mut Ui) -> bool {
        let current = now();
        if !matches!(self, Self::Off) {
            playback::info_row(ui, "Stop after", &self.label());
            ui.separator();
        }
        for (label, value) in [
            ("Off", Self::Off),
            ("End of this video", Self::End),
            ("15 minutes", Self::Until(current + 900)),
            ("30 minutes", Self::Until(current + 1800)),
            ("45 minutes", Self::Until(current + 2700)),
            ("1 hour", Self::Until(current + 3600)),
            ("90 minutes", Self::Until(current + 5400)),
        ] {
            if playback::option(
                ui,
                label,
                *self == value && !matches!(value, Self::Until(_)),
            ) {
                *self = value;
                return true;
            }
        }
        false
    }
}

#[derive(Default)]
pub(super) struct State {
    pub sleep: Sleep,
    pub chapter_open: bool,
    rows: Vec<Title>,
    seasons: Vec<u64>,
    season: u64,
    request: Option<mpsc::Receiver<plex::Result<Vec<Title>>>>,
    attempted: bool,
    scroll_to_current: bool,
}

fn episodes(mut items: Vec<Title>, show: &str) -> Vec<Title> {
    let mut keys = std::collections::HashSet::new();
    items.retain_mut(|t| {
        if t.kind != "episode"
            || t.key.parse::<u64>().is_err()
            || (!t.show_key.is_empty() && t.show_key != show)
            || !keys.insert(t.key.clone())
        {
            return false;
        }
        t.show_key = show.to_owned();
        true
    });
    // Preserve Plex's selected episode ordering within each season.
    items.sort_by_key(|t| (t.season == 0, t.season));
    items
}

pub(super) fn can_browse(current: &Playback) -> Option<&Title> {
    current
        .item
        .as_ref()
        .filter(|t| !current.trailer && t.kind == "episode" && t.show_key.parse::<u64>().is_ok())
}

pub(super) fn empty(ui: &mut Ui, message: &str) {
    let (b, _) = ui.allocate_exact_size(vec2(ui.available_width(), 60.), Sense::hover());
    lines(
        ui,
        b.min + vec2(6., 12.),
        message,
        b.width() - 12.,
        2,
        15.,
        DIM,
        "body",
    );
}

// Called from a scroll area. Register off-screen buttons for keyboard navigation,
// but never fetch or draw their artwork until scrolled into view.
pub(super) struct Entry<'a> {
    pub name: &'a str,
    pub caption: &'a str,
    pub image: &'a str,
    pub active: bool,
    pub watched: bool,
    pub progress: f32,
}

impl Entry<'_> {
    pub(super) fn row(
        &self,
        ui: &mut Ui,
        art: &mut Option<art::Art>,
        fallback: Option<&TextureHandle>,
        center_on_open: bool,
    ) -> bool {
        let (r, a) = ui.allocate_exact_size(vec2(ui.available_width(), 74.), Sense::click());
        playback::menu_focus(ui, &a);
        if center_on_open {
            a.scroll_to_me(Some(Align::Center));
            a.request_focus();
        }
        if ui.is_rect_visible(r) {
            let hot = a.hovered() || a.has_focus();
            if hot || self.active {
                fill(
                    ui,
                    r,
                    9,
                    if self.active {
                        Color32::from_rgb(10, 55, 64)
                    } else {
                        RAISED
                    },
                );
            }
            if a.has_focus() {
                border(ui, r, 9, CYAN);
            }
            let thumb = boxat(r.left() + 8., r.top() + 7., 106., 60.);
            fill(ui, thumb, 6, INK);
            let image = art.as_mut().and_then(|art| art.get(self.image, 240));
            if let Some(texture) = image.as_ref().or(fallback) {
                picture(ui, thumb, texture, 6);
            } else {
                glyph(
                    ui,
                    thumb.center(),
                    if self.active { SOUND } else { PLAY },
                    16.,
                    if self.active { CYAN } else { DIM },
                );
            }
            if self.progress > 0. {
                fill(
                    ui,
                    boxat(
                        thumb.left(),
                        thumb.bottom() - 3.,
                        thumb.width() * self.progress.min(1.),
                        3.,
                    ),
                    1,
                    CYAN,
                );
            }
            let start = r.min + vec2(126., 14.);
            lines(
                ui,
                start,
                self.name,
                r.width() - 138.,
                1,
                16.,
                WHITE,
                "semibold",
            );
            let mut note = start + vec2(0., 27.);
            if self.watched && !self.active {
                glyph(ui, note + vec2(6., 8.), CHECK, 13., CYAN);
                note.x += 19.;
            }
            lines(
                ui,
                note,
                self.caption,
                r.right() - note.x - 8.,
                1,
                14.,
                if self.active { CYAN } else { DIM },
                "body",
            );
        }
        a.on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(self.name)
            .clicked()
    }
}

impl State {
    fn load(&mut self, ctx: &Context, server: &Server, current: &Title) {
        if !self.attempted {
            self.attempted = true;
            let (tx, rx) = mpsc::channel();
            self.request = Some(rx);
            let show = current.show_key.clone();
            let server = server.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let result = server
                    .list(&format!("/library/metadata/{show}/allLeaves"))
                    .map(|items| episodes(items, &show));
                let _ = tx.send(result);
                ctx.request_repaint();
            });
        }
        let Some(rx) = &self.request else { return };
        match rx.try_recv() {
            Ok(Ok(items)) => {
                self.rows = items;
                self.seasons = self.rows.iter().map(|t| t.season).collect();
                self.seasons.dedup();
                self.season = if self.seasons.contains(&current.season) {
                    current.season
                } else {
                    self.seasons.first().copied().unwrap_or_default()
                };
                self.scroll_to_current = true;
            }
            Err(mpsc::TryRecvError::Empty) => return,
            _ => {}
        }
        self.request = None;
    }

    pub(super) fn season_bar(
        &mut self,
        ui: &Ui,
        panel: Rect,
        current: &Title,
        server: &Server,
    ) -> u64 {
        self.load(ui.ctx(), server, current);
        let y = panel.top() + 73.;
        let label = if self.season == 0 {
            "Specials".to_string()
        } else {
            format!("Season {}", self.season)
        };
        if let Some(i) = self.seasons.iter().position(|&n| n == self.season) {
            center(
                ui,
                pos2(panel.center().x, y),
                &label,
                16.,
                WHITE,
                "semibold",
            );
            for (x, icon, id, index) in [
                (
                    panel.left() + 38.,
                    "\u{e76b}",
                    "Previous season",
                    i.checked_sub(1),
                ),
                (
                    panel.right() - 38.,
                    "\u{e76c}",
                    "Next season",
                    (i + 1 < self.seasons.len()).then_some(i + 1),
                ),
            ] {
                let rect = Rect::from_center_size(pos2(x, y), vec2(36., 32.));
                let Some(index) = index else {
                    glyph(ui, rect.center(), icon, 14., LINE);
                    continue;
                };
                let response = hit(ui, rect, id).on_hover_text(id);
                playback::menu_focus(ui, &response);
                if response.hovered() || response.has_focus() {
                    fill(ui, rect, 8, RAISED);
                }
                glyph(ui, rect.center(), icon, 14., CYAN);
                if response.clicked() {
                    self.season = self.seasons[index];
                    self.scroll_to_current = true;
                }
            }
        }
        self.season
    }

    pub(super) fn browser(
        &mut self,
        ui: &mut Ui,
        current: &Title,
        art: &mut Option<art::Art>,
        spoilers: bool,
    ) -> Option<Title> {
        if self.request.is_some() {
            empty(ui, "Loading episodes from Plex…");
        } else if self.rows.is_empty() {
            empty(ui, "No episodes available from Plex.");
            if playback::option(ui, "Try again", false) {
                self.attempted = false;
                ui.ctx().request_repaint();
            }
        }
        let initial = std::mem::take(&mut self.scroll_to_current);
        for (i, t) in self
            .rows
            .iter()
            .filter(|t| t.season == self.season)
            .enumerate()
        {
            let active = t.key == current.key;
            let hide = !active && editions::protected(t, spoilers);
            let mut note = format!("E{}", t.episode);
            if active {
                note.push_str("   ·   Now playing");
            } else if t.duration > 0. {
                if t.offset > 0. && t.offset < t.duration {
                    note.push_str(&format!(
                        "   ·   {:.0} min left",
                        ((t.duration - t.offset) / 60.).ceil()
                    ));
                } else {
                    note.push_str(&format!("   ·   {:.0} min", (t.duration / 60.).max(1.)));
                }
            }
            let hidden = format!("Episode {}", t.episode);
            let row = Entry {
                name: if hide { &hidden } else { &t.name },
                caption: &note,
                image: if hide { "" } else { &t.wide },
                active,
                watched: t.watched,
                progress: if active { 0. } else { t.progress() },
            };
            let focus = initial && (active || self.season != current.season && i == 0);
            if row.row(ui, art, None, focus) {
                return Some(t.clone());
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timers_are_one_shot_and_only_stop_autoplay_when_due() {
        let mut timer = Sleep::End;
        assert!(!timer.expired(u64::MAX));
        assert!(timer.stop_next());
        assert!(!timer.stop_next());
        timer = Sleep::Until(3600);
        assert!(!timer.expired(3599));
        assert!(timer.expired(3600));
        assert!(!timer.expired(3601));
        assert!(!Sleep::Until(u64::MAX).stop_next());
        assert!(Sleep::Until(0).stop_next());
    }
    #[test]
    fn legacy_preferences_never_enable_automatic_skips() {
        let options: Options = serde_json::from_str("{}").unwrap();
        assert!(!options.intro && !options.credits);
    }
    #[test]
    fn series_rows_ignore_duplicates_unrelated_titles_and_sort_specials_last() {
        let episode = |key: &str, show: &str, season| Title {
            key: key.into(),
            show_key: show.into(),
            season,
            kind: "episode".into(),
            ..Default::default()
        };
        let items = episodes(
            vec![
                episode("9", "8", 0),
                episode("2", "8", 1),
                episode("2", "8", 1),
                episode("14", "8", 2),
                episode("3", "6", 1),
                episode("1", "", 1),
                episode("invalid", "8", 1),
                Title::default(),
            ],
            "8",
        );
        assert_eq!(
            items.iter().map(|t| t.key.as_str()).collect::<Vec<_>>(),
            ["2", "1", "14", "9"]
        );
        assert!(items.iter().all(|t| t.show_key == "8"));
    }
}
