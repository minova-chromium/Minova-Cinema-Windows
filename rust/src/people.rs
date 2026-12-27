use super::*;
use crate::browse::{POSTER_CAPTION, card, columns, scroll, sub};
use serde_json::Value;
use std::collections::HashSet;
use url::Url;

#[derive(Default)]
pub(super) struct People {
    source: Option<Title>,
    extras: Extras,
    pending: Option<mpsc::Receiver<Extras>>,
    first: usize,
    pub cast_tab: bool,
    profile: Option<Profile>,
}
#[derive(Default)]
struct Extras {
    versions: Vec<editions::Version>,
    credits: Vec<Credit>,
    trailer: Option<Title>,
}
#[derive(Clone)]
struct Credit {
    id: String,
    name: String,
    role: String,
    thumb: String,
}

struct Profile {
    person: Credit,
    titles: Vec<Title>,
    filmography: Option<mpsc::Receiver<Option<Vec<Title>>>>,
    unavailable: bool,
    background: Option<mpsc::Receiver<Option<Biography>>>,
    bio: Option<Biography>,
    expanded: bool,
}
struct Biography {
    summary: String,
    source: String,
    imdb: Option<String>,
}

fn fetch<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> mpsc::Receiver<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    rx
}
fn poll<T: Default>(task: &mut Option<mpsc::Receiver<T>>, ctx: &Context) -> Option<T> {
    let result = match task.as_ref()?.try_recv() {
        Ok(item) => item,
        Err(mpsc::TryRecvError::Disconnected) => T::default(),
        Err(mpsc::TryRecvError::Empty) => {
            ctx.request_repaint_after(Duration::from_millis(100));
            return None;
        }
    };
    *task = None;
    Some(result)
}

