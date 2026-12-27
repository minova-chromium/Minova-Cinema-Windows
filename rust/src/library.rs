use super::*;
use crate::browse::{POSTER_CAPTION, card, columns, scroll, sub};
use std::collections::BTreeSet;

const LETTERS: &str = "#ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const SORT: [&str; 7] = [
    "Title A–Z",
    "Title Z–A",
    "Recently added",
    "Oldest releases",
    "Newest releases",
    "Highest rated",
    "Shortest first",
];

#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub(super) struct Filters {
    expanded: bool,
    watched: usize,
    rating: usize,
    runtime: usize,
    resolution: usize,
    hdr: usize,
    year: String,
}

const RANGE: [&str; 8] = [
    "HDR type",
    "All HDR",
    "Dolby Vision",
    "HDR10+",
    "HDR10",
    "HLG",
    "HDR",
    "No HDR tag",
];
const SIZE: [&str; 6] = [
    "Resolution",
    "4K or higher",
    "1080p",
    "720p",
    "SD",
    "Unknown",
];
const RUN: [&str; 6] = [
    "Runtime",
    "Under 30m",
    "30–59m",
    "60–89m",
    "90–119m",
    "2h or more",
];
const SCORE: [&str; 6] = [
    "Rating", "6+ / 10", "7+ / 10", "8+ / 10", "9+ / 10", "Unrated",
];
const STATE: [&str; 4] = ["Progress", "Unwatched", "In progress", "Watched"];

fn resolution(t: &Title) -> usize {
    // Cinemascope encodes often have the top and bottom bars removed.
    match (t.original_width, t.original_height) {
        (0, 0) => 5,
        (3600.., _) | (_, 2160..) => 1,
        (1800.., _) | (_, 1080..) => 2,
        (1200.., _) | (_, 720..) => 3,
        _ => 4,
    }
}

impl Filters {
    fn count(&self) -> usize {
        [
            self.watched,
            self.rating,
            self.runtime,
            self.resolution,
            self.hdr,
        ]
        .into_iter()
        .filter(|n| *n > 0)
        .count()
            + usize::from(!self.year.is_empty())
    }

    fn matches(&self, t: &Title, in_progress: bool) -> bool {
        let progress = if t.offset > 0. || in_progress {
            2
        } else if t.watched {
            3
        } else {
            1
        };
        if self.watched != 0 && self.watched != progress {
            return false;
        }
        if self.rating != 0
            && (if self.rating == 5 {
                t.rating > 0.
            } else {
                t.rating < 5. + self.rating as f64
            })
        {
            return false;
        }
        if self.runtime != 0
            && (t.duration <= 0. || (t.duration / 1800.).min(4.) as usize + 1 != self.runtime)
        {
            return false;
        }
        if self.resolution != 0 && self.resolution != resolution(t) {
            return false;
        }
        if !self.year.is_empty() {
            let matched = if let Some(decade) = self.year.strip_suffix('s') {
                decade.parse::<u64>().ok() == Some(t.year / 10 * 10)
            } else {
                self.year.parse::<u64>().ok() == Some(t.year)
            };
            if !matched {
                return false;
            }
        }
        match self.hdr {
            0 => true,
            1 => !t.hdr.is_empty(),
            7 => t.hdr.is_empty(),
            i => RANGE.get(i).is_some_and(|s| *s == t.hdr),
        }
    }

    fn controls(&mut self, ui: &mut Ui, r: Rect, items: &[&Title]) {
        let years = items
            .iter()
            .map(|t| t.year)
            .filter(|n| *n > 0)
            .collect::<BTreeSet<_>>();
        let has_size = items.iter().any(|t| resolution(t) != 5) || self.resolution != 0;
        let has_hdr = items.iter().any(|t| !t.hdr.is_empty()) || self.hdr != 0;
        let n = 4. + has_size as u8 as f32 + has_hdr as u8 as f32;
        let w = ((r.width() - 45. + 9.) / n - 9.).min(225.);
        let mut x = r.left();
        let mut slot = || {
            let b = boxat(x, r.top(), w, 40.);
            x += w + 9.;
            b
        };
        let year = if self.year.is_empty() {
            "Year"
        } else {
            self.year.as_str()
        }
        .to_owned();
        select_menu(ui, slot(), "year", &year, |ui| {
            ui.selectable_value(&mut self.year, String::new(), "Any year");
            let decades = years.iter().map(|y| y / 10 * 10).collect::<BTreeSet<_>>();
            for d in decades.iter().rev() {
                ui.selectable_value(&mut self.year, format!("{d}s"), format!("{d}s"));
            }
            ui.separator();
            for y in years.iter().rev() {
                ui.selectable_value(&mut self.year, y.to_string(), y.to_string());
            }
        });
        let mut select = |idx: &mut usize, labels: &[&str], all: &str| {
            select_menu(ui, slot(), labels[0], labels[*idx], |ui| {
                ui.selectable_value(idx, 0, all);
                for (i, s) in labels.iter().enumerate().skip(1) {
                    ui.selectable_value(idx, i, *s);
                }
            });
        };
        select(&mut self.watched, &STATE, "All progress");
        select(&mut self.rating, &SCORE, "All ratings");
        select(&mut self.runtime, &RUN, "Any runtime");
        if has_size {
            select(&mut self.resolution, &SIZE, "Any resolution");
        }
        if has_hdr {
            select(&mut self.hdr, &RANGE, "All formats");
        }
        if tool(
            ui,
            pos2(x + 17., r.center().y),
            CLOSE,
            "Clear advanced filters",
            false,
        ) {
            *self = Self {
                expanded: true,
                ..Default::default()
            };
        }
    }
}

fn surprise<'a>(items: &[&'a Title]) -> Option<&'a Title> {
    let mut bytes = [0; 8];
    getrandom::getrandom(&mut bytes).ok()?;
    let i = u64::from_ne_bytes(bytes).checked_rem(items.len() as u64)?;
    items.get(i as usize).copied()
}

// Keep display text unchanged. NFKD covers decomposed accents, ligatures
// and full-width numerals. Some Latin letters have no decomposition.
fn fold(s: &str) -> String {
    fold_text(s, false)
}

