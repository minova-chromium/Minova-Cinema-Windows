use super::*;
use crate::browse::{POSTER_CAPTION, bookmark, card, play_icon, scroll, sub};
use std::{collections::BTreeSet, sync::OnceLock};

// Match the active show's own episode list so a stale Continue Watching
// entry can never redirect the button to a different or unavailable title.
pub(super) fn episode_target<'a>(
    show_key: &str,
    episodes: &'a [Title],
    ongoing: &[Title],
) -> Option<(&'a Title, bool)> {
    let episodes = episodes.iter().filter(|e| {
        e.kind == "episode"
            && !e.key.is_empty()
            && (e.show_key.is_empty() || e.show_key == show_key)
    });
    let regular = episodes.clone().any(|e| e.season != 0);
    let list = episodes.filter(|e| !regular || e.season != 0);
    let rank = |e: &&Title| (e.season, e.episode);
    let progress = list.clone().any(|e| e.watched || e.offset > 0.);
    let mut continuing = ongoing
        .iter()
        .filter(|t| t.kind == "episode" && (t.show_key.is_empty() || t.show_key == show_key))
        .filter_map(|t| list.clone().find(|e| e.key == t.key && !e.watched));
    // Keep an unfinished episode ahead of a suggestion with no progress.
    // If Plex has no suggestion, continue from the last watched episode
    // before going back to earlier gaps in the series.
    let last = list
        .clone()
        .filter(|e| e.watched)
        .max_by_key(|e| (e.last_viewed, rank(e)));
    let target = continuing
        .clone()
        .find(|e| e.offset > 0.)
        .or_else(|| {
            list.clone()
                .filter(|e| !e.watched && e.offset > 0.)
                .min_by_key(|e| (std::cmp::Reverse(e.last_viewed), rank(e)))
        })
        .or_else(|| continuing.next())
        .or_else(|| {
            list.clone()
                .filter(|e| !e.watched)
                .min_by_key(|e| (last.is_some_and(|prev| rank(e) < rank(&prev)), rank(e)))
        });
    if let Some(ep) = target {
        return Some((
            ep,
            progress
                || ongoing.iter().any(|e| {
                    e.kind == "episode"
                        && (e.show_key.is_empty() || e.show_key == show_key)
                        && e.key == ep.key
                }),
        ));
    }
    // A fully watched series starts a replay from the beginning.
    list.min_by_key(rank).map(|ep| (ep, false))
}

fn backdrop(ui: &Ui, art: &mut art::Art, t: &Title, area: Rect, pad: f32) {
    let h = area.height();
    let w = area.width();
    let right = boxat(area.left() + w * 0.15, area.top(), w * 0.85, h);
    let wide = art.get(&t.wide, 1920);
    let show_poster = t.kind == "season" || wide.is_none();
    if let Some(image) = wide {
        // Keep the subject on the right, with a little room above faces.
        let crop = (right.aspect_ratio() / image.aspect_ratio()).max(0.01);
        let height = (1. / crop).min(1.);
        let uv = Rect::from_min_size(
            pos2((1. - crop.min(1.)) * 0.5, (1. - height) * 0.28),
            vec2(crop.min(1.), height),
        );
        Image::new(&image).uv(uv).paint_at(ui, right);
        // Keep the title legible even over a very light backdrop.
        fade(ui, right, INK, CLEAR, true);
        fade(
            ui,
            boxat(right.left(), right.top(), right.width() * 0.61, h),
            INK,
            CLEAR,
            true,
        );
        fade(
            ui,
            boxat(area.left(), area.top(), w, h * 0.22),
            Color32::from_black_alpha(78),
            CLEAR,
            false,
        );
        fade(
            ui,
            boxat(area.left(), area.top() + h * 0.53, w, h * 0.47),
            CLEAR,
            INK,
            false,
        );
    }
    if show_poster && let Some(image) = art.get(&t.poster, 360) {
        let width = (h * 0.54).min(w * 0.27);
        let b = Rect::from_center_size(
            pos2(area.right() - pad - width * 0.5, area.center().y),
            vec2(width, width * 1.5),
        );
        picture(ui, b, &image, 12);
        border(ui, b, 12, Color32::from_white_alpha(34));
    }
}

pub(super) fn pill(ui: &Ui, r: Rect, label: &str, icon: &str, primary: bool) -> bool {
    let a = hit(ui, r, ("details", label));
    a.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    let hot = a.hovered() || a.has_focus();
    let fg = if primary { INK } else { WHITE };
    let bg = match (primary, hot) {
        (true, true) => CYAN,
        (true, false) => WHITE,
        (false, true) => RAISED,
        (false, false) => Color32::from_white_alpha(18),
    };
    fill(ui, r, 9, bg);
    if !primary {
        border(
            ui,
            r,
            9,
            if hot {
                CYAN
            } else {
                Color32::from_white_alpha(38)
            },
        );
    }
    let size = if primary { 18. } else { 15. };
    let face = if primary { "bold" } else { "semibold" };
    let tw = ui
        .painter()
        .layout_no_wrap(label.into(), font(size, face), fg)
        .size()
        .x;
    let c = r.center() - vec2(tw / 2., 0.);
    if icon.is_empty() {
        text(ui, c, label, size, fg, face);
    } else {
        let p = c - vec2(6., 0.);
        if icon == PLAY {
            play_icon(ui, p, size - 2., fg);
        } else {
            glyph(ui, p, icon, size, fg);
        }
        text(ui, c + vec2(14., 0.), label, size, fg, face);
    }
    a.clicked()
}

fn progress(ui: &Ui, b: Rect, frac: f32) {
    fill(ui, b, 3, Color32::from_white_alpha(70));
    fill(
        ui,
        Rect::from_min_size(b.min, vec2(b.width() * frac, b.height())),
        3,
        CYAN,
    );
}