fn field_str<'a>(item: &'a Value, k: &str) -> &'a str {
    item[k].as_str().unwrap_or_default().trim()
}
fn rows(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn numeric(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}
fn person_id(p: &Value) -> String {
    for k in ["personId", "tagKey", "id"] {
        let v = &p[k];
        if let Some(n) = v.as_u64() {
            return n.to_string();
        }
        if let Some(s) = v.as_str().filter(|s| {
            !s.is_empty()
                && s.len() <= 96
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        }) {
            return s.to_owned();
        }
    }
    field_str(p, "filter")
        .split('&')
        .filter_map(|s| s.split_once('='))
        .find(|(k, v)| matches!(*k, "actor" | "director" | "producer" | "writer") && numeric(v))
        .map_or_else(String::new, |(_, v)| v.into())
}
pub(crate) fn is_plex_portrait(path: &str) -> bool {
    let Some(relative) = path.strip_prefix("https://metadata-static.plex.tv/") else {
        return false;
    };
    // Plex provides both /people/<file> and sharded /<hex>/people/<file> URLs.
    let relative = match relative.split_once('/') {
        Some((shard, rest)) if shard.len() == 1 && shard.as_bytes()[0].is_ascii_hexdigit() => rest,
        _ => relative,
    };
    relative.strip_prefix("people/").is_some_and(|relative| {
        let file = match relative.split_once('/') {
            Some((shard, rest)) if shard.len() == 1 && shard.as_bytes()[0].is_ascii_hexdigit() => {
                rest
            }
            _ => relative,
        };
        !file.is_empty()
            && !file.contains("..")
            && file
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    })
}
fn thumbnail(p: &Value) -> String {
    let path = field_str(p, "thumb");
    if path.starts_with("/library/") || is_plex_portrait(path) {
        path.into()
    } else {
        String::new()
    }
}
fn extras(item: &Value) -> Extras {
    let mut credits = vec![];
    let mut seen = HashSet::new();
    for (group, role) in [
        ("Role", "Cast"),
        ("Director", "Director"),
        ("Writer", "Writer"),
        ("Producer", "Producer"),
    ] {
        for p in rows(&item[group]) {
            let name = field_str(p, "tag");
            let role = match field_str(p, "role") {
                "" => role,
                s => s,
            };
            if name.is_empty() || !seen.insert((name, role)) {
                continue;
            }
            credits.push(Credit {
                id: person_id(p),
                name: name.into(),
                role: role.into(),
                thumb: thumbnail(p),
            });
        }
    }
    let trailer = rows(&item["Extras"]["Metadata"])
        .iter()
        .filter(|v| {
            ["subtype", "extraType"]
                .iter()
                .any(|k| field_str(v, k).eq_ignore_ascii_case("trailer"))
                || v["extraType"] == 1
                || field_str(v, "extraType") == "1"
                || field_str(v, "title").to_lowercase().contains("trailer")
        })
        .map(plex::parse)
        .find(|e| numeric(&e.key) || !e.part.is_empty());
    Extras {
        credits,
        trailer,
        versions: editions::parse(item),
    }
}

fn credited_title(item: &Value, person: &Credit) -> Title {
    let mut t = plex::parse(item);
    // Person-scoped lists can report the part directly or include several
    // credits. Never assume the selected actor was the first one billed.
    let role = field_str(item, "role");
    if !role.is_empty() {
        t.extra = role.into();
        return t;
    }
    for (group, fallback) in [
        ("Role", ""),
        ("Director", "Director"),
        ("Writer", "Writer"),
        ("Producer", "Producer"),
    ] {
        for p in rows(&item[group]) {
            let id = person_id(p);
            let matches = if id.is_empty() || person.id.is_empty() {
                field_str(p, "tag").eq_ignore_ascii_case(&person.name)
            } else {
                id == person.id
            };
            if matches {
                let role = field_str(p, "role");
                t.extra = if role.is_empty() { fallback } else { role }.into();
                return t;
            }
        }
    }
    t
}

fn credited_source(source: Option<&Title>, person: &Credit, titles: &mut Vec<Title>) {
    // Plex sometimes omits role data, the person ID or even the source title
    // from a profile. Its title page still confirms the selected credit.
    let Some(t) = source.filter(|t| matches!(t.kind.as_str(), "movie" | "show")) else {
        return;
    };
    if let Some(matching) = titles.iter_mut().find(|f| f.key == t.key) {
        if person.role != "Cast" || matching.extra.is_empty() {
            matching.extra = person.role.clone();
        }
    } else {
        let mut t = t.clone();
        t.extra = person.role.clone();
        titles.push(t);
    }
}

fn filmography(titles: Vec<Title>) -> Vec<Title> {
    let mut seen = HashSet::new();
    let mut titles: Vec<_> = titles
        .into_iter()
        .filter(|t| {
            matches!(t.kind.as_str(), "show" | "movie")
                && !t.key.is_empty()
                && seen.insert(t.key.clone())
        })
        .collect();
    titles.sort_by_key(|t| std::cmp::Reverse(t.year));
    titles
}

// Public biography lookups start only on a profile click. Only the credited
// name and public Wikidata ID leave this app, using a separate HTTP client.
fn public_json(url: &Url) -> Option<Value> {
    use std::io::Read;
    let r = ureq::get(url.as_str())
        .set("Accept", "application/json")
        .set(
            "User-Agent",
            "Minova Cinema/1.0 (+https://github.com/minova-chromium/Minova-Cinema-Windows)",
        )
        .timeout(Duration::from_secs(8))
        .call()
        .ok()?;
    serde_json::from_reader(r.into_reader().take(6 * 1024 * 1024)).ok()
}
fn page_for<'a>(pages: &'a Value, name: &str) -> Option<&'a Value> {
    let name = name.to_lowercase();
    rows(pages)
        .iter()
        .filter(|p| {
            let title = field_str(p, "title").to_lowercase();
            let extract = field_str(p, "extract").to_lowercase();
            (title == name || title.starts_with(&format!("{name} (")))
                && p["pageprops"].get("disambiguation").is_none()
                && [
                    "actor",
                    "actress",
                    "director",
                    "producer",
                    "filmmaker",
                    "writer",
                    "comedian",
                    "singer",
                    "performer",
                    "cinematographer",
                ]
                .iter()
                .any(|s| extract.contains(s))
        })
        .min_by_key(|p| field_str(p, "title").len())
}
fn imdb_id(entity: &Value) -> Option<String> {
    rows(&entity["claims"]["P345"])
        .iter()
        .filter_map(|claim| claim["mainsnak"]["datavalue"]["value"].as_str())
        .find(|s| s.strip_prefix("nm").is_some_and(numeric))
        .map(str::to_owned)
}

