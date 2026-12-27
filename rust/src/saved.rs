use super::*;
use crate::library::{poster_grid, select_menu};
use serde_json::Value;
use std::cell::OnceCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::Read;

// Plex Watchlist IDs belong to Discover. Plex server rating keys, episode
// numbers and catalogue IDs from other providers are never sent as those IDs.
const DISCOVER: &str = "https://discover.provider.plex.tv";
const WATCH_OFFLINE: &str =
    "Plex Watchlist is unavailable. Check your internet connection and Plex sign-in.";

fn provider<'a>(kind: &str, guid: &'a str) -> Option<&'a str> {
    let (path, id) = guid.trim().trim_end_matches('/').rsplit_once('/')?;
    let expected = match kind {
        "movie" => "plex://movie",
        "show" => "plex://show",
        _ => return None,
    };
    (path.eq_ignore_ascii_case(expected)
        && !id.is_empty()
        && id.bytes().all(|b| b.is_ascii_alphanumeric()))
    .then_some(id)
}

// Only Plex rating keys can be used to change a Watchlist. Other agents'
// identifiers are useful for matching translations and older libraries.
fn identity(kind: &str, raw: &str) -> Option<String> {
    if let Some(id) = provider(kind, raw) {
        return Some(format!("plex://{}", id.to_ascii_lowercase()));
    }
    let raw = raw.trim().to_ascii_lowercase();
    let (prefix, rest) = raw.split_once("://")?;
    let id = rest.split(['?', '#']).next()?.trim_end_matches('/');
    let numeric = |id: &str| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit());
    match prefix.strip_prefix("com.plexapp.agents.").unwrap_or(prefix) {
        "imdb" if id.strip_prefix("tt").is_some_and(numeric) => Some(format!("imdb://{id}")),
        "tmdb" | "themoviedb" if numeric(id) => Some(format!("tmdb://{id}")),
        "tvdb" | "thetvdb" if kind == "show" && numeric(id) => Some(format!("tvdb://{id}")),
        _ => None,
    }
}

fn guids(t: &Title) -> impl Iterator<Item = &str> {
    std::iter::once(t.guid.as_str()).chain(t.alternate_guids.iter().map(String::as_str))
}

fn local_ids(t: &Title) -> Vec<String> {
    guids(t).filter_map(|s| identity(&t.kind, s)).collect()
}

struct Entry {
    kind: String,
    id: String,
    title: String,
    year: u64,
    ids: Vec<String>,
}

impl Entry {
    fn parse(v: &Value) -> Option<Self> {
        let kind = v["type"].as_str()?;
        if !matches!(kind, "movie" | "show") {
            return None;
        }
        let raw = ["guid", "primaryGuid"]
            .into_iter()
            .filter_map(|k| v[k].as_str())
            .chain(
                v["Guid"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|val| val["id"].as_str().or_else(|| val.as_str())),
            );
        let rating = v["ratingKey"].as_u64().map(|n| n.to_string()).or_else(|| {
            v["ratingKey"]
                .as_str()
                .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric()))
                .map(str::to_owned)
        });
        let id = raw
            .clone()
            .find_map(|g| provider(kind, g))
            .map(str::to_owned)
            .or_else(|| rating.clone())
            .unwrap_or_default();
        let mut ids = Vec::new();
        for key in raw
            .filter_map(|g| identity(kind, g))
            .chain(rating.map(|id| format!("plex://{}", id.to_ascii_lowercase())))
        {
            if !ids.contains(&key) {
                ids.push(key);
            }
        }
        if ids.is_empty() {
            return None;
        }
        Some(Self {
            id,
            ids,
            kind: kind.into(),
            title: v["title"].as_str().unwrap_or_default().into(),
            year: v["year"]
                .as_u64()
                .or_else(|| v["year"].as_str()?.parse().ok())
                .unwrap_or_default(),
        })
    }
    // A name/year match must never overrule a disagreement between two IDs
    // from the same catalogue. This also protects remakes and namesakes.
    fn legacy_match(&self, t: &Title, local: &[String]) -> bool {
        self.kind == t.kind
            && self.year != 0
            && self.year == t.year
            && !self.title.trim().is_empty()
            && self.title.trim().to_lowercase() == t.name.trim().to_lowercase()
            && !self.ids.iter().any(|id| {
                local.iter().any(|other| {
                    id.split_once(':').map(|s| s.0) == other.split_once(':').map(|s| s.0)
                })
            })
    }
}