fn episode_label(t: &Title) -> String {
    if t.season == 0 {
        format!("Special {}", t.episode)
    } else {
        format!("S{} E{}", t.season, t.episode)
    }
}
fn title_meta(t: &Title) -> String {
    let mut parts: Vec<_> = t.meta.split("   ·   ").filter(|s| !s.is_empty()).collect();
    let release;
    if t.kind == "episode" && t.release_date % 10000 != 0 {
        release = format!(
            "Aired {:04}-{:02}-{:02}",
            t.release_date / 10000,
            t.release_date / 100 % 100,
            t.release_date % 100
        );
        if parts
            .first()
            .is_some_and(|s| s.parse::<u64>() == Ok(t.year))
        {
            parts.remove(0);
        }
        parts.insert(0, &release);
    }
    if !t.genre.is_empty() {
        parts.push(&t.genre);
    }
    parts.join("   ·   ")
}

fn play_label(t: &Title, resume: bool) -> String {
    let verb = if resume { "Resume" } else { "Play" };
    if t.kind == "episode" {
        format!("{verb} {}", episode_label(t))
    } else {
        verb.into()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LibraryAction {
    Watchlist,
    Watched,
    Series,
    Season(u64),
    Episode,
}

impl LibraryAction {
    fn labels(self, active: bool) -> (&'static str, &'static str) {
        match (self, active) {
            (Self::Watchlist, false) => ("Watchlist", "Add to Plex Watchlist"),
            (Self::Watchlist, true) => ("In Watchlist", "Remove from Plex Watchlist"),
            (Self::Series, false) => ("Mark all watched", "Mark all episodes watched"),
            (Self::Series, true) => ("All watched", "Mark all episodes unwatched"),
            (Self::Season(_), false) => ("Mark season watched", "Mark this season watched"),
            (Self::Season(_), true) => ("Season watched", "Mark this season unwatched"),
            (Self::Watched, false) => ("Mark watched", "Mark watched"),
            (Self::Watched, true) => ("Watched", "Mark unwatched"),
            (Self::Episode, false) => ("", "Mark episode watched"),
            (Self::Episode, true) => ("", "Mark episode unwatched"),
        }
    }

    fn button(self, ui: &Ui, b: Rect, key: &str, active: bool) -> bool {
        let (caption, label) = self.labels(active);
        let a = hit(ui, b, ("detail-action", key, label)).on_hover_text(label);
        a.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
        let hot = a.hovered() || a.has_focus();
        let fg = if active { CYAN } else { WHITE };
        let row = self == Self::Episode;
        let bg = if hot {
            RAISED
        } else if active {
            Color32::from_rgb(12, 54, 67)
        } else {
            Color32::from_black_alpha(125)
        };
        let radius = if row { 20 } else { 9 };
        fill(ui, b, radius, bg);
        border(
            ui,
            b,
            radius,
            if hot {
                CYAN
            } else {
                Color32::from_white_alpha(60)
            },
        );
        let mut p = b.center();
        if !row {
            let tw = ui
                .painter()
                .layout_no_wrap(caption.into(), font(15., "semibold"), fg)
                .size()
                .x;
            p.x -= tw / 2. + 5.;
            text(ui, p + vec2(20., 0.), caption, 15., fg, "semibold");
        }
        if self == Self::Watchlist {
            bookmark(ui, p, 20., active, fg);
        } else if row {
            if active || hot {
                glyph(ui, p, CHECK, 17., fg);
            } else {
                // Inactive and watched episodes remain distinct without color.
                ui.painter().circle_stroke(p, 7., Stroke::new(1.5_f32, DIM));
            }
        } else {
            if active {
                ui.painter().circle_filled(p, 9., CYAN);
            } else {
                ui.painter()
                    .circle_stroke(p, 8.5, Stroke::new(1.4_f32, WHITE));
            }
            glyph(ui, p, CHECK, 12., if active { INK } else { WHITE });
        }
        let scope = match self {
            Self::Series => "all seasons".to_owned(),
            Self::Season(index) => season_name(index),
            _ => return a.clicked(),
        };
        let status = if active { "unwatched" } else { "watched" };
        let popup = a.id.with("all-episodes");
        if a.clicked() {
            ui.memory_mut(|m| m.toggle_popup(popup));
        }
        if !ui.is_rect_visible(b) || ui.input(|i| i.raw_scroll_delta != Vec2::ZERO) {
            if ui.memory(|m| m.is_popup_open(popup)) {
                ui.memory_mut(|m| m.close_popup());
            }
            return false;
        }
        popup_above_or_below_widget(
            ui,
            popup,
            &a,
            AboveOrBelow::Below,
            PopupCloseBehavior::CloseOnClick,
            |ui| {
                let (r, _) = ui.allocate_exact_size(vec2(300., 103.), Sense::hover());
                lines(
                    ui,
                    r.min + vec2(10., 4.),
                    &format!("Mark every episode in {scope} as {status} on Plex?"),
                    278.,
                    2,
                    15.,
                    WHITE,
                    "semibold",
                );
                let y = r.top() + 55.;
                if pill(ui, boxat(r.left() + 6., y, 92., 42.), "Cancel", "", false) {
                    ui.memory_mut(|m| m.close_popup());
                }
                pill(
                    ui,
                    boxat(r.left() + 108., y, 186., 42.),
                    if active {
                        "Mark all unwatched"
                    } else {
                        "Mark all watched"
                    },
                    "",
                    true,
                )
            },
        )
        .unwrap_or(false)
    }
}

fn play_context(ui: &Ui, x: f32, y: f32, width: f32, t: &Title, resume: bool) {
    let info = if t.kind == "episode" {
        t.name.clone()
    } else if t.progress() > 0. {
        format!("{} left", clock(t.duration - t.offset))
    } else {
        return;
    };
    let show_time = t.progress() > 0. && resume;
    let w = width.min(355.);
    lines(
        ui,
        pos2(x, y + if show_time { 4. } else { 14. }),
        &info,
        w,
        1,
        16.,
        WHITE,
        "semibold",
    );
    if show_time {
        progress(ui, boxat(x, y + 35., w.min(232.), 4.), t.progress());
    }
}

fn artwork_height(height: f32, show: bool) -> f32 {
    // At minimum window height allow one entire episode card or a row of portraits.
    let reserve = if show { 190. } else { 219. };
    (height * 0.64).min(height - reserve).clamp(240., 674.)
}

// Pin the season controls just below the main navigation, without changing
// content height or moving the scroll thumb as they reach their stop.
fn section_geometry(content: Rect, natural_y: f32, pinned_back: bool) -> (Rect, f32) {
    let y = natural_y.max(content.top() + 12.);
    let inset = if pinned_back && y < content.top() + 64. {
        118.
    } else {
        0.
    };
    (
        boxat(content.left() + inset, y, content.width() - inset, 40.),
        y + 50.,
    )
}

fn season_name(index: u64) -> String {
    if index == 0 {
        "Specials".into()
    } else {
        format!("Season {index}")
    }
}

fn season_progress(season: &Title, episodes: &[Title]) -> (usize, usize) {
    let list = episodes.iter().filter(|e| {
        e.kind == "episode"
            && !e.key.is_empty()
            && (e.show_key.is_empty() || e.show_key == season.show_key)
            && if e.season_key.is_empty() {
                e.season == season.season
            } else {
                e.season_key == season.key
            }
    });
    let total = list.clone().count();
    (list.filter(|e| e.watched).count(), total)
}

// Show-level metadata has the series poster. Only the season directories
// contain Plex’s selected artwork and synopsis for each individual season.
#[derive(Clone)]
struct SeasonIndex {
    scope: Id,
    fetched: Instant,
    data: Arc<OnceLock<plex::Result<Vec<Title>>>>,
}

impl SeasonIndex {
    fn request(ui: &Ui, server: &Server, show: &Title, live: bool) -> Self {
        let id = Id::new("detail-season-index");
        let scope = Id::new((&server.id, &server.base, &server.token, &show.key));
        if let Some(existing) = ui.data(|d| d.get_temp::<Self>(id))
            && existing.scope == scope
            && existing.fetched.elapsed() < Duration::from_secs(300)
        {
            return existing;
        }
        let this = Self {
            scope,
            fetched: Instant::now(),
            data: Arc::default(),
        };
        ui.data_mut(|d| d.insert_temp(id, this.clone()));
        let server = server.clone();
        let key = show.key.clone();
        let data = this.data.clone();
        let ctx = ui.ctx().clone();
        std::thread::spawn(move || {
            let result =
                offline::read_with_lan(&server, live, |s| s.seasons(&key)).map(|(items, _)| items);
            let _ = data.set(result);
            ctx.request_repaint();
        });
        this
    }

    fn draw(
        &self,
        ui: &Ui,
        art: &mut art::Art,
        area: Rect,
        show: &Title,
        episodes: &[Title],
        open: &mut Option<Title>,
    ) -> f32 {
        let seasons = match self.data.get() {
            Some(Ok(list)) if !list.is_empty() => list,
            Some(result) => {
                text(
                    ui,
                    area.left_center(),
                    if result.is_err() {
                        "Couldn’t load seasons from Plex."
                    } else {
                        "No seasons found on Plex."
                    },
                    16.,
                    DIM,
                    "body",
                );
                if pill(
                    ui,
                    boxat(area.left() + 270., area.top(), 105., 40.),
                    "Retry",
                    "",
                    false,
                ) {
                    ui.data_mut(|d| d.remove::<Self>(Id::new("detail-season-index")));
                }
                return 56.;
            }
            None => {
                text(ui, area.left_center(), "Loading seasons…", 16., DIM, "body");
                return 56.;
            }
        };
        let (cols, cw) = crate::browse::columns(area.width(), 151.);
        let row_height = cw * 1.5 + POSTER_CAPTION + 16.;
        for (i, s) in seasons.iter().enumerate() {
            let x = area.left() + (i % cols) as f32 * (cw + 18.);
            let y = area.top() + (i / cols) as f32 * row_height;
            let rect = boxat(x, y, cw, cw * 1.5);
            if !ui.is_rect_visible(boxat(x, y, cw, row_height)) {
                continue;
            }
            #[cfg(feature = "qa")]
            if i == 0 {
                ui.data_mut(|d| {
                    d.insert_temp(
                        Id::new("qa-season-card"),
                        rect.intersect(ui.clip_rect()).center(),
                    )
                });
            }
            let mut item = s.clone();
            if item.name.is_empty() {
                item.name = season_name(s.season);
            }
            if item.poster.is_empty() {
                item.poster = show.poster.clone();
            }
            if item.wide.is_empty() {
                item.wide = show.wide.clone();
            }
            let (watched, total) = season_progress(s, episodes);
            if total > 0 {
                item.watched = watched == total;
                item.remaining = Some((total - watched) as u64);
                item.extra = format!("{watched} of {total} watched");
            }
            if card(ui, art, rect, &item, false, ("season-card", &s.key)) {
                item.extra = show.name.clone();
                *open = Some(item);
            }
        }
        seasons.len().div_ceil(cols) as f32 * row_height
    }
}

fn season_jump(ui: &Ui, area: Rect, target: &Title, spoilers: bool) -> bool {
    let label = format!("Find {}", episode_label(target));
    let b = boxat(area.left(), area.top(), 122., area.height());
    let a = hit(ui, b, ("find-episode", &target.key));
    let a = if editions::protected(target, spoilers) {
        a
    } else {
        a.on_hover_text(&target.name)
    };
    a.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
    if a.hovered() || a.has_focus() {
        fill(ui, b, 8, RAISED);
    }
    center(ui, b.center(), &label, 14., CYAN, "semibold");
    a.clicked()
}

fn section_tabs(
    ui: &Ui,
    area: Rect,
    has_cast: bool,
    cast: &mut bool,
    has_seasons: bool,
    seasons: &mut bool,
) -> f32 {
    let compact = area.width() < 900.;
    let mut x = area.left();
    for (i, (w, label)) in [(114., "Episodes"), (146., "Cast & Crew"), (98., "Seasons")]
        .into_iter()
        .enumerate()
    {
        if i == 1 && !has_cast || i == 2 && !has_seasons {
            continue;
        }
        let width = if compact { w * 0.86 } else { w };
        let r = boxat(x, area.top(), width, area.height());
        x += width + if compact { 11. } else { 25. };
        let a = hit(ui, r, ("details-section", i));
        #[cfg(feature = "qa")]
        ui.data_mut(|d| d.insert_temp(Id::new(("qa-section", label)), r.center()));
        a.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
        if a.clicked() {
            *cast = i == 1;
            *seasons = i == 2;
        }
        let active = match i {
            1 => *cast,
            2 => *seasons,
            _ => !*cast && !*seasons,
        };
        let c = if active {
            WHITE
        } else if a.hovered() || a.has_focus() {
            CYAN
        } else {
            DIM
        };
        let title = text(
            ui,
            r.left_center(),
            label,
            if compact { 19. } else { 23. },
            c,
            "bold",
        );
        if active {
            fill(ui, boxat(r.left(), r.bottom(), title.width(), 3.), 2, CYAN);
        }
    }
    x
}

fn season_picker(
    ui: &mut Ui,
    mut area: Rect,
    episodes: &[Title],
    selected: &mut u64,
    single: bool,
) -> Rect {
    if !single && !episodes.is_empty() {
        let seasons: BTreeSet<_> = episodes.iter().map(|t| t.season).collect();
        let width = if area.width() < 460. { 133. } else { 161. };
        let mut picker = sub(
            ui,
            boxat(area.left(), area.top(), width + 4., area.height()),
        );
        picker.spacing_mut().interact_size.y = 39.;
        picker.spacing_mut().button_padding = vec2(12., 7.);
        picker.visuals_mut().widgets.inactive.weak_bg_fill = PANEL;
        picker.visuals_mut().widgets.inactive.corner_radius = CornerRadius::same(10);
        ComboBox::from_id_salt("season")
            .selected_text(RichText::new(season_name(*selected)).font(font(16., "semibold")))
            .width(width)
            .show_ui(&mut picker, |ui| {
                for n in seasons {
                    ui.selectable_value(
                        selected,
                        n,
                        RichText::new(season_name(n)).font(font(15., "body")),
                    );
                }
            });
        area.min.x += width + 7.;
    }
    let eps = episodes.iter().filter(|e| e.season == *selected);
    let total = eps.clone().count();
    let watched = eps.filter(|e| e.watched).count();
    if total > 0 && area.width() >= 235. {
        ui.painter().text(
            area.right_center(),
            Align2::RIGHT_CENTER,
            if area.width() < 275. {
                format!("{watched}/{total} watched")
            } else {
                format!("{watched} of {total} watched")
            },
            font(15., "semibold"),
            DIM,
        );
    }
    area
}

fn episode_row(ui: &Ui, art: &mut art::Art, e: &Title, b: Rect, current: bool) -> bool {
    let a = hit(
        ui,
        Rect::from_min_max(b.min, b.max - vec2(111., 0.)),
        ("episode", &e.key),
    );
    let hot = a.hovered() || a.has_focus();
    let label = episode_label(e);
    a.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("{label} {}", e.name)));
    if hot || current {
        fill(ui, b, 15, if hot { RAISED } else { PANEL });
        if a.has_focus() {
            border(ui, b, 15, CYAN);
        }
    }
    let thumb = boxat(b.left() + 12., b.top() + 12., 192., 108.);
    fill(ui, thumb, 10, Color32::from_white_alpha(18));
    if let Some(img) = art.get(&e.wide, 420) {
        picture(ui, thumb, &img, 10);
    } else {
        center(ui, thumb.center(), &label, 21., DIM, "bold");
    }
    if e.progress() > 0. {
        progress(
            ui,
            boxat(
                thumb.left() + 9.,
                thumb.bottom() - 12.,
                thumb.width() - 18.,
                4.,
            ),
            e.progress(),
        );
    }
    if e.watched {
        let p = thumb.right_top() + vec2(-18., 18.);
        ui.painter().circle_filled(p, 11., CYAN);
        glyph(ui, p, CHECK, 13., INK);
    }
    let p = b.min + vec2(226., 12.);
    let w = b.width() - 412.;
    let tag = if current { "   ·   UP NEXT" } else { "" };
    text(
        ui,
        p + vec2(0., 10.),
        &format!("{label}{tag}"),
        14.,
        if current { CYAN } else { DIM },
        "bold",
    );
    lines(ui, p + vec2(0., 23.), &e.name, w, 1, 20., WHITE, "bold");
    lines(ui, p + vec2(0., 57.), &e.summary, w, 2, 15., DIM, "body");
    if e.duration > 0. {
        ui.painter().text(
            b.right_top() + vec2(-21., 22.),
            Align2::RIGHT_CENTER,
            format!("{} min", (e.duration / 60.).ceil() as u64),
            font(14., "semibold"),
            DIM,
        );
    }
    let c = b.right_center() - vec2(136., -5.);
    ui.painter().circle_filled(
        c,
        19.,
        if hot {
            WHITE
        } else {
            Color32::from_white_alpha(18)
        },
    );
    play_icon(ui, c, 14., if hot { INK } else { WHITE });
    a.clicked()
}