fn biography(name: &str) -> Option<Biography> {
    let mut search = Url::parse("https://en.wikipedia.org/w/api.php").ok()?;
    search.query_pairs_mut().extend_pairs([
        ("action", "query"),
        ("format", "json"),
        ("formatversion", "2"),
        ("generator", "search"),
        ("gsrsearch", &format!("intitle:{name}")),
        ("gsrnamespace", "0"),
        ("gsrlimit", "5"),
        ("prop", "extracts|pageprops"),
        ("exintro", "1"),
        ("explaintext", "1"),
        ("exchars", "1600"),
        ("redirects", "1"),
    ]);
    let payload = public_json(&search)?;
    let page = page_for(&payload["query"]["pages"], name)?;
    let mut source = Url::parse("https://en.wikipedia.org/wiki/").ok()?;
    source
        .path_segments_mut()
        .ok()?
        .pop_if_empty()
        .push(&field_str(page, "title").replace(' ', "_"));
    let entity = field_str(&page["pageprops"], "wikibase_item");
    let imdb = entity
        .strip_prefix('Q')
        .filter(|n| numeric(n))
        .and_then(|_| {
            let wiki = Url::parse(&format!(
                "https://www.wikidata.org/wiki/Special:EntityData/{entity}.json"
            ))
            .ok()?;
            imdb_id(&public_json(&wiki)?["entities"][entity])
        });
    Some(Biography {
        summary: field_str(page, "extract").to_owned(),
        source: source.into(),
        imdb,
    })
}

impl People {
    pub fn open(&mut self, server: &Server, t: &Title) {
        *self = Self::default();
        if !numeric(&t.key) {
            return;
        }
        self.source = Some(t.clone());
        let server = server.clone();
        let path = format!(
            "/library/metadata/{}?includeExtras=1&includePeople=1",
            t.key
        );
        self.pending = Some(fetch(move || {
            server
                .get(&path)
                .map(|p| extras(&p["MediaContainer"]["Metadata"][0]))
                .unwrap_or_default()
        }));
    }
    pub fn back(&mut self) -> bool {
        self.profile.take().is_some()
    }
    pub fn update(&mut self, ctx: &Context) {
        if let Some(data) = poll(&mut self.pending, ctx) {
            self.extras = data;
        }
        if let Some(p) = &mut self.profile {
            if let Some(bio) = poll(&mut p.background, ctx) {
                p.bio = bio;
            }
            if let Some(titles) = poll(&mut p.filmography, ctx) {
                p.unavailable = titles.is_none();
                let mut titles = titles.unwrap_or_default();
                credited_source(self.source.as_ref(), &p.person, &mut titles);
                p.titles = filmography(titles);
            }
        }
    }
    pub fn has_cast(&self) -> bool {
        !self.extras.credits.is_empty()
    }
    pub fn versions(&self) -> &[editions::Version] {
        &self.extras.versions
    }
    pub fn trailer(&self) -> Option<&Title> {
        self.extras.trailer.as_ref()
    }
    fn select(&mut self, server: &Server, index: usize) {
        let person = self.extras.credits[index].clone();
        let name = person.name.clone();
        let background = Some(fetch(move || biography(&name)));
        let filmography = if person.id.is_empty() {
            None
        } else {
            let path = format!("/library/people/{}/media", person.id);
            let server = server.clone();
            let target = person.clone();
            Some(fetch(move || {
                server.list_with(&path, |v| credited_title(v, &target)).ok()
            }))
        };
        let mut titles = Vec::new();
        if filmography.is_none() {
            credited_source(self.source.as_ref(), &person, &mut titles);
        }
        self.profile = Some(Profile {
            person,
            background,
            filmography,
            bio: None,
            titles,
            expanded: false,
            unavailable: false,
        })
    }