fn fold_text(s: &str, compact: bool) -> String {
    let mut out = String::with_capacity(s.len());
    let mut push = |c: char| match c {
        '\u{0300}'..='\u{036f}' | '\'' | '’' | '‘' | '.' => {}
        'ß' => out.push_str("ss"),
        'æ' => out.push_str("ae"),
        'œ' => out.push_str("oe"),
        'ø' => out.push('o'),
        'ł' => out.push('l'),
        'ð' | 'đ' => out.push('d'),
        'ı' => out.push('i'),
        'þ' => out.push_str("th"),
        c if c.is_alphanumeric() => out.push(c),
        _ if compact && !c.is_whitespace() => {}
        _ if !out.is_empty() && !out.ends_with(' ') => out.push(' '),
        _ => {}
    };
    if s.is_ascii() {
        s.bytes().for_each(|c| push(c.to_ascii_lowercase() as char));
    } else {
        icu_normalizer::DecomposingNormalizer::new_nfkd()
            .normalize_iter(s.chars())
            .flat_map(char::to_lowercase)
            .for_each(push);
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

// Ignore leading English articles for ordering, keeping Plex's display name intact.
fn sort_name(name: &str) -> &str {
    let trim = |c: char| !c.is_alphanumeric();
    let name = name.trim_start_matches(trim);
    if let Some((article, rest)) = name.split_once(char::is_whitespace)
        && ["the", "an", "a"]
            .iter()
            .any(|a| article.eq_ignore_ascii_case(a))
    {
        return rest.trim_start_matches(trim);
    }
    name
}

pub(super) fn sort_key(name: &str) -> (usize, String) {
    (letter(name), fold(sort_name(name)))
}

fn letter(name: &str) -> usize {
    let name = sort_name(name);
    let first = name.chars().next();
    let initial = match first {
        Some(c) if c.is_ascii() => Some(c as u8),
        Some(c) => fold(c.encode_utf8(&mut [0; 4])).bytes().next(),
        None => None,
    };
    match initial.map(|c| c.to_ascii_uppercase()) {
        Some(c @ b'A'..=b'Z') => usize::from(c - b'A') + 1,
        _ => 0,
    }
}

fn letter_positions(items: &[&Title]) -> [Option<usize>; 27] {
    let mut positions = [None; 27];
    for (i, title) in items.iter().enumerate() {
        positions[letter(&title.name)].get_or_insert(i);
    }
    positions
}

fn alphabet(ui: &Ui, r: Rect, items: &[&Title], active: usize) -> Option<usize> {
    let positions = letter_positions(items);
    let mut jump = None;
    let step = r.width() / 27.;
    fill(ui, r, 12, Color32::from_rgba_unmultiplied(15, 25, 38, 200));
    for (i, c) in LETTERS.chars().enumerate() {
        let p = pos2(r.left() + step * (i as f32 + 0.5), r.center().y);
        let b = Rect::from_center_size(p, vec2((step - 2.).min(54.), 31.));
        let color = if let Some(index) = positions[i] {
            let a = hit(
                ui,
                Rect::from_center_size(p, vec2(step, 34.)),
                ("library-index", i),
            );
            if a.clicked() {
                jump = Some(index);
            }
            if active == i {
                fill(ui, b, 9, Color32::from_rgb(7, 53, 61));
                CYAN
            } else if a.hovered() || a.has_focus() {
                fill(ui, b, 9, RAISED);
                WHITE
            } else {
                DIM
            }
        } else {
            Color32::from_rgb(64, 80, 95)
        };
        center(ui, p, &c.to_string(), 14., color, "bold");
    }
    if ui.memory(|m| m.any_popup_open() || m.top_modal_layer().is_some()) {
        return jump;
    }
    if let Some(key) = ui.input(|input| {
        if input.modifiers.command || input.modifiers.alt {
            return None;
        }
        input
            .events
            .iter()
            .find_map(|e| match e {
                Event::Text(s) if s.chars().count() == 1 => Some(s.clone()),
                _ => None,
            })
            .or_else(|| {
                input.events.iter().find_map(|e| match e {
                    Event::Key {
                        key,
                        pressed: true,
                        repeat: false,
                        ..
                    } if key.name().len() == 1 => Some(key.name().to_ascii_lowercase()),
                    _ => None,
                })
            })
    }) {
        jump = match fold(&key).chars().next() {
            Some(digit) if digit.is_ascii_digit() => items
                .iter()
                .position(|t| fold(sort_name(&t.name)).starts_with(digit)),
            Some(_) => positions[letter(&key)],
            None if key == "#" => positions[0],
            None => None,
        };
    }
    if !items.is_empty() {
        if ui.input(|i| i.key_pressed(Key::Home)) {
            return Some(0);
        }
        if ui.input(|i| i.key_pressed(Key::End)) {
            return Some(items.len() - 1);
        }
    }
    jump
}

pub(super) fn select_menu(
    ui: &mut Ui,
    r: Rect,
    id: &str,
    label: &str,
    options: impl FnOnce(&mut Ui),
) {
    let mut c = sub(ui, r.expand(2.));
    c.spacing_mut().interact_size.y = 40.;
    c.spacing_mut().button_padding = vec2(15., 9.);
    c.spacing_mut().icon_width = 16.;
    c.visuals_mut().window_fill = PANEL;
    c.visuals_mut().window_corner_radius = CornerRadius::same(13);
    let widgets = &mut c.visuals_mut().widgets;
    for style in [
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.open,
        &mut widgets.active,
    ] {
        style.corner_radius = CornerRadius::same(11);
        style.bg_stroke = Stroke::new(1_f32, LINE);
        style.weak_bg_fill = RAISED;
    }
    widgets.inactive.weak_bg_fill = Color32::from_rgb(16, 26, 39);
    ComboBox::from_id_salt(id)
        .width(r.width())
        .height(288.)
        .truncate()
        .icon(|ui, r, _, open, _| {
            glyph(
                ui,
                r.center(),
                if open { "\u{e70e}" } else { "\u{e70d}" },
                12.,
                CYAN,
            );
        })
        .selected_text(RichText::new(label).font(font(15., "semibold")))
        .show_ui(&mut c, |ui| {
            ui.spacing_mut().interact_size.y = 31.;
            ui.spacing_mut().button_padding = vec2(8., 4.);
            ui.style_mut().override_font_id = Some(font(15., "body"));
            options(ui);
        });
}

fn search_field(ui: &mut Ui, bounds: Rect, query: &mut String, focus: bool) {
    fill(ui, bounds, 15, Color32::from_rgb(15, 25, 38));
    glyph(ui, bounds.left_center() + vec2(26., 0.), SEARCH, 19., DIM);
    let input = ui.put(
        boxat(
            bounds.left() + 46.,
            bounds.top(),
            bounds.width() - 98.,
            bounds.height(),
        ),
        TextEdit::singleline(query)
            .id_salt("library-search")
            .font(font(18., "body"))
            .char_limit(128)
            .hint_text("Search titles, episodes, cast, genres or plots")
            .vertical_align(Align::Center)
            .frame(false),
    );
    if focus {
        input.request_focus();
    }
    if !query.is_empty()
        && tool(
            ui,
            bounds.right_center() - vec2(27., 0.),
            CLOSE,
            "Clear search",
            false,
        )
    {
        query.clear();
        input.request_focus();
    }
    border(ui, bounds, 15, if input.has_focus() { CYAN } else { LINE });
}

fn search_matches(item: &Title, tokens: &[&str]) -> bool {
    if tokens.is_empty() {
        return true;
    }
    let name = fold(&item.name);
    let mut genres = None;
    let mut compact = None;
    let mut plot = None;
    let joined = item
        .name
        .chars()
        .any(|c| !c.is_alphanumeric() && !c.is_whitespace());
    tokens.iter().all(|word| {
        name.contains(word)
            || genres
                .get_or_insert_with(|| fold(&item.genre))
                .contains(word)
            || (joined
                && compact
                    .get_or_insert_with(|| fold_text(&item.name, true))
                    .contains(word))
            || plot
                .get_or_insert_with(|| {
                    fold(&format!(
                        "{} {} {} {}",
                        item.tagline,
                        item.summary,
                        item.extra,
                        item.cast.join(" ")
                    ))
                })
                .contains(word)
    })
}

type EpisodeResults = (String, plex::Result<Vec<Title>>);

// Keep only the indices for the current text. In particular, don't normalize
// and search every plot in the library again on every animation frame.
#[derive(Default)]
pub(super) struct EpisodeSearch {
    scope: String,
    query: String,
    sizes: (usize, usize),
    local: Vec<usize>,
    episodes: Vec<Title>,
    due: Option<Instant>,
    pending: Option<mpsc::Receiver<EpisodeResults>>,
    failed: bool,
}

fn local_matches(lib: &Library, query: &str) -> Vec<usize> {
    let tokens = query.split_whitespace().collect::<Vec<_>>();
    let mut matches: Vec<_> = lib
        .movies
        .iter()
        .chain(&lib.shows)
        .enumerate()
        .filter(|(_, t)| search_matches(t, &tokens))
        .collect();
    if query.is_empty() {
        matches.sort_by_key(|(_, t)| std::cmp::Reverse(t.added));
    } else {
        matches.sort_by_cached_key(|(_, t)| {
            let name = fold(&t.name);
            (
                name != query,
                !sort_name(&name).starts_with(query),
                !name.contains(query),
                name,
            )
        });
    }
    matches.into_iter().map(|(i, _)| i).collect()
}

impl EpisodeSearch {
    fn accept(&mut self, query: String, result: plex::Result<Vec<Title>>) {
        if self.query != query {
            return;
        }
        self.failed = result.is_err();
        self.episodes = result.unwrap_or_default();
        self.due = None;
    }

    fn update(&mut self, ctx: &Context, server: Option<&Server>, lib: &Library, raw: &str) {
        let scope = server
            .map(|s| offline::digest(&[&s.base, &s.token, &s.id]))
            .unwrap_or_default();
        if scope != self.scope {
            *self = Self {
                scope,
                ..Default::default()
            };
        }
        let query = raw.trim();
        let sizes = (lib.movies.len(), lib.shows.len());
        if query != self.query || sizes != self.sizes {
            let normalized = fold(query);
            self.local = local_matches(lib, &normalized);
            self.sizes = sizes;
            self.query = query.into();
            self.episodes.clear();
            self.failed = false;
            self.due = (server.is_some() && normalized.chars().count() >= 2)
                .then(|| Instant::now() + Duration::from_millis(320));
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok((query, result)) => {
                    self.pending = None;
                    self.accept(query, result);
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.failed = self.due.is_none();
                }
                Err(mpsc::TryRecvError::Empty) => return,
            }
        }
        // Only one request per server at a time, even while typing rapidly.
        if let (Some(due), Some(server)) = (self.due, server) {
            if due > Instant::now() {
                ctx.request_repaint_after(due.saturating_duration_since(Instant::now()));
                return;
            }
            self.due = None;
            let (tx, rx) = mpsc::channel();
            self.pending = Some(rx);
            let server = server.clone();
            let query = self.query.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let result = server.search_episodes(&query);
                if tx.send((query, result)).is_ok() {
                    ctx.request_repaint();
                }
            });
        }
    }

    fn matches<'a>(&'a self, lib: &'a Library) -> Vec<&'a Title> {
        let mut items: Vec<_> = self
            .local
            .iter()
            .map(|&i| {
                if i < lib.movies.len() {
                    &lib.movies[i]
                } else {
                    &lib.shows[i - lib.movies.len()]
                }
            })
            .collect();
        let normalized = fold(&self.query);
        let tokens = normalized.split_whitespace().collect::<Vec<_>>();
        let mut seen = std::collections::HashSet::new();
        // Prefer live progress on the active episode over a cached search hit.
        for t in lib.ongoing.iter().filter(|t| t.kind == "episode") {
            if (search_matches(t, &tokens) || self.episodes.iter().any(|e| e.key == t.key))
                && seen.insert(&t.key)
            {
                items.push(t);
            }
        }
        for t in &self.episodes {
            if seen.insert(&t.key) {
                items.push(t);
            }
        }
        // Keep the poster section stable while Plex fills in the stills below.
        // Only rank the new episodes, since the local titles are already sorted.
        if !normalized.is_empty() && !seen.is_empty() {
            items[self.local.len()..].sort_by_cached_key(|t| {
                let name = fold(&t.name);
                (name != normalized, !name.contains(&normalized))
            });
        }
        items
    }
}