fn related<'a>(source: &Title, movies: &'a [Title], limit: usize) -> Vec<&'a Title> {
    let genres: Vec<_> = source.genre.split(", ").filter(|s| !s.is_empty()).collect();
    if genres.is_empty() {
        return Vec::new();
    }
    let mut ranked = Vec::new();
    for t in movies {
        if t.key == source.key || t.name.eq_ignore_ascii_case(&source.name) {
            continue;
        }
        let score = t.genre.split(", ").filter(|g| genres.contains(g)).count();
        if score > 0 {
            ranked.push((std::cmp::Reverse((score, !t.watched, t.added)), t));
        }
    }
    ranked.sort_unstable_by_key(|(score, _)| *score);
    ranked.into_iter().take(limit).map(|(_, t)| t).collect()
}

impl Preview {
    pub(super) fn details(&mut self, ui: &mut Ui, r: Rect, pad: f32) {
        self.people.update(ui.ctx());
        if self.profile(ui, r, pad) {
            return;
        }
        let Some(original) = &self.detail else { return };
        let masked =
            editions::protected(original, self.prefs.spoilers).then(|| editions::masked(original));
        let t = masked.as_ref().unwrap_or(original);
        let Some(server) = self.server.as_ref() else {
            return;
        };
        let mut trailer = None;
        let mut mark = None;
        let mut watchlist = false;
        let mut edit_lists = false;
        let mut changed_version = false;
        let season = t.kind == "season";
        let show = season || t.kind == "show";
        let target = if show {
            episode_target(
                if season { &t.show_key } else { &t.key },
                &self.episodes,
                &self.lib.ongoing,
            )
        } else {
            Some((original, original.offset > 0.))
        };
        let art = self.art.as_mut().unwrap();
        let mut inner = sub(ui, r);
        let x = r.left() + pad;
        let width = r.width() - 2. * pad;
        let mut play = None;
        let mut back = false;
        let mut open = None;
        scroll(("details", &t.key)).show(&mut inner, |ui| {
            ui.set_min_width(ui.available_width());
            let top = ui.max_rect().top();
            let compact = r.height() < 710.;
            let clip = ui.clip_rect();
            let scrolled = top < r.top() - 3.;
            if scrolled {
                ui.set_clip_rect(
                    clip.intersect(Rect::from_min_max(pos2(r.left(), r.top() + 62.), r.max)),
                );
            }
            let copy = (width * 0.60).min(770.);
            let size = if compact {
                32.
            } else {
                (width * 0.049).clamp(39., 67.)
            };
            let natural = ui
                .painter()
                .layout_no_wrap(t.name.clone(), font(size, "bold"), WHITE)
                .size()
                .x;
            let size = if natural > copy {
                (size * 1.65 * copy / natural).clamp(
                    if compact { 24. } else { 30. },
                    size.min(if compact { 26. } else { 49. }),
                )
            } else {
                size
            };
            let h = artwork_height(r.height(), show);
            let area = boxat(r.left(), top, r.width(), h);
            backdrop(ui, art, t, area, pad);
            let mut y = if compact {
                top + 20.
            } else {
                top + (h * 0.19).max(85.)
            };
            let tag = match t.kind.as_str() {
                "episode" | "season" => t.extra.to_uppercase(),
                "show" => "SERIES".to_string(),
                _ => "MOVIE".to_string(),
            };
            if compact {
                lines(
                    ui,
                    pos2(x + 120., y),
                    &tag,
                    copy - 120.,
                    1,
                    14.,
                    CYAN,
                    "bold",
                );
                y = top + 58.;
            } else {
                lines(ui, pos2(x, y), &tag, copy, 1, 14., CYAN, "bold");
                y += 22.;
            }
            if !matches!(t.kind.as_str(), "season" | "episode")
                && let Some(logo) = art.get(&t.clear_logo, 740)
            {
                let max_height = if compact {
                    if show { 67. } else { 56. }
                } else {
                    117.
                };
                let scale = (max_height / logo.size_vec2().y)
                    .min(copy.min(if compact { 400. } else { 535. }) / logo.size_vec2().x);
                let b = Rect::from_min_size(
                    pos2(x, y + if compact { 0. } else { 5. }),
                    logo.size_vec2() * scale,
                );
                Image::new(&logo).paint_at(ui, b);
                y = b.bottom() + if compact { 8. } else { 18. };
            } else {
                y += lines(ui, pos2(x, y), &t.name, copy, 2, size, WHITE, "bold") + 8.;
            }
            let meta = title_meta(t);
            if !meta.is_empty() {
                y += lines(
                    ui,
                    pos2(x, y),
                    &meta,
                    copy,
                    1,
                    if compact { 15. } else { 16. },
                    WHITE,
                    "semibold",
                ) + if compact { 6. } else { 14. };
            }
            let tagline = t.tagline.trim();
            if !tagline.is_empty() {
                let h = lines(ui, pos2(x, y), tagline, copy, 1, 16., CYAN, "semibold");
                ui.interact(
                    boxat(x, y, copy, h),
                    ui.id().with(("tagline", &t.key)),
                    Sense::hover(),
                )
                .on_hover_text(tagline);
                y += h + if compact { 4. } else { 8. };
            }
            if masked.is_some() {
                y += lines(
                    ui,
                    pos2(x, y),
                    "Episode details are hidden until you’ve watched it.",
                    copy,
                    2,
                    16.,
                    DIM,
                    "body",
                );
            } else if !t.summary.is_empty() {
                let id = ui.id().with(("full-summary", &t.key));
                let expanded = ui.data(|d| d.get_temp::<bool>(id).unwrap_or_default());
                let color = Color32::from_rgb(208, 219, 232);
                let mut job = text::LayoutJob::simple(
                    t.summary.clone(),
                    font(if compact { 16. } else { 17. }, "body"),
                    color,
                    copy.min(602.),
                );
                if !expanded {
                    job.wrap.max_rows =
                        (if compact { 2 } else { 4 }) - usize::from(!tagline.is_empty());
                }
                let galley = ui.painter().layout_job(job);
                let more = expanded || galley.elided;
                let height = galley.size().y;
                ui.painter().galley(pos2(x, y), galley, color);
                y += height;
                if more {
                    let a = hit(ui, boxat(x, y + 3., 116., 28.), "toggle-summary");
                    let label = if expanded { "Show less" } else { "Read more" };
                    a.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
                    text(
                        ui,
                        pos2(x, y + 16.),
                        label,
                        15.,
                        if a.hovered() || a.has_focus() {
                            WHITE
                        } else {
                            CYAN
                        },
                        "semibold",
                    );
                    if a.clicked() {
                        ui.data_mut(|d| d.insert_temp(id, !expanded));
                    }
                    y += if compact { 24. } else { 28. };
                }
            }
            y += if compact { 12. } else { 24. };
            let play_text = target.map(|(ep, resume)| play_label(ep, resume));
            let play_width = if let Some(label) = &play_text {
                let w = ui
                    .painter()
                    .layout_no_wrap(label.clone(), font(18., "bold"), WHITE)
                    .size()
                    .x;
                (w + 72.).max(if show { 184. } else { 152. })
            } else {
                184.
            };
            let bh = if compact { 44. } else { 50. };
            if let (Some((ep, _)), Some(label)) = (target, play_text) {
                if pill(ui, boxat(x, y, play_width, bh), &label, PLAY, true) {
                    play = Some(ep.clone());
                }
            } else {
                text(
                    ui,
                    pos2(x, y + bh * 0.5),
                    if self.busy {
                        "Loading episodes…"
                    } else {
                        "No episodes available"
                    },
                    15.,
                    DIM,
                    "semibold",
                );
            }
            let mut dx = x + play_width + 12.;
            if masked.is_none()
                && let Some(clip) = self.people.trailer()
            {
                if pill(ui, boxat(dx, y, 116., bh), "Trailer", PLAY, false) {
                    trailer = Some(clip.clone())
                }
                dx += 128.;
            }
            if matches!(t.kind.as_str(), "movie" | "show") {
                watchlist = LibraryAction::Watchlist.button(
                    ui,
                    boxat(dx, y, 140., bh),
                    &t.key,
                    self.saved.contains(t),
                );
                dx += 152.;
            }
            let (action, action_w) = if season {
                (LibraryAction::Season(t.season), 215.)
            } else if show {
                (LibraryAction::Series, 183.)
            } else {
                (LibraryAction::Watched, 161.)
            };
            let (watched, total) = if season {
                season_progress(t, &self.episodes)
            } else {
                (0, 0)
            };
            let active = if season {
                total > 0 && watched == total
            } else {
                t.watched
            };
            if !season || total > 0 {
                if action.button(ui, boxat(dx, y, action_w, bh), &t.key, active) {
                    let mut item = original.clone();
                    item.watched = active;
                    mark = Some(item);
                }
                dx += action_w + 18.;
            }
            if matches!(t.kind.as_str(), "show" | "movie" | "episode") {
                if x + width - dx >= 136. {
                    edit_lists = pill(ui, boxat(dx, y, 132., bh), "Add to list", FOLDER, false);
                    dx += 146.;
                } else {
                    edit_lists = tool(
                        ui,
                        pos2(dx + 19., y + bh * 0.5),
                        FOLDER,
                        "Add to list",
                        false,
                    );
                    dx += 52.;
                }
            }
            let available = x + width
                - dx
                - if season {
                    (h * 0.54).min(area.width() * 0.27) + 18.
                } else {
                    0.
                };
            if let Some((ep, resume)) = target
                && t.kind != "episode"
                && !editions::protected(ep, self.prefs.spoilers)
                && available > 90.
            {
                play_context(ui, dx, y + (bh - 50.) * 0.5, available, ep, resume);
            }
            y = (y + bh + if compact { 20. } else { 46. }).max(area.bottom() - 18.);
            let content = boxat(x, r.top(), width, r.height());
            let (section, clip_y) = section_geometry(content, y, scrolled);
            ui.set_clip_rect(clip);
            if scrolled {
                let bar_height = if show && section.left() > x {
                    clip_y - r.top()
                } else {
                    62.
                };
                fill(ui, boxat(r.left(), r.top(), r.width(), bar_height), 0, INK);
                fill(ui, boxat(x, r.top() + bar_height - 1., width, 1.), 0, LINE);
                if !show || section.left() == x {
                    lines(
                        ui,
                        pos2(x + 122., r.top() + 18.),
                        &t.name,
                        width - 122.,
                        1,
                        18.,
                        WHITE,
                        "semibold",
                    );
                }
            }
            let back_y = if scrolled && show && section.left() > x {
                section.top()
            } else {
                r.top() + if compact || scrolled { 12. } else { 18. }
            };
            if !scrolled && let Some((ep, _)) = target {
                let full = self.people.versions();
                let versions = if !show && !full.is_empty() {
                    full
                } else {
                    &ep.versions
                };
                changed_version = self.prefs.editions.picker(
                    ui,
                    boxat(x + width - 165., back_y, 165., 40.),
                    server,
                    ep,
                    versions,
                );
            }
            back = pill(
                ui,
                boxat(
                    x,
                    back_y,
                    102.,
                    if compact && !scrolled { 36. } else { 40. },
                ),
                "Back",
                BACK,
                false,
            );
            if show {
                let old_season = self.season;
                let tab_id = ui.id().with((
                    "season-gallery",
                    &server.id,
                    &server.base,
                    &server.token,
                    &t.key,
                ));
                let mut gallery =
                    !season && ui.data(|d| d.get_temp::<bool>(tab_id).unwrap_or_default());
                let previous = (self.people.cast_tab, gallery);
                let controls_x = section_tabs(
                    ui,
                    section,
                    self.people.has_cast(),
                    &mut self.people.cast_tab,
                    !season,
                    &mut gallery,
                );
                if previous != (self.people.cast_tab, gallery) {
                    ui.data_mut(|d| d.insert_temp(tab_id, gallery));
                    if scrolled {
                        ui.scroll_to_rect_animation(
                            boxat(x, y - 12., width, 40.),
                            Some(Align::TOP),
                            style::ScrollAnimation::none(),
                        );
                    }
                }
                if gallery {
                    ui.set_clip_rect(
                        clip.intersect(Rect::from_min_max(pos2(r.left(), clip_y), r.max)),
                    );
                    y += 60.;
                    let seasons = SeasonIndex::request(ui, server, t, self.qa.is_none());
                    y += seasons.draw(
                        ui,
                        art,
                        boxat(x, y, width, 40.),
                        t,
                        &self.episodes,
                        &mut open,
                    );
                } else if self.people.cast_tab {
                    y += self.people.cast(
                        ui,
                        art,
                        server,
                        boxat(x, section.top(), width, 40.),
                        false,
                    );
                } else {
                    let controls = Rect::from_min_max(pos2(controls_x, section.top()), section.max);
                    let jump_area =
                        season_picker(ui, controls, &self.episodes, &mut self.season, season);
                    let jump_to = target
                        .filter(|(ep, resume)| {
                            *resume
                                && !ep.watched
                                && season_jump(ui, jump_area, ep, self.prefs.spoilers)
                        })
                        .map(|(ep, _)| ep);
                    if let Some(ep) = jump_to {
                        self.season = ep.season;
                    }
                    if jump_to.is_none() && self.season != old_season && scrolled {
                        ui.scroll_to_rect_animation(
                            boxat(x, y - 12., width, 40.),
                            Some(Align::TOP),
                            style::ScrollAnimation::none(),
                        );
                    }
                    ui.set_clip_rect(
                        clip.intersect(Rect::from_min_max(pos2(r.left(), clip_y), r.max)),
                    );
                    y += 60.;
                    for e in self.episodes.iter().filter(|e| e.season == self.season) {
                        let row = boxat(x, y, width, 132.);
                        let current = !e.watched && target.is_some_and(|(ep, _)| ep.key == e.key);
                        if jump_to.is_some_and(|ep| e.key == ep.key) {
                            ui.scroll_to_rect(row, Some(Align::Center));
                        }
                        if ui.is_rect_visible(row) {
                            let masked = editions::protected(e, self.prefs.spoilers)
                                .then(|| editions::masked(e));
                            if episode_row(ui, art, masked.as_ref().unwrap_or(e), row, current) {
                                play = Some(e.clone());
                            }
                            if tool(
                                ui,
                                row.right_center() - vec2(87., -5.),
                                INFO,
                                &format!("Open {} details", episode_label(e)),
                                false,
                            ) {
                                open = Some(e.clone());
                            }
                            let b = Rect::from_center_size(
                                row.right_center() - vec2(38., -5.),
                                Vec2::splat(38.),
                            );
                            if LibraryAction::Episode.button(ui, b, &e.key, e.watched) {
                                mark = Some(e.clone())
                            }
                        }
                        y += 139.;
                    }
                }
            } else if masked.is_none() {
                if scrolled {
                    ui.set_clip_rect(
                        clip.intersect(Rect::from_min_max(pos2(r.left(), r.top() + 62.), r.max)),
                    );
                }
                y += self
                    .people
                    .cast(ui, art, server, boxat(x, y, width, 40.), true);
            }
            if t.kind == "movie" {
                let gap = 19.;
                let count = ((width + gap) / if self.prefs.compact { 168. } else { 210. })
                    .round()
                    .max(4.) as usize;
                let cards = related(t, &self.lib.movies, count);
                if !cards.is_empty() {
                    let cw = (width + gap) / count as f32 - gap;
                    text(ui, pos2(x, y + 18.), "More Like This", 26., WHITE, "bold");
                    y += 56.;
                    for (i, candidate) in cards.into_iter().enumerate() {
                        let rect = boxat(x + i as f32 * (cw + gap), y, cw, cw * 1.5);
                        if card(ui, art, rect, candidate, false, ("related", &candidate.key)) {
                            open = Some(candidate.clone())
                        }
                    }
                    y += cw * 1.5 + POSTER_CAPTION;
                }
            }
            ui.set_clip_rect(clip);
            ui.set_min_height(y - top + 32.);
        });
        if changed_version && self.qa.is_none() {
            self.prefs.write();
        }
        if back {
            self.back()
        } else if edit_lists {
            self.edit_lists(original.clone())
        } else if let Some(item) = mark {
            self.toggle_watched(item);
        } else if watchlist {
            self.toggle_watchlist(t.clone());
        } else if let Some(clip) = trailer {
            self.play_trailer(clip);
        } else if let Some(item) = play {
            self.play(item)
        } else if let Some(item) = open {
            self.open(item)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn episode(key: &str, season: u64, episode: u64, watched: bool, offset: f64) -> Title {
        Title {
            key: key.into(),
            kind: "episode".into(),
            show_key: "series".into(),
            season,
            episode,
            watched,
            offset,
            ..Default::default()
        }
    }
    fn choose<'a>(episodes: &'a [Title], ongoing: &[Title]) -> Option<(&'a str, bool)> {
        episode_target("series", episodes, ongoing).map(|(e, resume)| (e.key.as_str(), resume))
    }
    #[test]
    fn hero_identifies_the_actual_episode_and_separates_series_actions() {
        let item = episode("active", 2, 4, false, 23.);
        assert_eq!(play_label(&item, true), "Resume S2 E4");
        assert_eq!(play_label(&item, false), "Play S2 E4");
        assert_eq!(
            play_label(&episode("extra", 0, 3, false, 0.), false),
            "Play Special 3"
        );
        assert_eq!(play_label(&Title::default(), true), "Resume");
        assert_eq!(
            LibraryAction::Series.labels(false).1,
            "Mark all episodes watched"
        );
        assert_eq!(
            LibraryAction::Episode.labels(true).1,
            "Mark episode unwatched"
        );
    }

    #[test]
    fn episode_info_includes_the_plex_air_date_without_repeating_the_year() {
        let t = plex::parse(&serde_json::json!({
            "type":"episode","year":2024,"originallyAvailableAt":"2024-01-03",
            "duration":2_400_000, "tagline":"  A short line. "
        }));
        assert_eq!(title_meta(&t), "Aired 2024-01-03   ·   40 min");
        assert_eq!(t.tagline, "A short line.");
    }

    #[test]
    fn season_directory_returns_only_valid_siblings_and_their_plex_art() {
        let (server, http) = history::tests::mock(vec![
            r#"{"MediaContainer":{"Metadata":[
            {"type":"season","ratingKey":"80","index":0,"title":"Specials"},
            {"type":"season","ratingKey":"102","index":2,"parentRatingKey":"7","thumb":"/library/metadata/102/thumb"},
            {"type":"season","ratingKey":"7","index":0},
            {"type":"season","ratingKey":"101","index":1},
            {"type":"season","ratingKey":"102","index":2},
            {"type":"season","ratingKey":"888","index":2,"parentRatingKey":"8"},
            {"type":"episode","ratingKey":"202","parentRatingKey":"102","index":1},
            {"type":"season","ratingKey":"allLeaves","index":999}
        ]}}"#,
        ]);
        assert!(server.seasons("7/children").is_err());
        let seasons = server.seasons("7").unwrap();
        assert_eq!(
            seasons.iter().map(|t| t.key.as_str()).collect::<Vec<_>>(),
            ["101", "102", "80"]
        );
        assert!(seasons.iter().all(|t| t.show_key == "7"));
        assert_eq!(seasons[1].poster, "/library/metadata/102/thumb");
        let requests = http.join().unwrap();
        assert!(requests[0].starts_with("GET /library/metadata/7/children?"));
    }

    #[test]
    fn season_watched_count_uses_only_its_own_episodes() {
        let season = Title {
            kind: "season".into(),
            key: "95".into(),
            season: 2,
            show_key: "series".into(),
            ..Default::default()
        };
        let mut episodes = [
            episode("1", 2, 1, true, 0.),
            episode("2", 2, 2, false, 12.),
            episode("3", 1, 1, true, 0.),
            episode("4", 2, 3, true, 0.),
            episode("5", 2, 1, true, 0.),
        ];
        episodes[0].season_key = "95".into();
        episodes[3].season_key = "96".into();
        episodes[4].show_key = "other".into();
        assert_eq!(season_progress(&season, &episodes), (1, 2));
        episodes[1].watched = true;
        assert_eq!(season_progress(&season, &episodes), (2, 2));
        assert_eq!(season_progress(&season, &[]), (0, 0));
        assert_eq!(
            LibraryAction::Season(2).labels(true).1,
            "Mark this season unwatched"
        );
        assert_eq!(
            LibraryAction::Season(2).labels(false).1,
            "Mark this season watched"
        );
        assert_eq!(season_name(0), "Specials");
    }

    #[test]
    fn season_tabs_stay_visible_after_scrolling_past_artwork() {
        let body = boxat(42., 93., 856., 507.);
        let y = body.top() + artwork_height(body.height(), true) - 18.;
        let (original, _) = section_geometry(body, y, false);
        assert_eq!(original.left(), body.left());
        assert!(original.top() + 60. + 132. <= body.bottom());
        let (pinned, rows_clip) = section_geometry(body, y - 1000., true);
        assert!(pinned.top() > body.top());
        assert!(pinned.left() > body.left() + 102.);
        assert!(rows_clip > pinned.bottom());
        assert_eq!(pinned.right(), body.right());
        assert!(pinned.width() >= 730.);
    }

    #[test]
    fn fresh_series_and_replay_start_at_episode_one() {
        let mut list = [
            episode("special", 0, 1, false, 0.),
            episode("two", 1, 2, false, 0.),
            episode("one", 1, 1, false, 0.),
        ];
        assert_eq!(choose(&list, &[]), Some(("one", false)));
        for e in &mut list {
            e.watched = true
        }
        assert_eq!(choose(&list, &[]), Some(("one", false)));
        assert_eq!(choose(&[], &[]), None);
    }
    #[test]
    fn resumes_unfinished_before_next_and_crosses_seasons() {
        let mut list = [
            episode("one", 1, 1, true, 0.),
            episode("two", 2, 1, false, 0.),
            episode("three", 2, 2, false, 71.),
        ];
        assert_eq!(choose(&list, &[]), Some(("three", true)));
        list[2].offset = 0.;
        assert_eq!(choose(&list, &[]), Some(("two", true)));
    }
    #[test]
    fn uses_plex_next_up_for_the_same_series_only() {
        let list = [
            episode("one", 1, 1, false, 0.),
            episode("two", 1, 2, false, 0.),
        ];
        let mut elsewhere = list[1].clone();
        elsewhere.show_key = "other series".into();
        assert_eq!(choose(&list, &[elsewhere]), Some(("one", false)));
        assert_eq!(choose(&list, &list[1..]), Some(("two", true)));
    }
    #[test]
    fn continues_after_last_played_instead_of_returning_to_a_gap() {
        let mut list = [
            episode("one", 1, 1, false, 0.),
            episode("two", 1, 2, true, 0.),
            episode("three", 2, 1, false, 0.),
        ];
        assert_eq!(choose(&list, &[]), Some(("three", true)));
        list[0].offset = 60.;
        list[2].offset = 10.;
        list[2].last_viewed = 55;
        assert_eq!(choose(&list, &[]), Some(("three", true)));
        assert_eq!(choose(&list, &list[..1]), Some(("one", true)));
    }
    #[test]
    fn related_titles_match_the_genre_and_exclude_the_source() {
        let make = |k: &str, g: &str| Title {
            key: k.into(),
            name: k.into(),
            genre: g.into(),
            ..Default::default()
        };
        let movies = [
            make("a", "Crime, Thriller"),
            make("b", "Thriller"),
            make("c", "Crime, Thriller"),
            make("d", "Comedy"),
        ];
        let keys = related(&movies[0], &movies, 10)
            .into_iter()
            .map(|t| t.key.as_str())
            .collect::<Vec<_>>();
        assert_eq!(keys, ["c", "b"]);
    }
}