    #[cfg(feature = "qa")]
    pub fn open_first(&mut self, server: &Server) -> bool {
        if self.has_cast() && self.profile.is_none() {
            self.select(server, 0);
        }
        self.profile.is_some()
    }

    pub fn cast(
        &mut self,
        ui: &Ui,
        art: &mut art::Art,
        server: &Server,
        b: Rect,
        heading: bool,
    ) -> f32 {
        if !self.has_cast() {
            return 0.;
        }
        let (count, width) = columns(b.width(), 141.);
        // Keep both the actor name and role visible in a short window.
        let size = width.min(if ui.ctx().screen_rect().height() <= 650. {
            88.
        } else {
            116.
        });
        let max = self.extras.credits.len().saturating_sub(count);
        self.first = self.first.min(max);
        if heading {
            text(ui, b.left_center(), "Cast & Crew", 26., WHITE, "bold");
        }
        if self.first > 0
            && tool(
                ui,
                b.right_center() - vec2(67., 0.),
                PREV,
                "Previous credits",
                false,
            )
        {
            self.first = self.first.saturating_sub(count);
        }
        if self.first < max
            && tool(
                ui,
                b.right_center() - vec2(19., 0.),
                NEXT,
                "More credits",
                false,
            )
        {
            self.first = (self.first + count).min(max);
        }
        let mut selected = None;
        for (i, p) in self
            .extras
            .credits
            .iter()
            .skip(self.first)
            .take(count)
            .enumerate()
        {
            let item = boxat(
                b.left() + i as f32 * (width + 18.),
                b.bottom() + 14.,
                width,
                size + 57.,
            );
            if !ui.is_rect_visible(item) {
                continue;
            }
            let a = hit(ui, item, ("person", self.first + i))
                .on_hover_text(format!("View profile for {}  ·  {}", p.name, p.role));
            a.widget_info(|| {
                WidgetInfo::labeled(
                    WidgetType::Button,
                    true,
                    format!("View profile for {}", p.name),
                )
            });
            let hot = a.hovered() || a.has_focus();
            let portrait =
                Rect::from_center_size(item.center_top() + vec2(0., size / 2.), Vec2::splat(size));
            avatar(ui, art, p, portrait, hot);
            if hot {
                let label = Rect::from_center_size(
                    portrait.center_bottom() - vec2(0., 12.),
                    vec2(100., 25.),
                );
                fill(ui, label, 13, CYAN);
                center(
                    ui,
                    label.center() - vec2(6., 0.),
                    "View profile",
                    13.,
                    INK,
                    "semibold",
                );
                glyph(ui, label.right_center() - vec2(13., 0.), NEXT, 10., INK);
            }
            for (s, y, sz, face, color) in [
                (&p.name, 9., 15., "semibold", if hot { CYAN } else { WHITE }),
                (&p.role, 31., 13., "body", DIM),
            ] {
                let mut job = text::LayoutJob::simple(s.to_owned(), font(sz, face), color, width);
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                let layout = ui.painter().layout_job(job);
                ui.painter().galley(
                    portrait.center_bottom() + vec2(-layout.size().x / 2., y),
                    layout,
                    color,
                );
            }
            if a.clicked() {
                selected = Some(self.first + i);
            }
        }
        if let Some(i) = selected {
            self.select(server, i);
            ui.ctx().request_repaint();
        }
        b.height() + size + 92.
    }
}