// Build the lookup once per library/watchlist refresh, keeping only indices.
// Playback and watched-state changes can then update the live Title in place.
fn resolve_entries(entries: &[Entry], lib: &Library) -> Vec<usize> {
    if entries.is_empty() {
        return Vec::new();
    }
    let mut by_id = HashMap::new();
    let mut by_title = HashMap::new();
    for (i, t) in lib.movies.iter().chain(&lib.shows).enumerate() {
        for id in local_ids(t) {
            by_id.entry((t.kind.as_str(), id)).or_insert(i);
        }
        if t.year > 0 && !t.name.trim().is_empty() {
            by_title
                .entry((t.kind.as_str(), t.name.trim().to_lowercase(), t.year))
                .or_insert_with(Vec::new)
                .push((i, t));
        }
    }
    let mut seen = HashSet::new();
    entries
        .iter()
        .filter_map(|entry| {
            let mut ids = entry.ids.iter().collect::<Vec<_>>();
            ids.sort_by_key(|s| !s.starts_with("plex://"));
            ids.into_iter()
                .find_map(|s| by_id.get(&(entry.kind.as_str(), s.clone())).copied())
                .or_else(|| {
                    let key = (
                        entry.kind.as_str(),
                        entry.title.trim().to_lowercase(),
                        entry.year,
                    );
                    by_title
                        .get(&key)?
                        .iter()
                        .find(|(_, t)| entry.legacy_match(t, &local_ids(t)))
                        .map(|(i, _)| *i)
                })
        })
        .filter(|i| seen.insert(*i))
        .collect()
}

fn cloud(s: &Server, method: &str, path: &str) -> ureq::Request {
    // All paths here are constants or use validated alphanumeric identifiers.
    // Refuse redirects to keep the account credentials on Plex.
    static HTTP: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    HTTP.get_or_init(|| {
        ureq::AgentBuilder::new()
            .redirects(0)
            .timeout_connect(Duration::from_secs(4))
            .timeout(Duration::from_secs(10))
            .build()
    })
    .request(method, &format!("{DISCOVER}{path}"))
    .set("Accept", "application/json")
    .set("X-Plex-Client-Identifier", &s.id)
    .set("X-Plex-Product", "Minova Cinema")
    .set("X-Plex-Version", env!("CARGO_PKG_VERSION"))
    .set("X-Plex-Platform", "Windows")
    .set("X-Plex-Token", &s.token)
}

fn watchlist(s: &Server) -> plex::Result<Vec<Entry>> {
    let mut list = Vec::new();
    let mut seen = HashSet::new();
    let mut start = 0;
    const PAGE_SIZE: usize = 10;
    let size = PAGE_SIZE.to_string();
    while start < 100_000 {
        let offset = start.to_string();
        let response = cloud(
            s,
            "GET",
            "/library/sections/watchlist/all?includeExternalMedia=1&includeGuids=1",
        )
        .query("X-Plex-Container-Start", &offset)
        .query("X-Plex-Container-Size", &size)
        .set("X-Plex-Container-Start", &offset)
        .set("X-Plex-Container-Size", &size)
        .call()
        .map_err(|_| WATCH_OFFLINE)?;
        if response.status() != 200 {
            return Err(WATCH_OFFLINE);
        }
        let data: Value = serde_json::from_reader(response.into_reader().take(16 * 1024 * 1024))
            .map_err(|_| WATCH_OFFLINE)?;
        let c = data.get("MediaContainer").ok_or(WATCH_OFFLINE)?;
        let Some(rows) = c["Metadata"].as_array() else {
            if c["size"] == 0 || c["totalSize"] == 0 {
                break;
            }
            return Err(WATCH_OFFLINE);
        };
        let before = list.len();
        for entry in rows.iter().filter_map(Entry::parse) {
            if seen.insert((entry.kind.clone(), entry.ids[0].clone())) {
                list.push(entry);
            }
        }
        start += rows.len();
        if rows.is_empty()
            || list.len() == before
            || c["totalSize"]
                .as_u64()
                .map_or(rows.len() < PAGE_SIZE, |n| start as u64 >= n)
        {
            break;
        }
    }
    Ok(list)
}