impl Preview {
    pub(super) fn grid(&mut self, ui: &mut Ui, r: Rect, pad: f32) {
        let search = self.tab == Tab::Search;
        let title = match self.tab {
            Tab::Movies => "Movies",
            Tab::Series => "Series",
            _ => "Search",
        };
        let x = r.left() + pad;
        let right = r.right() - pad;
        let width = right - x;
        let y = r.top().max(36.) + 36.;
        let compact = self.prefs.compact;
        let advanced = &mut self.lists.filters[usize::from(self.tab == Tab::Series)];
        let mut extra_space = 0.;
        let editing_search = search && self.focus_search;
        let Some(art) = self.art.as_mut() else { return };
        let mut items: Vec<_> = match self.tab {
            Tab::Movies => self.lib.movies.iter().collect(),
            Tab::Series => self.lib.shows.iter().collect(),
            _ => Vec::new(),
        };

        // A stable library backdrop on Movies and Series only. Search
        // stays neutral, even when the most recent addition has artwork.
        let backdrop = boxat(
            r.left() + r.width() * 0.19,
            r.top(),
            r.width() * 0.81,
            y + 100. - r.top(),
        );
        if !search
            && let Some(t) = items
                .iter()
                .filter(|t| !t.wide.is_empty())
                .max_by_key(|t| t.added)
            && let Some(tex) = art.get(&t.wide, 1280)
        {
            picture(ui, backdrop, &tex, 0);
            fill(ui, backdrop, 0, Color32::from_black_alpha(112));
            fade(ui, backdrop, INK, CLEAR, true);
            fade(ui, backdrop, CLEAR, INK, false);
        }
        let heading_x = if search {
            x
        } else {
            if action(ui, boxat(x, y - 20., 111., 40.), "Browse", BACK, false) {
                self.grid_mode = false;
                self.genre.clear();
                *advanced = Filters::default();
                self.sort = 0;
                ui.data_mut(|d| d.insert_temp(Id::new(("reset-grid", title)), true));
                ui.ctx().request_repaint();
                return;
            }
            x + 131.
        };
        let heading = text(ui, pos2(heading_x, y), title, 35., WHITE, "bold");
        if search {
            let field = boxat(x + 154., y - 25., width - 154., 50.);
            search_field(
                ui,
                field,
                &mut self.query,
                std::mem::take(&mut self.focus_search),
            );
            self.episode_search
                .update(ui.ctx(), self.server.as_ref(), &self.lib, &self.query);
            items = self.episode_search.matches(&self.lib);
            let query = self.query.trim();
            let fetching = query.chars().count() >= 2
                && (self.episode_search.pending.is_some() || self.episode_search.due.is_some());
            let mut left = x;
            for (i, (kind, label)) in [
                ("", "All"),
                ("movie", "Movies"),
                ("show", "Series"),
                ("episode", "Episodes"),
            ]
            .into_iter()
            .enumerate()
            {
                let count = items
                    .iter()
                    .filter(|t| kind.is_empty() || t.kind == kind)
                    .count();
                let label = if query.is_empty() {
                    label.to_owned()
                } else {
                    format!("{label}  {count}")
                };
                let size = ui
                    .painter()
                    .layout_no_wrap(label.clone(), font(14., "semibold"), WHITE)
                    .size()
                    .x
                    + 32.;
                let b = boxat(left, y + 38., size, 33.);
                let a = hit(ui, b, ("search-scope", i));
                if a.clicked() {
                    self.genre = kind.into();
                }
                let active = self.genre == kind;
                fill(
                    ui,
                    b,
                    16,
                    if active {
                        CYAN
                    } else if a.hovered() || a.has_focus() {
                        RAISED
                    } else {
                        PANEL
                    },
                );
                center(
                    ui,
                    b.center(),
                    &label,
                    14.,
                    if active { INK } else { WHITE },
                    "semibold",
                );
                left += size + 8.;
            }
            items.retain(|t| self.genre.is_empty() || self.genre == t.kind);
            let episodes = self.genre == "episode";
            let include_episodes = episodes || self.genre.is_empty();
            let label = if episodes && query.chars().count() < 2 {
                "Type 2 letters to search Plex"
            } else if query.is_empty() {
                "Recently added"
            } else if include_episodes && fetching {
                "Searching episodes…"
            } else if include_episodes && self.episode_search.failed {
                "Episode search unavailable"
            } else {
                ""
            };
            ui.painter().text(
                pos2(right, y + 54.),
                Align2::RIGHT_CENTER,
                label,
                font(15., "semibold"),
                DIM,
            );
            if items.is_empty()
                && include_episodes
                && (fetching || episodes && query.chars().count() < 2)
            {
                center(
                    ui,
                    pos2(r.center().x, y + 146.),
                    if fetching {
                        "Finding episodes on Plex…"
                    } else {
                        "Search for an episode by title"
                    },
                    22.,
                    WHITE,
                    "semibold",
                );
                return;
            }
        } else {
            let count = advanced.count();
            let label = if count == 0 {
                "Filters".to_string()
            } else {
                format!("Filters  {count}")
            };
            if action(
                ui,
                boxat(right - 497., y - 20., 116., 40.),
                &label,
                "\u{e71c}",
                count > 0 || advanced.expanded,
            ) {
                advanced.expanded = !advanced.expanded;
            }
            if advanced.expanded {
                extra_space = 53.;
                advanced.controls(ui, boxat(x, y + 34., width, 40.), &items);
            }
            let genres: BTreeSet<_> = items
                .iter()
                .flat_map(|t| t.genre.split(", "))
                .filter(|g| !g.is_empty())
                .collect();
            let label = if self.genre.is_empty() {
                "All genres".to_owned()
            } else {
                self.genre.clone()
            };
            select_menu(
                ui,
                boxat(right - 369., y - 19., 178., 42.),
                "genres",
                &label,
                |ui| {
                    ui.selectable_value(&mut self.genre, String::new(), "All genres");
                    for g in genres {
                        ui.selectable_value(&mut self.genre, g.to_owned(), g);
                    }
                },
            );
            self.sort = self.sort.min(SORT.len() - 1);
            select_menu(
                ui,
                boxat(right - 177., y - 19., 177., 42.),
                "sort",
                SORT[self.sort],
                |ui| {
                    for (i, label) in SORT.iter().enumerate() {
                        ui.selectable_value(&mut self.sort, i, *label);
                    }
                },
            );
            if !self.genre.is_empty() {
                items.retain(|t| t.genre.split(", ").any(|g| g == self.genre));
            }
            if advanced.count() > 0 {
                let active: std::collections::HashSet<_> = self
                    .lib
                    .ongoing
                    .iter()
                    .flat_map(|t| [t.key.as_str(), t.show_key.as_str()])
                    .filter(|s| !s.is_empty())
                    .collect();
                items.retain(|t| advanced.matches(t, active.contains(t.key.as_str())));
            }
            if self.sort == 2 {
                items.sort_by_key(|t| std::cmp::Reverse(t.added));
            } else if self.sort == 3 {
                items.sort_by_key(|t| (t.release_date == 0, t.release_date));
            } else if self.sort == 4 {
                items.sort_by_key(|t| std::cmp::Reverse((t.release_date, t.added)));
            } else if self.sort == 5 {
                items.sort_by(|a, b| b.rating.total_cmp(&a.rating));
            } else if self.sort == 6 {
                items.sort_by(|a, b| {
                    (a.duration <= 0.)
                        .cmp(&(b.duration <= 0.))
                        .then(a.duration.total_cmp(&b.duration))
                });
            } else {
                // Plex library lists arrive sorted by sort_key.
                if self.sort == 1 {
                    items.reverse();
                }
            }
            let room = right - 509. - heading.right();
            let surprise_clicked = if room >= 268. {
                action(
                    ui,
                    boxat(right - 655., y - 20., 146., 40.),
                    "Surprise me",
                    "\u{e8b1}",
                    false,
                )
            } else {
                tool(ui, pos2(right - 528., y), "\u{e8b1}", "Surprise me", false)
            };
            if surprise_clicked {
                if let Some(t) = surprise(&items) {
                    self.open(t.clone());
                } else {
                    self.notice = "No matching titles. Try clearing filters.".into();
                }
                return;
            }
            if room > 146. {
                text(
                    ui,
                    pos2(heading.right() + 16., y + 7.),
                    &format!(
                        "{} {}",
                        items.len(),
                        if items.len() == 1 { "title" } else { "titles" }
                    ),
                    15.,
                    DIM,
                    "semibold",
                );
            }
        }

        let indexed = !search && self.sort <= 1;
        // Only a filter change or a deliberate View All starts over. A trip
        // to Settings or Search must not invalidate an unchanged library.
        let filters = Id::new((
            &self.genre,
            self.sort,
            search.then_some(&self.query),
            (!search).then_some(&*advanced),
        ));
        let reset = ui.data_mut(|d| {
            let key = Id::new(("grid-filters", title));
            let changed = d.get_temp::<Id>(key).is_some_and(|old| old != filters);
            d.insert_temp(key, filters);
            d.remove_temp::<bool>(Id::new(("reset-grid", title)))
                .unwrap_or_default()
                || changed
        });
        let mut options = GridOptions {
            compact,
            spoilers: self.prefs.spoilers,
            reset,
            editing_search,
            episodes_at: search.then(|| items.partition_point(|t| t.kind != "episode")),
            ..Default::default()
        };
        if indexed {
            let active_id = Id::new(("active-grid-letter", title));
            let active = ui.data(|d| d.get_temp::<usize>(active_id)).unwrap_or(0);
            options.jump = alphabet(
                ui,
                boxat(x, y + extra_space + 35., width, 38.),
                &items,
                active,
            );
            options.active_id = Some(active_id);
            options.split = self.prefs.split_letters;
        }
        let sy = y + extra_space + if indexed || search { 86. } else { 48. };
        let bounds = boxat(x, sy, width, r.bottom() - sy);
        if !search && items.is_empty() && (!self.genre.is_empty() || advanced.count() > 0) {
            let c = bounds.center();
            center(
                ui,
                c - vec2(0., 36.),
                "No titles match these filters",
                23.,
                WHITE,
                "bold",
            );
            if action(
                ui,
                Rect::from_center_size(c + vec2(0., 20.), vec2(165., 42.)),
                "Clear filters",
                RELOAD,
                false,
            ) {
                self.genre.clear();
                *advanced = Filters::default();
                self.sort = 0;
            }
            return;
        }
        if let Some(t) = draw_grid(ui, art, &items, bounds, title, options) {
            self.open(t)
        }
    }
}