fn avatar(ui: &Ui, art: &mut art::Art, p: &Credit, b: Rect, hot: bool) {
    let radius = b.width() / 2.;
    ui.painter().circle_filled(b.center(), radius, RAISED);
    if let Some(img) = art.get(&p.thumb, 340) {
        let crop = (b.aspect_ratio() / img.aspect_ratio()).max(0.01);
        let h = (1. / crop).min(1.);
        let uv = Rect::from_min_size(
            pos2((1. - crop.min(1.)) * 0.5, (1. - h) * 0.25),
            vec2(crop.min(1.), h),
        );
        Image::new(&img)
            .uv(uv)
            .corner_radius(radius as u8)
            .paint_at(ui, b);
    } else {
        let mut words = p.name.split_whitespace();
        let initials = [words.next(), words.next_back()]
            .into_iter()
            .flatten()
            .filter_map(|s| s.chars().next())
            .collect::<String>()
            .to_uppercase();
        ui.painter()
            .circle_filled(b.center(), radius - 4., Color32::from_rgb(12, 49, 61));
        center(ui, b.center(), &initials, radius * 0.56, CYAN, "semibold");
    }
    ui.painter().circle_stroke(
        b.center(),
        radius + 1.,
        Stroke::new(1.5_f32, if hot { CYAN } else { LINE }),
    );
}

fn source_links(ui: &Ui, p: &Profile, x: f32, y: f32) {
    if crate::details::pill(ui, boxat(x, y, 115., 39.), "IMDb", LINK, false) {
        if let Some(id) = p.bio.as_ref().and_then(|b| b.imdb.as_ref()) {
            let _ = webbrowser::open(&format!("https://www.imdb.com/name/{id}/"));
        } else if let Ok(mut url) = Url::parse("https://www.imdb.com/find/") {
            url.query_pairs_mut()
                .extend_pairs([("q", p.person.name.as_str()), ("s", "nm")]);
            let _ = webbrowser::open(url.as_str());
        }
    }
    if let Some(b) = &p.bio
        && crate::details::pill(
            ui,
            boxat(x + 127., y, 200., 39.),
            "Bio on Wikipedia",
            LINK,
            false,
        )
    {
        let _ = webbrowser::open(&b.source);
    }
}