fn update(s: &Server, entry: Entry, adding: bool) -> plex::Result<(Entry, bool)> {
    let action = if adding {
        "addToWatchlist"
    } else {
        "removeFromWatchlist"
    };
    let response = cloud(s, "PUT", &format!("/actions/{action}"))
        .query("ratingKey", &entry.id)
        .call()
        .map_err(|_| "Plex could not change your Watchlist. Try again.")?;
    if !(200..300).contains(&response.status()) {
        return Err("Plex declined the Watchlist change.");
    }
    Ok((entry, adding))
}

// Keep the media type and count in view, even for long custom library names.
fn collection_caption(section: &Value, count: Option<u64>) -> String {
    let series = section["type"] == "show";
    let kind = if series { "Series" } else { "Movies" };
    let library = section["title"].as_str().unwrap_or("").trim();
    let standard = library.is_empty()
        || library.eq_ignore_ascii_case(kind)
        || (series && library.eq_ignore_ascii_case("TV Shows"));
    match (count, standard) {
        (None, true) => kind.into(),
        (None, false) => format!("{kind}  ·  {library}"),
        (Some(n), true) => format!("{kind}  ·  {n} {}", if n == 1 { "title" } else { "titles" }),
        (Some(n), false) => {
            let unit = if series {
                "series"
            } else if n == 1 {
                "movie"
            } else {
                "movies"
            };
            format!("{n} {unit}  ·  {library}")
        }
    }
}

fn collections(s: &Server) -> plex::Result<Vec<Title>> {
    let data = s.get("/library/sections")?;
    let sections = data["MediaContainer"]["Directory"]
        .as_array()
        .ok_or("Plex returned no libraries.")?;
    let mut list = Vec::new();
    let mut seen = HashSet::new();
    let mut partial_error = false;
    for section in sections {
        if !matches!(section["type"].as_str(), Some("movie" | "show")) {
            continue;
        }
        let Some(key) = section["key"]
            .as_u64()
            .or_else(|| section["key"].as_str()?.parse().ok())
        else {
            continue;
        };
        let Ok(rows) = s.list(&format!("/library/sections/{key}/collections")) else {
            partial_error = true;
            continue;
        };
        for mut item in rows {
            if !item.key.bytes().all(|b| b.is_ascii_digit()) || !seen.insert(item.key.clone()) {
                continue;
            }
            item.kind = "collection".into();
            item.meta = section["title"].as_str().unwrap_or("Collection").into();
            item.extra = collection_caption(section, item.member_count);
            list.push(item);
        }
    }
    if partial_error && list.is_empty() {
        return Err("Could not load collections from this server.");
    }
    list.sort_by_cached_key(|t| t.name.to_lowercase());
    Ok(list)
}

type Job<T> = Option<mpsc::Receiver<plex::Result<T>>>;
fn run<T: Send + 'static>(
    ctx: &Context,
    job: impl FnOnce() -> plex::Result<T> + Send + 'static,
) -> Job<T> {
    let ctx = ctx.clone();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        if tx.send(job()).is_ok() {
            ctx.request_repaint();
        }
    });
    Some(rx)
}
fn take<T>(rx: &mut Job<T>) -> Option<plex::Result<T>> {
    let result = match rx.as_ref()?.try_recv() {
        Ok(v) => v,
        Err(mpsc::TryRecvError::Disconnected) => Err("Plex request interrupted."),
        Err(mpsc::TryRecvError::Empty) => return None,
    };
    *rx = None;
    Some(result)
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum WatchFilter {
    #[default]
    All,
    Movies,
    Series,
}
impl WatchFilter {
    fn accepts(self, kind: &str) -> bool {
        match self {
            Self::All => true,
            Self::Movies => kind == "movie",
            Self::Series => kind == "show",
        }
    }
    fn grid_key(self) -> &'static str {
        match self {
            Self::All => "watchlist",
            Self::Movies => "watchlist-movies",
            Self::Series => "watchlist-series",
        }
    }
    fn controls(&mut self, ui: &Ui, x: f32, y: f32, items: &[&Title]) {
        let group = boxat(x, y, 290., 36.);
        fill(ui, group, 18, PANEL);
        let movies = items.iter().filter(|t| t.kind == "movie").count();
        for (f, label, offset, w) in [
            (Self::All, format!("All  {}", items.len()), 3., 76.),
            (Self::Movies, format!("Movies  {movies}"), 79., 106.),
            (
                Self::Series,
                format!("Series  {}", items.len() - movies),
                185.,
                102.,
            ),
        ] {
            let b = boxat(x + offset, y + 3., w, 30.);
            let a = hit(ui, b, ("watchlist-filter", f.grid_key()));
            if a.clicked() {
                *self = f;
            }
            let on = *self == f;
            let hot = a.hovered() || a.has_focus();
            if on || hot {
                fill(
                    ui,
                    b,
                    15,
                    if on {
                        Color32::from_rgb(12, 60, 66)
                    } else {
                        RAISED
                    },
                );
            }
            if a.has_focus() {
                border(ui, b, 15, CYAN);
            }
            center(
                ui,
                b.center(),
                &label,
                14.,
                if on {
                    CYAN
                } else if hot {
                    WHITE
                } else {
                    DIM
                },
                "semibold",
            );
            a.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, on, &label));
        }
    }
}