#[derive(Default)]
struct GridOptions {
    compact: bool,
    spoilers: bool,
    reset: bool,
    editing_search: bool,
    split: bool,
    active_id: Option<Id>,
    jump: Option<usize>,
    episodes_at: Option<usize>,
}

// Saved lists provide their own heading and sort order.
pub(super) fn poster_grid(
    ui: &mut Ui,
    art: &mut art::Art,
    items: &[&Title],
    r: Rect,
    id: &str,
    compact: bool,
    spoilers: bool,
) -> Option<Title> {
    draw_grid(
        ui,
        art,
        items,
        r,
        id,
        GridOptions {
            compact,
            spoilers,
            ..Default::default()
        },
    )
}

const GROUP_HEIGHT: f32 = 40.;
const INSET: f32 = 7.;

struct Group {
    range: std::ops::Range<usize>,
    y: f32,
    size: CardSize,
}

#[derive(Clone, Copy)]
struct CardSize {
    cols: usize,
    cw: f32,
    ch: f32,
    stride: f32,
    heading: f32,
    episodes: bool,
}

struct PosterLayout {
    groups: Vec<Group>,
    height: f32,
}

impl CardSize {
    fn new(width: f32, available_height: f32, opts: &GridOptions, episodes: bool) -> Self {
        let target = match (episodes, opts.compact) {
            (true, false) => 295.,
            (true, true) => 236.,
            (false, false) => 176.,
            (false, true) => 140.,
        };
        let (mut cols, mut cw) = columns(width, target);
        let ratio = if episodes { 9. / 16. } else { 1.5 };
        let heading = if opts.split || episodes && opts.episodes_at != Some(0) {
            GROUP_HEIGHT
        } else {
            0.
        };
        // Add a column on short, wide windows if the focused poster, title
        // and metadata would otherwise overflow the available viewport.
        let max_width =
            ((available_height - heading - POSTER_CAPTION - INSET * 2.) / ratio).max(128.);
        if cw > max_width {
            cols = ((width + 18.) / (max_width + 18.)).ceil() as usize;
            cw = (width + 18.) / cols as f32 - 18.;
        }
        let gap = if opts.compact || available_height < 440. {
            14.
        } else {
            22.
        };
        let ch = cw * ratio;
        Self {
            cols,
            cw,
            ch,
            stride: ch + POSTER_CAPTION + gap,
            heading,
            episodes,
        }
    }
}