impl Preview {
    pub(super) fn profile(&mut self, ui: &mut Ui, r: Rect, pad: f32) -> bool {
        let Some(p) = &mut self.people.profile else {
            return false;
        };
        let Some(art) = &mut self.art else {
            return false;
        };
        let mut inner = sub(ui, r);
        let x = r.left() + pad;
        let width = r.width() - 2. * pad;
        let mut open = None;
        let mut dismiss = false;
        scroll(("profile", &p.person.name, &p.person.id)).show(&mut inner, |ui| {
            ui.set_min_width(ui.available_width());
            let top = ui.max_rect().top();
            fade(
                ui,
                boxat(r.left(), top, r.width(), 460.),
                Color32::from_rgb(12, 33, 45),
                CLEAR,
                false,
            );
            dismiss = crate::details::pill(ui, boxat(x, top + 18., 102., 40.), "Back", BACK, false);
            let has_bio = p.bio.is_some() || p.background.is_some();
            let d = (width * 0.2).clamp(146., if has_bio { 224. } else { 146. });
            let b = boxat(x, top + 88., d, d);
            avatar(ui, art, &p.person, b, false);
            let tx = b.right() + 38.;
            let tw = (x + width - tx).min(845.);
            let mut y = b.top();
            y += lines(ui, pos2(tx, y), &p.person.name, tw, 2, 42., WHITE, "bold") + 3.;
            y += lines(
                ui,
                pos2(tx, y),
                &p.person.role,
                tw,
                1,
                16.,
                CYAN,
                "semibold",
            ) + 14.;
            if let Some(bio) = &p.bio {
                let mut job = text::LayoutJob::simple(
                    bio.summary.clone(),
                    font(16., "body"),
                    Color32::from_rgb(211, 221, 233),
                    tw,
                );
                if !p.expanded {
                    job.wrap.max_rows = 4;
                }
                let galley = ui.painter().layout_job(job);
                let toggle = p.expanded || galley.elided;
                let h = galley.size().y;
                ui.painter().galley(pos2(tx, y), galley, WHITE);
                y += h + 4.;
                if toggle {
                    let a = hit(ui, boxat(tx, y, 122., 30.), "more bio");
                    text(
                        ui,
                        pos2(tx, y + 15.),
                        if p.expanded { "Show less" } else { "Read more" },
                        15.,
                        if a.hovered() { WHITE } else { CYAN },
                        "semibold",
                    );
                    if a.clicked() {
                        p.expanded = !p.expanded
                    }
                    y += 32.;
                }
            } else if p.background.is_some() {
                text(
                    ui,
                    pos2(tx, y + 13.),
                    "Looking up biography…",
                    16.,
                    DIM,
                    "body",
                );
                y += 34.;
            }
            source_links(ui, p, tx, y + if has_bio { 12. } else { 0. });
            y = (y + 52.).max(b.bottom()) + if has_bio { 45. } else { 32. };
            let heading = if p.unavailable || p.person.id.is_empty() {
                "Credited In"
            } else {
                "In Your Library"
            };
            text(ui, pos2(x, y), heading, 26., WHITE, "bold");
            y += 39.;
            if p.titles.is_empty() {
                let hint = if p.filmography.is_some() {
                    "Finding titles on Plex…"
                } else if p.unavailable || p.person.id.is_empty() {
                    "Plex couldn't load the filmography."
                } else {
                    "No matching movies or series on this server."
                };
                text(ui, pos2(x, y + 9.), hint, 16., DIM, "body");
                y += 30.;
            } else {
                let (n, w) = columns(width, if self.prefs.compact { 168. } else { 203. });
                let step = w * 1.5 + POSTER_CAPTION + 20.;
                for (i, t) in p.titles.iter().enumerate() {
                    let rect = boxat(
                        x + (i % n) as f32 * (w + 18.),
                        y + (i / n) as f32 * step,
                        w,
                        w * 1.5,
                    );
                    if card(ui, art, rect, t, false, ("filmography", &t.key)) {
                        let mut title = t.clone();
                        title.extra.clear();
                        open = Some(title);
                    }
                }
                y += p.titles.len().div_ceil(n) as f32 * step;
            }
            ui.set_min_height(y - top + 32.);
        });
        if dismiss {
            self.people.back();
        } else if let Some(t) = open {
            self.open(t)
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn only_accepts_plex_portraits_in_plain_or_sharded_paths() {
        for url in [
            "https://metadata-static.plex.tv/people/example.jpg",
            "https://metadata-static.plex.tv/a/people/example.jpg",
            "https://metadata-static.plex.tv/people/c/example.jpg",
            "https://metadata-static.plex.tv/4/people/face_2.jpeg",
        ] {
            assert!(is_plex_portrait(url));
            assert_eq!(thumbnail(&json!({"thumb":url})), url);
        }
        for url in [
            "https://metadata-static.plex.tv.invalid/people/p.jpg",
            "https://metadata-static.plex.tv/other/p.jpg",
            "https://metadata-static.plex.tv/people/../file",
            "https://metadata-static.plex.tv/people/p.jpg?src=https://invalid.example",
            "https://metadata-static.plex.tv/a/people/",
        ] {
            assert!(!is_plex_portrait(url));
        }
    }

    #[test]
    fn credits_and_plex_trailers() {
        let x = extras(&json!({
            "Role":[{"tag":"Jane","id":13,"role":"Anne","thumb":"/library/people/13/thumb"},{"tag":"Jane","id":13,"role":"Anne"}],
            "Director":[{"tag":"Carlos","filter":"director=22","thumb":"https://other.invalid/image"}],
            "Extras":{"Metadata":[{"title":"Making of","ratingKey":"7"},{"subtype":"trailer","title":"Trailer","ratingKey":"15","Media":[{"Part":[{"key":"/library/parts/17/file.mp4"}]}]}]}
        }));
        assert_eq!(x.credits.len(), 2);
        assert_eq!(x.credits[0].id, "13");
        assert_eq!(x.credits[1].id, "22");
        assert!(x.credits[1].thumb.is_empty());
        assert_eq!(x.trailer.unwrap().part, "/library/parts/17/file.mp4");
    }
    #[test]
    fn skips_invalid_person_paths_and_external_art() {
        let p =
            json!({"id":"../foo","filter":"actor=5/abc","thumb":"https://wrong.example/foo.jpg"});
        assert!(person_id(&p).is_empty());
        assert!(thumbnail(&p).is_empty());
    }
    #[test]
    fn avoids_unrelated_biographies_and_checks_imdb_identifier() {
        let pages = json!([{"title":"Jane","extract":"A historical village."},{"title":"Another Jane","extract":"An actor."},{"title":"Jane (actress)","extract":"A film actress."}]);
        assert_eq!(page_for(&pages, "Jane").unwrap()["title"], "Jane (actress)");
        let entity = json!({"claims":{"P345":[{"mainsnak":{"datavalue":{"value":"tt000"}}},{"mainsnak":{"datavalue":{"value":"nm011"}}}]}});
        assert_eq!(imdb_id(&entity).as_deref(), Some("nm011"));
    }
    #[test]
    fn only_uses_the_matching_person_for_profile_captions() {
        let p = Credit {
            id: "14".into(),
            name: "Jane".into(),
            role: "Ava".into(),
            thumb: String::new(),
        };
        let row = json!({"type":"movie","ratingKey":"10","Role":[{"tag":"Jane","id":13,"role":"Anne"},{"id":14,"role":"Rose"}]});
        assert_eq!(credited_title(&row, &p).caption(), "Rose");
        assert_eq!(
            credited_title(&json!({"Director":[{"tag":"Jane"}]}), &p).caption(),
            "Director"
        );
        assert_eq!(
            credited_title(&json!({"role":"Ellen"}), &p).caption(),
            "Ellen"
        );
        assert!(
            credited_title(&json!({"Role":[{"tag":"Jane","id":15,"role":"Sam"}]}), &p)
                .extra
                .is_empty()
        );
    }
    #[test]
    fn profile_can_always_show_the_verified_source_role() {
        let p = Credit {
            id: String::new(),
            name: "Rae".into(),
            role: "Jamie".into(),
            thumb: String::new(),
        };
        let t = Title {
            key: "9".into(),
            kind: "show".into(),
            ..Default::default()
        };
        let mut titles = vec![];
        credited_source(Some(&t), &p, &mut titles);
        credited_source(Some(&t), &p, &mut titles);
        assert_eq!(titles.len(), 1);
        assert_eq!(titles[0].caption(), "Jamie");
        assert!(t.extra.is_empty());
    }
    #[test]
    fn deduplicates_plex_credits_in_reverse_year_order() {
        let make = |k: &str, kind: &str, year| Title {
            key: k.into(),
            kind: kind.into(),
            year,
            ..Default::default()
        };
        let result = filmography(vec![
            make("2", "episode", 2026),
            make("3", "movie", 2013),
            make("3", "movie", 2013),
            make("1", "show", 2024),
        ]);
        assert_eq!(
            result.iter().map(|t| t.key.as_str()).collect::<Vec<_>>(),
            ["1", "3"]
        );
    }
}