fn genres(t: &Title) -> impl Iterator<Item = &str> {
    t.genre.split(',').map(str::trim).filter(|s| !s.is_empty())
}

fn genre_items<'a>(all: &[&'a Title], genre: &str) -> Vec<&'a Title> {
    all.iter()
        .copied()
        .filter(|t| genre.is_empty() || genres(t).any(|g| g == genre))
        .collect()
}

#[derive(Default)]
pub(super) struct Saved {
    filter: WatchFilter,
    genre: String,
    resolved: OnceCell<Vec<usize>>,
    entries: Vec<Entry>,
    lists: Vec<Title>,
    active: Option<Title>,
    contents: Vec<Title>,
    show_lists: bool,
    watch_job: Job<Vec<Entry>>,
    lists_job: Job<Vec<Title>>,
    contents_job: Job<Vec<Title>>,
    change: Job<(Entry, bool)>,
    watch_error: Option<&'static str>,
    lists_error: Option<&'static str>,
    contents_error: Option<&'static str>,
    ctx: Option<Context>,
}
impl Saved {
    pub(super) fn load(&mut self, server: &Server, ctx: &Context) {
        // Drop receivers from the previous connection, even if a different
        // account signs in to the same server and has overlapping local keys.
        *self = Self {
            ctx: Some(ctx.clone()),
            ..Self::default()
        };
        self.refresh(server, ctx);
    }
    pub(super) fn refresh(&mut self, server: &Server, ctx: &Context) {
        self.resolved.take();
        if let Some(t) = self.active.clone() {
            self.open_collection(server, ctx, t);
        }
        let s = server.clone();
        self.watch_job = run(ctx, move || watchlist(&s));
        let s = server.clone();
        self.lists_job = run(ctx, move || collections(&s));
    }
    pub(super) fn contains(&self, t: &Title) -> bool {
        self.find_entry(t).is_some()
    }
    fn find_entry(&self, t: &Title) -> Option<&Entry> {
        let mut ids = local_ids(t);
        ids.sort_by_key(|s| !s.starts_with("plex://"));
        ids.iter()
            .find_map(|id| {
                self.entries
                    .iter()
                    .find(|e| e.kind == t.kind && e.ids.contains(id))
            })
            .or_else(|| self.entries.iter().find(|e| e.legacy_match(t, &ids)))
    }
    pub(super) fn reset_navigation(&mut self) {
        self.back();
    }
    pub(super) fn back(&mut self) -> bool {
        self.contents_job = None;
        self.contents_error = None;
        self.contents.clear();
        self.active.take().is_some()
    }
    fn open_collection(&mut self, s: &Server, ctx: &Context, t: Title) {
        self.back();
        let path = format!("/library/collections/{}/children", t.key);
        let s = s.clone();
        self.contents_job = run(ctx, move || {
            let mut rows = s.list(&path)?;
            rows.retain(|t| matches!(t.kind.as_str(), "movie" | "show" | "episode"));
            Ok(rows)
        });
        self.active = Some(t);
    }
    pub(super) fn poll(&mut self, ctx: &Context) -> Option<String> {
        if let Some(result) = take(&mut self.watch_job) {
            match result {
                Ok(items) => {
                    self.entries = items;
                    self.resolved.take();
                    self.watch_error = None;
                }
                Err(e) => self.watch_error = Some(e),
            }
        }
        if let Some(result) = take(&mut self.lists_job) {
            match result {
                Ok(items) => {
                    self.lists = items;
                    self.lists_error = None;
                }
                Err(e) => self.lists_error = Some(e),
            }
        }
        if let Some(result) = take(&mut self.contents_job) {
            match result {
                Ok(items) => {
                    self.contents = items;
                    self.contents_error = None;
                }
                Err(e) => self.contents_error = Some(e),
            }
        }
        if self.change.is_some() {
            ctx.request_repaint_after(Duration::from_millis(150))
        }
        match take(&mut self.change)? {
            Ok((entry, adding)) => {
                self.resolved.take();
                self.entries
                    .retain(|e| e.id != entry.id || e.kind != entry.kind);
                if adding {
                    self.entries.insert(0, entry);
                }
                None
            }
            Err(e) => Some(e.into()),
        }
    }
    pub(super) fn local_titles<'a>(&self, lib: &'a Library) -> Vec<&'a Title> {
        self.resolved
            .get_or_init(|| resolve_entries(&self.entries, lib))
            .iter()
            .filter_map(|&i| match i.checked_sub(lib.movies.len()) {
                Some(i) => lib.shows.get(i),
                None => lib.movies.get(i),
            })
            .collect()
    }
}