impl PosterLayout {
    fn new(items: &[&Title], width: f32, available_height: f32, opts: &GridOptions) -> Self {
        let posters = CardSize::new(width, available_height, opts, false);
        let mut groups = Vec::new();
        let mut y = 0.;
        let mut start = 0;
        while start < items.len() {
            let size = if opts.episodes_at == Some(start) {
                CardSize::new(width, available_height, opts, true)
            } else {
                posters
            };
            let end = if opts.split {
                let bucket = letter(&items[start].name);
                start + items[start..].partition_point(|t| letter(&t.name) == bucket)
            } else {
                opts.episodes_at
                    .filter(|&i| i > start)
                    .unwrap_or(items.len())
            };
            groups.push(Group {
                range: start..end,
                y,
                size,
            });
            y += size.heading + (end - start).div_ceil(size.cols) as f32 * size.stride;
            start = end;
        }
        Self {
            groups,
            height: y + INSET,
        }
    }

    fn offset(&self, index: usize) -> f32 {
        let Some(g) = self.groups.iter().find(|g| g.range.contains(&index)) else {
            return 0.;
        };
        let row = (index - g.range.start) / g.size.cols;
        if row == 0 {
            g.y
        } else {
            g.y + g.size.heading + row as f32 * g.size.stride
        }
    }
}