impl Preview {
    pub(super) fn toggle_watchlist(&mut self, t: Title) {
        if self.qa.is_some() {
            return;
        }
        let (Some(s), Some(ctx)) = (self.server.clone(), self.saved.ctx.clone()) else {
            return;
        };
        if self.saved.watch_job.is_some() || self.saved.change.is_some() {
            self.notice = "Your Watchlist is syncing. Try again in a moment.".into();
            return;
        }
        if let Some(error) = self.saved.watch_error {
            self.notice = error.into();
            return;
        }
        let existing = self.saved.find_entry(&t);
        let Some(id) = existing
            .map(|e| e.id.as_str())
            .or_else(|| guids(&t).find_map(|g| provider(&t.kind, g)))
            .filter(|id| !id.is_empty())
        else {
            self.notice = "This title has no Plex Watchlist ID.".into();
            return;
        };
        let entry = Entry {
            id: id.to_owned(),
            ids: local_ids(&t),
            kind: t.kind,
            title: t.name,
            year: t.year,
        };
        let adding = existing.is_none();
        self.saved.change = run(&ctx, move || update(&s, entry, adding));
    }

    pub(super) fn saved_page(&mut self, ui: &mut Ui, r: Rect, pad: f32) {
        let Some(server) = self.server.as_ref() else {
            return;
        };
        let left = r.left() + pad;
        let right = r.right() - pad;
        let width = right - left;
        let y = r.top() + 36.;
        if let Some(active) = &self.saved.active {
            lines(
                ui,
                pos2(left + 53., y - 24.),
                &active.name,
                width - 145.,
                1,
                35.,
                WHITE,
                "bold",
            );
            if tool(ui, pos2(left + 17., y), BACK, "Back to collections", false) {
                self.saved.back();
                return;
            }
        } else {
            text(ui, pos2(left, y), "Saved", 37., WHITE, "bold");
        }
        let mut x = left;
        for (section, label, w) in [
            (0, "Watchlist", 104.),
            (1, "Collections", 115.),
            (2, "My lists", 89.),
        ] {
            let b = boxat(x, y + 36., w, 36.);
            let a = hit(ui, b, ("saved tabs", label));
            if a.clicked() {
                self.saved.back();
                self.saved.show_lists = section == 1;
                self.lists.reset_navigation();
                self.lists.visible = section == 2;
            }
            let active = if self.lists.visible {
                section == 2
            } else {
                self.saved.show_lists as usize == section
            };
            fill(
                ui,
                b,
                18,
                if active {
                    WHITE
                } else if a.hovered() || a.has_focus() {
                    RAISED
                } else {
                    PANEL
                },
            );
            center(
                ui,
                b.center(),
                label,
                15.,
                if active { INK } else { WHITE },
                "semibold",
            );
            x += w + 8.;
        }
        if self.lists.visible {
            self.my_lists(ui, boxat(left, y + 90., width, r.bottom() - y - 90.));
            return;
        }
        let lists = self.saved.show_lists;
        let in_collection = self.saved.active.is_some();
        let mut available = 0;
        let mut matching = Vec::new();
        if !lists {
            let local = self.saved.local_titles(&self.lib);
            available = local.len();
            let options: BTreeSet<_> = local.iter().flat_map(|t| genres(t)).collect();
            if !options.contains(self.saved.genre.as_str()) {
                self.saved.genre.clear();
            }
            let label = if self.saved.genre.is_empty() {
                "All genres".to_owned()
            } else {
                self.saved.genre.clone()
            };
            select_menu(
                ui,
                boxat(right - 220., y + 34., 168., 40.),
                "watchlist-genre",
                &label,
                |ui| {
                    ui.selectable_value(&mut self.saved.genre, String::new(), "All genres");
                    for g in options {
                        ui.selectable_value(&mut self.saved.genre, g.to_owned(), g);
                    }
                },
            );
            matching = genre_items(&local, &self.saved.genre);
            self.saved.filter.controls(ui, x + 12., y + 36., &matching);
            matching.retain(|t| self.saved.filter.accepts(&t.kind));
        } else if let Some(active) = &self.saved.active {
            lines(
                ui,
                pos2(x + 18., y + 43.),
                &active.meta,
                (right - x - 230.).max(60.),
                1,
                15.,
                DIM,
                "semibold",
            );
        }
        let (busy, error) = if in_collection {
            (self.saved.contents_job.is_some(), self.saved.contents_error)
        } else if lists {
            (self.saved.lists_job.is_some(), self.saved.lists_error)
        } else {
            (
                self.saved.watch_job.is_some() || self.saved.change.is_some(),
                self.saved.watch_error,
            )
        };
        if !busy && tool(ui, pos2(right - 19., y + 54.), RELOAD, "Refresh", false) {
            if let Some(t) = self.saved.active.clone() {
                self.saved.open_collection(server, ui.ctx(), t);
            } else if lists {
                let s = server.clone();
                self.saved.lists_job = run(ui.ctx(), move || collections(&s));
            } else {
                let s = server.clone();
                self.saved.watch_job = run(ui.ctx(), move || watchlist(&s));
            }
            return;
        }
        let Some(art) = self.art.as_mut() else { return };
        let items: Vec<_> = if in_collection {
            self.saved.contents.iter().collect()
        } else if lists {
            self.saved.lists.iter().collect()
        } else {
            matching
        };
        let status = if busy {
            "Syncing…".to_owned()
        } else if error.is_some() {
            "Sync unavailable".into()
        } else if lists && !in_collection {
            format!(
                "{} {}",
                items.len(),
                if items.len() == 1 {
                    "collection"
                } else {
                    "collections"
                }
            )
        } else if in_collection {
            format!(
                "{} {}",
                items.len(),
                if items.len() == 1 { "title" } else { "titles" }
            )
        } else {
            let total = self.saved.entries.len();
            if !self.saved.genre.is_empty() || self.saved.filter != WatchFilter::All {
                format!(
                    "{} shown  ·  {available} of {total} on this server",
                    items.len()
                )
            } else {
                format!("{available} of {total} on this server")
            }
        };
        ui.painter().text(
            if lists {
                pos2(right - 52., y + 54.)
            } else {
                pos2(right, y)
            },
            Align2::RIGHT_CENTER,
            status,
            font(15., "semibold"),
            DIM,
        );
        let top = y + 90.;
        if items.is_empty() {
            let c = pos2(r.center().x, top + (r.bottom() - top) * 0.34);
            let (title, sub) = if busy {
                ("Loading…", "")
            } else if let Some(msg) = error {
                ("Couldn’t sync with Plex", msg)
            } else if in_collection {
                (
                    "No titles in this collection",
                    "Add a movie or series to this collection in Plex.",
                )
            } else if lists {
                (
                    "No collections yet",
                    "Collections from your movie and series libraries appear here.",
                )
            } else if self.saved.entries.is_empty() {
                (
                    "Your Watchlist is empty",
                    "Add a movie or series from its details page.",
                )
            } else if !self.saved.genre.is_empty() {
                (
                    "No matches in this genre",
                    "Choose another genre or switch to All.",
                )
            } else if self.saved.filter != WatchFilter::All {
                (
                    if self.saved.filter == WatchFilter::Movies {
                        "No saved movies on this server"
                    } else {
                        "No saved series on this server"
                    },
                    "Choose All to see your full Watchlist for this server.",
                )
            } else {
                (
                    "No matches on this server",
                    "Your Plex Watchlist has no titles in these libraries.",
                )
            };
            center(ui, c, title, 24., WHITE, "bold");
            center(ui, c + vec2(0., 38.), sub, 16., DIM, "body");
            return;
        }
        let key = if let Some(active) = &self.saved.active {
            format!("collection-{}", active.key)
        } else if lists {
            "collections".into()
        } else {
            format!("{}-{}", self.saved.filter.grid_key(), self.saved.genre)
        };
        let grid = boxat(left, top, width, r.bottom() - top);
        if let Some(t) = poster_grid(
            ui,
            art,
            &items,
            grid,
            &key,
            self.prefs.compact,
            self.prefs.spoilers,
        ) {
            match t.kind.as_str() {
                "collection" => self.saved.open_collection(server, ui.ctx(), t),
                "episode" => self.play(t),
                _ => self.open(t),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn title(key: &str, guid: &str) -> Title {
        Title {
            key: key.into(),
            name: "Example".into(),
            kind: "movie".into(),
            guid: guid.into(),
            year: 2013,
            ..Default::default()
        }
    }
    #[test]
    fn prefer_provider_identity_and_deduplicate_local_editions() {
        let entry = serde_json::json!({
            "type": "movie", "ratingKey": "abcdef", "title": "Example", "year": 2013
        });
        let saved = Saved {
            entries: vec![Entry::parse(&entry).unwrap()],
            ..Saved::default()
        };
        let lib = Library {
            movies: vec![
                title("1", "plex://movie/other"),
                title("2", "plex://movie/abcdef"),
                title("3", "plex://movie/abcdef"),
            ],
            ..Library::default()
        };
        let items = saved.local_titles(&lib);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].key, "2");
        assert!(!saved.contains(&lib.movies[0]));
        assert!(saved.contains(&lib.movies[2]));
    }
    #[test]
    fn watchlist_filters_keep_membership_and_independent_scroll_positions() {
        let movie = title("1", "plex://movie/test");
        let show = Title {
            kind: "show".into(),
            ..title("2", "plex://show/test")
        };
        let mut saved = Saved {
            entries: [&show, &movie]
                .iter()
                .map(|t| {
                    Entry::parse(&serde_json::json!({"type": t.kind, "guid": t.guid})).unwrap()
                })
                .collect(),
            ..Saved::default()
        };
        let lib = Library {
            movies: vec![movie],
            shows: vec![show],
            ..Library::default()
        };
        let keys = |s: &Saved| {
            s.local_titles(&lib)
                .into_iter()
                .filter(|t| s.filter.accepts(&t.kind))
                .map(|t| t.key.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(keys(&saved), ["2", "1"]);
        saved.filter = WatchFilter::Movies;
        assert_eq!(keys(&saved), ["1"]);
        assert!(saved.contains(&lib.shows[0]));
        saved.filter = WatchFilter::Series;
        assert_eq!(keys(&saved), ["2"]);
        assert_ne!(
            WatchFilter::Series.grid_key(),
            WatchFilter::Movies.grid_key()
        );
        saved.filter = WatchFilter::All;
        assert_eq!(keys(&saved), ["2", "1"]);
    }

    #[test]
    fn collection_captions_disambiguate_libraries_and_missing_counts() {
        let movies = serde_json::json!({"type":"movie","title":"Movies"});
        let shows = serde_json::json!({"type":"show","title":"TV Shows"});
        assert_eq!(collection_caption(&movies, Some(1)), "Movies  ·  1 title");
        assert_eq!(collection_caption(&shows, Some(0)), "Series  ·  0 titles");
        assert_eq!(collection_caption(&movies, None), "Movies");
        let vault = serde_json::json!({"type":"movie","title":"Vault"});
        assert_eq!(collection_caption(&vault, Some(27)), "27 movies  ·  Vault");
    }

    #[test]
    fn legacy_matching_requires_title_type_and_year() {
        let row = serde_json::json!({
           "type": "movie", "guid": "plex://movie/abcd", "title": "example", "year": "2013"
        });
        let entry = Saved {
            entries: vec![Entry::parse(&row).unwrap()],
            ..Default::default()
        };
        let mut item = title("5", "imdb://tt0001");
        assert!(entry.contains(&item));
        item.kind = "show".into();
        assert!(!entry.contains(&item));
        item.kind = "movie".into();
        item.year = 2014;
        assert!(!entry.contains(&item));
        assert_eq!(provider("movie", "tmdb://123"), None);
        assert_eq!(provider("movie", "plex://movie/abc?query"), None);
        assert_eq!(provider("show", "plex://movie/abc"), None);
    }
    #[test]
    fn membership_changes_only_after_confirmation() {
        let ctx = Context::default();
        let mut saved = Saved::default();
        let title = title("12", "plex://movie/confirmed");
        let entry = || Entry {
            kind: title.kind.clone(),
            id: "confirmed".into(),
            ids: local_ids(&title),
            title: title.name.clone(),
            year: title.year,
        };
        let lib = Library {
            movies: vec![title.clone()],
            ..Default::default()
        };
        assert!(saved.local_titles(&lib).is_empty());
        let (tx, rx) = mpsc::channel();
        saved.change = Some(rx);
        assert!(!saved.contains(&title));
        assert!(tx.send(Ok((entry(), true))).is_ok());
        assert_eq!(saved.poll(&ctx), None);
        assert!(saved.contains(&title));
        assert_eq!(saved.local_titles(&lib).len(), 1);
        let (tx, rx) = mpsc::channel();
        saved.change = Some(rx);
        assert!(tx.send(Err("offline")).is_ok());
        assert_eq!(saved.poll(&ctx), Some("offline".to_owned()));
        assert!(saved.contains(&title));
        let (tx, rx) = mpsc::channel();
        saved.change = Some(rx);
        assert!(tx.send(Ok((entry(), false))).is_ok());
        assert_eq!(saved.poll(&ctx), None);
        assert!(!saved.contains(&title));
        assert!(saved.local_titles(&lib).is_empty());
    }
    #[test]
    fn alternate_ids_match_translated_titles_and_preserve_discover_key() {
        let watch = serde_json::json!({
            "type":"movie", "primaryGuid":"plex://movie/provider","title":"Example","year":2013,
            "Guid":[{"id":"imdb://tt1234"},{"id":"tmdb://21"}]
        });
        let saved = Saved {
            entries: vec![Entry::parse(&watch).unwrap()],
            ..Default::default()
        };
        let wrong = title("0", "imdb://tt1235");
        let first = Title {
            name: "Translated".into(),
            ..title("1", "com.plexapp.agents.imdb://tt1234?lang=fr")
        };
        let second = Title {
            alternate_guids: vec!["themoviedb://21".into()],
            ..title("2", "plex://movie/local")
        };
        let series = Title {
            kind: "show".into(),
            ..title("3", "tmdb://21")
        };
        assert!(!saved.contains(&wrong));
        assert_eq!(saved.find_entry(&first).unwrap().id, "provider");
        assert!(saved.contains(&second));
        assert!(!saved.contains(&series));
        let mut lib = Library {
            movies: vec![wrong, first, second],
            ..Default::default()
        };
        assert_eq!(saved.local_titles(&lib)[0].key, "1");
        lib.movies.push(title("4", "plex://movie/provider"));
        assert_eq!(resolve_entries(&saved.entries, &lib), [3]);
    }
    #[test]
    fn external_guids_cannot_be_used_as_plex_action_keys() {
        let entry =
            Entry::parse(&serde_json::json!({"type":"show","Guid":[{"id":"tvdb://175"}]})).unwrap();
        assert!(entry.id.is_empty());
        assert_eq!(entry.ids, ["tvdb://175"]);
        assert!(identity("show", "tmdb://19?lang=en").is_some());
        assert!(identity("movie", "tmdb://19/02").is_none());
        assert!(identity("movie", "imdb://nm1002").is_none());
    }
    #[test]
    fn genre_filter_uses_whole_tags_and_never_limits_home_membership() {
        let movie = Title {
            genre: "Comedy, Drama, Crime".into(),
            ..title("4", "plex://movie/movie")
        };
        let show = Title {
            kind: "show".into(),
            genre: "Crime Drama".into(),
            ..title("2", "plex://show/show")
        };
        let saved = Saved {
            genre: "Drama".into(),
            filter: WatchFilter::Movies,
            entries: [&movie, &show]
                .iter()
                .map(|t| {
                    Entry::parse(&serde_json::json!({"type": t.kind, "guid": t.guid})).unwrap()
                })
                .collect(),
            ..Default::default()
        };
        let lib = Library {
            movies: vec![movie],
            shows: vec![show],
            ..Default::default()
        };
        let all = saved.local_titles(&lib);
        assert_eq!(all.len(), 2);
        assert_eq!(genre_items(&all, &saved.genre).len(), 1);
        assert_eq!(genre_items(&all, "Crime Drama")[0].key, "2");
        assert_eq!(genre_items(&all, "").len(), 2);
    }
    #[test]
    fn dropping_collection_receiver_prevents_late_navigation() {
        let (tx, rx) = mpsc::channel();
        let mut saved = Saved {
            active: Some(title("1", "")),
            contents_job: Some(rx),
            ..Saved::default()
        };
        assert!(saved.back());
        assert!(!saved.back());
        assert!(tx.send(Ok(vec![])).is_err());
    }
}