fn group_title(ui: &Ui, r: Rect, first: &Title, count: usize) {
    let c = LETTERS.as_bytes()[letter(&first.name)] as char;
    let y = r.center().y;
    text(ui, pos2(r.left(), y), &c.to_string(), 22., CYAN, "bold");
    let end = text(
        ui,
        pos2(r.left() + 29., y + 2.),
        &format!("{} {}", count, if count == 1 { "title" } else { "titles" }),
        13.,
        DIM,
        "semibold",
    )
    .right()
        + 15.;
    ui.painter()
        .hline(end..=r.right(), y + 2., Stroke::new(1_f32, LINE));
}

// Keep a title anchor instead of a raw pixel offset so a density or
// grouping change in Settings can still bring the same title back.
#[derive(Clone, Default)]
struct GridAnchor {
    pass: u64,
    key: String,
    bucket: usize,
    y: f32,
    focused: bool,
}

fn draw_grid(
    ui: &mut Ui,
    art: &mut art::Art,
    items: &[&Title],
    r: Rect,
    id: &str,
    options: GridOptions,
) -> Option<Title> {
    let layout = PosterLayout::new(items, r.width(), r.height(), &options);
    let mut inner = sub(ui, r.expand2(vec2(22., 0.)));
    let mut area = scroll(("poster-grid", id, options.split, options.compact));
    let pass = ui.ctx().cumulative_pass_nr();
    let restore_id = Id::new(("poster-grid-return", id));
    let previous = ui.data_mut(|d| d.remove_temp::<GridAnchor>(restore_id));
    let restored = previous
        .as_ref()
        .filter(|a| !options.reset && options.jump.is_none() && pass > a.pass + 1)
        .and_then(|a| items.iter().position(|t| t.key == a.key).map(|i| (i, a)));
    let mut target = options.jump;
    if let Some(index) = options.jump {
        area = area.vertical_scroll_offset(
            layout
                .offset(index)
                .min((layout.height - r.height()).max(0.)),
        );
    } else if let Some((index, anchor)) = restored {
        let mut y = anchor.y;
        if anchor.focused && !options.editing_search {
            target = Some(index);
            if let Some(g) = layout.groups.iter().find(|g| g.range.contains(&index)) {
                let overhead = if index - g.range.start < g.size.cols {
                    g.size.heading
                } else {
                    0.
                };
                let required = overhead + g.size.ch + POSTER_CAPTION + INSET * 2.;
                y = y.clamp(0., (r.height() - required).max(0.));
            }
        }
        let offset = layout.offset(index) - y;
        area = area.vertical_scroll_offset(offset.clamp(0., (layout.height - r.height()).max(0.)));
    } else if options.reset {
        area = area.vertical_scroll_offset(0.);
    }
    let mut selected = None;
    area.show_viewport(&mut inner, |ui, viewport| {
        ui.set_min_width(ui.available_width());
        ui.set_min_height(layout.height);
        let top = ui.max_rect().top();
        if items.is_empty() {
            center(
                ui,
                pos2(r.center().x, top + 60.),
                "No matching titles",
                23.,
                WHITE,
                "bold",
            );
            center(
                ui,
                pos2(r.center().x, top + 97.),
                "Try a different search or filter.",
                16.,
                DIM,
                "body",
            );
            return;
        }
        let mut anchor: Option<GridAnchor> = None;
        for g in &layout.groups {
            if g.y > viewport.bottom() {
                break;
            }
            let size = g.size;
            if size.heading > 0. && g.y + size.heading >= viewport.top() {
                let heading = boxat(r.left(), top + g.y, r.width(), size.heading);
                if size.episodes {
                    text(ui, heading.left_center(), "Episodes", 22., WHITE, "bold");
                } else {
                    group_title(ui, heading, items[g.range.start], g.range.len());
                }
            }
            // Only lay out poster rows that intersect the viewport.
            let origin = g.y + size.heading;
            let row = ((viewport.top() - origin) / size.stride).floor().max(0.) as usize;
            let first = g.range.start + row * size.cols;
            let rows = (viewport.height() / size.stride).ceil() as usize + 1;
            let end = g.range.end.min(first + rows * size.cols);
            if first >= end {
                continue;
            }
            for (relative, t) in items[first..end].iter().enumerate() {
                let i = relative + first;
                let local = i - g.range.start;
                let b = boxat(
                    r.left() + (local % size.cols) as f32 * (size.cw + 18.),
                    top + origin + INSET + (local / size.cols) as f32 * size.stride,
                    size.cw,
                    size.ch,
                );
                let key = ("library", id, &t.key);
                let focus = ui.id().with(key);
                if target == Some(i) {
                    // browse::card uses this same id for its focus ring and Enter action.
                    ui.memory_mut(|m| m.request_focus(focus));
                }
                // Use the caption-below layout on both posters and stills.
                let hidden = editions::protected(t, options.spoilers).then(|| editions::masked(t));
                let clicked = card(ui, art, b, hidden.as_ref().unwrap_or(t), false, key);
                if clicked {
                    selected = Some((*t).clone());
                }
                let (focused, was_focused) =
                    ui.memory(|m| (m.has_focus(focus), m.had_focus_last_frame(focus)));
                if target.is_none() && focused && !was_focused {
                    // Show the caption too when tabbing into a partially visible row.
                    let mut full = b.expand(INSET);
                    full.max.y += POSTER_CAPTION;
                    if !r.contains_rect(full) {
                        ui.scroll_to_rect(full, None);
                    }
                }
                // A pointer press on the header clears egui focus before
                // the tab changes. Keep the last focused poster while visible.
                let remembered = previous.as_ref().is_some_and(|a| {
                    a.focused && a.key == t.key && !options.reset && !options.editing_search
                });
                if b.intersects(r)
                    && (anchor.is_none()
                        || clicked
                        || focused
                        || (remembered && anchor.as_ref().is_some_and(|a| !a.focused)))
                {
                    anchor = Some(GridAnchor {
                        pass,
                        key: t.key.clone(),
                        bucket: letter(&t.name),
                        y: layout.offset(i) - viewport.top(),
                        focused: clicked || focused || remembered,
                    });
                }
            }
        }
        if let Some(anchor) = anchor {
            if let Some(key) = options.active_id {
                let current = anchor.bucket;
                if ui.data(|d| d.get_temp::<usize>(key)) != Some(current) {
                    ui.data_mut(|d| d.insert_temp(key, current));
                    ui.ctx().request_repaint();
                }
            }
            ui.data_mut(|d| d.insert_temp(restore_id, anchor));
        }
    });
    selected
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn advanced_filters_combine_without_misclassifying_crop_or_dynamic_range() {
        let t = Title {
            original_width: 3840,
            original_height: 1600,
            hdr: "Dolby Vision".into(),
            year: 2024,
            duration: 5400.,
            rating: 8.2,
            ..Default::default()
        };
        let mut f = Filters {
            hdr: 2,
            resolution: 1,
            year: "2020s".into(),
            rating: 3,
            runtime: 4,
            watched: 1,
            ..Default::default()
        };
        assert_eq!(f.count(), 6);
        assert!(f.matches(&t, false));
        assert!(!f.matches(&t, true));
        f.year = "2024".into();
        f.hdr = 1;
        assert!(f.matches(&t, false));
        f.hdr = 3;
        assert!(!f.matches(&t, false));
        f.hdr = 2;
        f.runtime = 3;
        assert!(!f.matches(&t, false));
        f.runtime = 4;
        f.rating = 4;
        assert!(!f.matches(&t, false));
        f.rating = 0;
        f.year = "2010s".into();
        assert!(!f.matches(&t, false));
        assert_eq!(resolution(&Title::default()), 5);
        assert_eq!(
            resolution(&Title {
                original_width: 1920,
                original_height: 800,
                ..Default::default()
            }),
            2
        );
    }

    #[test]
    fn surprise_uses_only_the_filtered_results_and_handles_missing_metadata() {
        let known = Title {
            year: 2024,
            watched: true,
            duration: 7200.,
            ..Default::default()
        };
        let unknown = Title::default();
        assert!(Filters::default().matches(&unknown, false));
        let f = Filters {
            watched: 3,
            runtime: 5,
            ..Default::default()
        };
        let items = [&unknown, &known]
            .into_iter()
            .filter(|t| f.matches(t, false))
            .collect::<Vec<_>>();
        assert_eq!(surprise(&items).unwrap().year, 2024);
        assert!(surprise(&[]).is_none());
    }
    #[test]
    fn cast_is_searchable_with_accent_folding() {
        let title = Title {
            cast: vec!["Zoë Example".into()],
            ..Default::default()
        };
        assert!(search_matches(&title, &["zoe", "example"]));
        assert!(!search_matches(&title, &["zoe", "other"]));
    }
    #[test]
    fn jumps_use_first_match_in_current_order() {
        let titles = ["1917", "Alien", "Arrival", "Ghost"].map(|s| Title {
            name: s.into(),
            ..Default::default()
        });
        let positions = letter_positions(&titles.iter().collect::<Vec<_>>());
        assert_eq!(positions[0], Some(0));
        assert_eq!(positions[1], Some(1));
        assert_eq!(positions[7], Some(3));
        assert_eq!(positions[26], None);
    }
    #[test]
    fn articles_do_not_affect_jumps() {
        let mut names = [
            "The Zoo",
            "The 100",
            "An Arrival",
            "A Gift",
            "Gifted",
            "The",
            "Them",
            "A",
        ];
        names.sort_by_cached_key(|s| sort_key(s));
        assert_eq!(
            names,
            [
                "The 100",
                "A",
                "An Arrival",
                "A Gift",
                "Gifted",
                "The",
                "Them",
                "The Zoo"
            ]
        );
        assert_eq!(letter("   tHe Walking Dead"), 23);
    }

    #[test]
    fn a_letter_starting_mid_row_gets_its_own_row_only_in_split_mode() {
        let titles = ["A1", "A2", "B1", "The B2", "B3", "B4", "C1"].map(|s| Title {
            name: s.into(),
            ..Default::default()
        });
        let mut items = titles.iter().collect::<Vec<_>>();
        let mut options = GridOptions::default();
        let plain = PosterLayout::new(&items, 564., 600., &options);
        assert_eq!(plain.groups[0].size.cols, 3);
        assert_eq!(plain.offset(2), 0.);
        assert_eq!(plain.offset(6), plain.groups[0].size.stride * 2.);
        options.split = true;
        let split = PosterLayout::new(&items, 564., 600., &options);
        assert_eq!(split.groups.len(), 3);
        assert_eq!(split.groups[1].range, 2..6);
        assert_eq!(split.offset(2), GROUP_HEIGHT + split.groups[0].size.stride);
        assert_eq!(
            split.offset(6),
            2. * GROUP_HEIGHT + split.groups[0].size.stride * 3.
        );
        items.reverse();
        let descending = PosterLayout::new(&items, 564., 600., &options);
        assert_eq!(descending.groups[1].range, 1..5);
        assert_eq!(letter_positions(&items)[2], Some(1));
        assert_eq!(
            descending.offset(1),
            GROUP_HEIGHT + descending.groups[0].size.stride
        );
        assert!(
            PosterLayout::new(&[], 564., 600., &options)
                .groups
                .is_empty()
        );
    }

    #[test]
    fn short_windows_fit_focused_posters_and_their_full_captions() {
        for (width, height) in [(855., 385.), (1310., 385.), (1310., 645.)] {
            for split in [true, false] {
                for compact in [true, false] {
                    let options = GridOptions {
                        compact,
                        split,
                        ..Default::default()
                    };
                    let grid = CardSize::new(width, height, &options, false);
                    let card_height = grid.cw * 1.5 + POSTER_CAPTION;
                    assert!(card_height + INSET * 2. + grid.heading <= height);
                    assert!(grid.stride >= card_height + INSET * 2.);
                    if !compact && width == 855. {
                        assert_eq!(grid.cols, 5);
                    }
                    if !compact && height == 645. {
                        assert_eq!(grid.cols, 7);
                    }
                }
            }
        }
    }

    #[test]
    fn episode_results_start_a_landscape_section_after_the_last_poster() {
        let show = Title {
            kind: "show".into(),
            ..Default::default()
        };
        let episode = Title {
            kind: "episode".into(),
            ..Default::default()
        };
        let mut items = vec![&show; 5];
        items.extend([&episode; 32]);
        let options = GridOptions {
            episodes_at: Some(5),
            ..Default::default()
        };
        let grid = PosterLayout::new(&items, 1310., 645., &options);
        assert_eq!(grid.groups.len(), 2);
        let posters = grid.groups[0].size;
        let stills = grid.groups[1].size;
        assert_eq!(posters.ch, posters.cw * 1.5);
        assert_eq!(stills.ch, stills.cw * (9. / 16.));
        assert_eq!(grid.offset(5), posters.stride);
        assert_eq!(stills.heading, GROUP_HEIGHT);
        assert_eq!(
            grid.offset(5 + stills.cols),
            posters.stride + GROUP_HEIGHT + stills.stride
        );
        let options = GridOptions {
            episodes_at: Some(0),
            ..Default::default()
        };
        let only = PosterLayout::new(&items[5..], 855., 385., &options);
        assert_eq!(only.groups.len(), 1);
        let first = only.groups[0].size;
        assert!(first.episodes);
        assert_eq!(first.heading, 0.);
        assert!(first.ch + POSTER_CAPTION + INSET * 2. < 385.);
    }

    #[test]
    fn folds_accents_and_leading_punctuation_in_the_index() {
        assert_eq!(sort_key("“The Élite”"), sort_key("Elite"));
        assert_eq!(sort_key("Élite"), sort_key("E\u{301}lite"));
        assert_eq!(letter("The ‘Øresund’"), letter("O"));
        assert_eq!(letter("Łódź"), letter("L"));
        assert_eq!(letter("…1917"), 0);
        assert_eq!(fold("Straße"), "strasse");
    }

    #[test]
    fn search_respects_punctuation_and_word_boundaries() {
        let t = Title {
            name: "Spider-Man: L’Évasion".into(),
            genre: "Mystère".into(),
            ..Default::default()
        };
        for input in [
            "spiderman",
            "spider man",
            "spider-man",
            "l'evasion mystere",
            "L’ÉVASION",
        ] {
            let query = fold(input);
            assert!(search_matches(
                &t,
                &query.split_whitespace().collect::<Vec<_>>()
            ));
        }
        let other = Title {
            name: "The Ring".into(),
            ..Default::default()
        };
        assert!(!search_matches(&other, &["her"]));
    }

    #[test]
    fn search_ranks_direct_titles_before_plot_and_tagline_matches() {
        let mut lib = Library::default();
        lib.movies.push(Title {
            name: "Seven".into(),
            tagline: "Find the café".into(),
            ..Default::default()
        });
        lib.shows.push(Title {
            name: "Cafe".into(),
            summary: "A journey".into(),
            ..Default::default()
        });
        assert_eq!(local_matches(&lib, "cafe"), [1, 0]);
        assert_eq!(local_matches(&lib, "journey cafe"), [1]);
        assert!(local_matches(&lib, "cafe subway").is_empty());
    }

    #[test]
    fn episode_results_ignore_obsolete_queries_and_keep_live_progress() {
        let ongoing = Title {
            key: "99".into(),
            kind: "episode".into(),
            name: "Pilot".into(),
            offset: 254.,
            ..Default::default()
        };
        let mut search = EpisodeSearch {
            query: "Pilot".into(),
            ..Default::default()
        };
        search.accept("Old".into(), Ok(vec![ongoing.clone()]));
        assert!(search.episodes.is_empty());
        search.accept(
            "Pilot".into(),
            Ok(vec![Title {
                offset: 0.,
                ..ongoing.clone()
            }]),
        );
        let mut lib = Library::default();
        lib.ongoing.push(ongoing);
        let hits = search.matches(&lib);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 254.);
        search.accept("Pilot".into(), Err("Offline"));
        assert_eq!(search.matches(&lib).len(), 1);
        assert!(search.failed);
    }

    #[test]
    fn search_combines_titles_and_genres() {
        let t = Title {
            name: "The Walking Dead".into(),
            genre: "Drama, Horror".into(),
            ..Default::default()
        };
        assert!(search_matches(&t, &["dead", "horror"]));
        assert!(!search_matches(&t, &["dead", "comedy"]));
    }
}
