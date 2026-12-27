//! Local lists use server metadata keys. Never serialize media URLs, paths or account tokens.
use super::*;
use std::collections::{BTreeMap, VecDeque};

#[derive(Default, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct Options(BTreeMap<String, Vec<List>>);

#[derive(Default, Serialize, Deserialize)]
struct List {
    name: String,
    playlist: bool,
    items: Vec<Member>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Member {
    key: String,
    kind: String,
    name: String,
    extra: String,
    season: u64,
    episode: u64,
    show_key: String,
}

impl Member {
    fn new(t: &Title) -> Self {
        Self {
            key: t.key.clone(),
            kind: t.kind.clone(),
            name: t.name.clone(),
            extra: t.extra.clone(),
            season: t.season,
            episode: t.episode,
            show_key: t.show_key.clone(),
        }
    }
    fn matches(&self, t: &Title) -> bool {
        self.kind == t.kind && self.key == t.key
    }
    fn resolve(&self, lib: &Library, episodes: &[Title]) -> Option<Title> {
        match self.kind.as_str() {
            "movie" => lib.movies.iter().find(|t| self.matches(t)).cloned(),
            "show" => lib.shows.iter().find(|t| self.matches(t)).cloned(),
            "episode" => lib
                .ongoing
                .iter()
                .chain(episodes)
                .find(|t| self.matches(t))
                .cloned()
                .or_else(|| {
                    // Plex loads the authoritative episode and its streams on play.
                    let show = lib.shows.iter().find(|s| s.key == self.show_key)?;
                    Some(Title {
                        key: self.key.clone(),
                        kind: self.kind.clone(),
                        name: self.name.clone(),
                        extra: self.extra.clone(),
                        season: self.season,
                        episode: self.episode,
                        show_key: self.show_key.clone(),
                        poster: show.poster.clone(),
                        ..Default::default()
                    })
                }),
            _ => None,
        }
    }
}
impl List {
    fn toggle(&mut self, t: &Title) -> bool {
        if let Some(i) = self.items.iter().position(|m| m.matches(t)) {
            self.items.remove(i);
            false
        } else {
            self.items.push(Member::new(t));
            true
        }
    }
    fn category(&self) -> &'static str {
        if self.playlist {
            "Playlist"
        } else {
            "Collection"
        }
    }
}

fn scope(s: &Server) -> String {
    offline::digest(&["my-lists", &s.base, &s.token])
}

#[derive(Default)]
struct Editor {
    target: Option<usize>,
    item: Option<Title>,
    name: String,
    playlist: bool,
    confirm_delete: bool,
    focus: bool,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) filters: [library::Filters; 2],
    pub(super) visible: bool,
    active: Option<usize>,
    editor: Option<Editor>,
    queue: VecDeque<Title>,
    playing: Option<Member>,
}

impl State {
    pub(super) fn modal(&self) -> bool {
        self.editor.is_some()
    }
    pub(super) fn reset_navigation(&mut self) {
        self.active = None;
        self.visible = false;
        self.editor = None;
        self.stop();
        self.filters = Default::default();
    }
    pub(super) fn back(&mut self) -> bool {
        self.active.take().is_some()
    }
    pub(super) fn stop(&mut self) {
        self.queue.clear();
        self.playing = None;
    }
    fn step(&mut self) -> Option<Title> {
        let t = self.queue.pop_front();
        self.playing = t.as_ref().map(Member::new);
        t
    }
    fn finished(&mut self, t: &Title) -> bool {
        // A series entry plays its next episode, then progresses to the next list entry.
        if self.playing.take().is_some_and(|p| {
            p.matches(t) || (p.kind == "show" && t.kind == "episode" && p.key == t.show_key)
        }) {
            return true;
        }
        self.stop();
        false
    }
}

fn label(t: &Title, protect: bool) -> String {
    if editions::protected(t, protect) {
        editions::masked(t).name
    } else {
        t.name.clone()
    }
}

fn button(ui: &mut Ui, caption: &str, primary: bool) -> bool {
    let c = if primary { INK } else { WHITE };
    ui.add(
        Button::new(RichText::new(caption).font(font(15., "semibold")).color(c))
            .min_size(vec2(106., 38.))
            .corner_radius(10)
            .fill(if primary { CYAN } else { RAISED }),
    )
    .clicked()
}

impl Preview {
    fn list_scope(&self) -> Option<String> {
        self.preferred.as_ref().or(self.server.as_ref()).map(scope)
    }

    pub(super) fn advance_list(&mut self, t: &Title) -> bool {
        if !self.lists.finished(t) {
            return false;
        }
        if let Some(next) = self.lists.step() {
            self.play(next);
        } else {
            self.notice = "Playlist finished.".into();
        }
        true
    }

    pub(super) fn edit_lists(&mut self, item: Title) {
        if !matches!(item.kind.as_str(), "movie" | "show" | "episode")
            || item.key.parse::<u64>().is_err()
        {
            self.notice = "Choose a movie, series or episode from this server.".into();
            return;
        }
        self.lists.editor = Some(Editor {
            item: Some(item),
            ..Default::default()
        });
    }

    pub(super) fn list_dialog(&mut self, ctx: &Context) {
        let Some(mut edit) = self.lists.editor.take() else {
            return;
        };
        let Some(key) = self.list_scope() else { return };
        let lists = self.prefs.lists.0.entry(key).or_default();
        let mut close = false;
        let mut changed = false;
        let modal = Modal::new(Id::new("local-list-dialog"))
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1_f32, LINE))
                    .corner_radius(20)
                    .inner_margin(24),
            )
            .backdrop_color(Color32::from_black_alpha(192))
            .show(ctx, |ui| {
                ui.set_width(448.);
                ui.spacing_mut().item_spacing = vec2(10., 10.);
                let heading = if edit.confirm_delete {
                    "Delete list?"
                } else if edit.target.is_some() {
                    "Edit list"
                } else if edit.item.is_some() {
                    "Add to list"
                } else {
                    "Create a list"
                };
                ui.label(RichText::new(heading).font(font(27., "bold")));
                if edit.confirm_delete {
                    ui.label(
                        RichText::new(format!(
                            "Delete “{}” from this PC? This leaves your Plex library unchanged.",
                            edit.name
                        ))
                        .color(DIM)
                        .font(font(16., "body")),
                    );
                    ui.horizontal(|ui| {
                        if button(ui, "Delete list", true)
                            && let Some(i) = edit.target
                            && i < lists.len()
                        {
                            lists.remove(i);
                            self.lists.active = None;
                            changed = true;
                        }
                        close = button(ui, "Cancel", false);
                    });
                    return;
                }
                if let Some(t) = &edit.item {
                    ui.add(
                        Label::new(
                            RichText::new(label(t, self.prefs.spoilers))
                                .font(font(16., "semibold"))
                                .color(CYAN),
                        )
                        .truncate(),
                    );
                    if !lists.is_empty() {
                        let mut toggle = None;
                        ScrollArea::vertical()
                            .id_salt("pick-a-list")
                            .max_height((ctx.screen_rect().height() - 444.).clamp(92., 200.))
                            .show(ui, |ui| {
                                for (i, list) in lists.iter().enumerate() {
                                    let on = list.items.iter().any(|m| m.matches(t));
                                    let (r, a) =
                                        ui.allocate_exact_size(vec2(440., 42.), Sense::click());
                                    fill(
                                        ui,
                                        r,
                                        9,
                                        if a.hovered() || a.has_focus() {
                                            RAISED
                                        } else {
                                            INK
                                        },
                                    );
                                    glyph(
                                        ui,
                                        r.left_center() + vec2(21., 0.),
                                        if on { CHECK } else { "\u{e710}" },
                                        15.,
                                        if on { CYAN } else { DIM },
                                    );
                                    lines(
                                        ui,
                                        r.left_top() + vec2(43., 10.),
                                        &list.name,
                                        281.,
                                        1,
                                        16.,
                                        WHITE,
                                        "semibold",
                                    );
                                    text(
                                        ui,
                                        r.right_center() - vec2(99., 0.),
                                        list.category(),
                                        14.,
                                        DIM,
                                        "body",
                                    );
                                    if a.on_hover_text(if on {
                                        "Remove from list"
                                    } else {
                                        "Add to list"
                                    })
                                    .clicked()
                                    {
                                        toggle = Some(i);
                                    }
                                }
                            });
                        if let Some(i) = toggle {
                            let added = lists[i].toggle(t);
                            self.notice = format!(
                                "{} “{}”.",
                                if added { "Added to" } else { "Removed from" },
                                lists[i].name
                            );
                            changed = true;
                        }
                        ui.separator();
                        ui.label(RichText::new("Create a new list").font(font(16., "semibold")));
                    }
                }
                let field = ui.add(
                    TextEdit::singleline(&mut edit.name)
                        .hint_text("List name")
                        .char_limit(48)
                        .desired_width(428.)
                        .margin(10.)
                        .font(font(16., "body")),
                );
                if std::mem::take(&mut edit.focus) {
                    field.request_focus();
                }
                ui.horizontal(|ui| {
                    ui.style_mut().override_font_id = Some(font(15., "semibold"));
                    ui.spacing_mut().interact_size.y = 34.;
                    ui.selectable_value(&mut edit.playlist, false, "Collection");
                    ui.selectable_value(&mut edit.playlist, true, "Playlist");
                });
                let name = edit.name.trim().to_owned();
                let duplicate = lists.iter().enumerate().any(|(i, l)| {
                    Some(i) != edit.target && l.name.to_lowercase() == name.to_lowercase()
                });
                let note = if duplicate {
                    "This list name is already in use."
                } else if edit.playlist {
                    "Play these titles in order. A series plays one episode."
                } else {
                    "Group your favorites on this PC for this Plex server."
                };
                ui.label(
                    RichText::new(note)
                        .font(font(14., "body"))
                        .color(if duplicate { Color32::LIGHT_RED } else { DIM }),
                );
                ui.horizontal(|ui| {
                    let valid = !name.is_empty() && !duplicate;
                    let submit = ui
                        .add_enabled_ui(valid, |ui| {
                            button(
                                ui,
                                if edit.target.is_some() {
                                    "Save changes"
                                } else if edit.item.is_some() {
                                    "Create and add"
                                } else {
                                    "Create list"
                                },
                                true,
                            )
                        })
                        .inner;
                    if valid
                        && (submit || field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
                    {
                        if let Some(i) = edit.target {
                            if let Some(list) = lists.get_mut(i) {
                                list.name = name.to_owned();
                                list.playlist = edit.playlist;
                                changed = true;
                            }
                        } else {
                            lists.push(List {
                                name: name.clone(),
                                playlist: edit.playlist,
                                items: edit.item.as_ref().map(Member::new).into_iter().collect(),
                            });
                            self.notice = format!("Created “{name}”.");
                            changed = true;
                        }
                    }
                    close = button(ui, "Cancel", false);
                    if let Some(i) = edit.target
                        && button(ui, "Delete…", false)
                        && let Some(list) = lists.get(i)
                    {
                        edit.confirm_delete = true;
                        edit.name = list.name.clone();
                    }
                });
            });
        if changed {
            if self.qa.is_none() {
                self.prefs.write();
            }
        } else if !close && !modal.should_close() {
            self.lists.editor = Some(edit);
        }
    }

    pub(super) fn my_lists(&mut self, ui: &mut Ui, r: Rect) {
        let Some(scope) = self.list_scope() else {
            return;
        };
        let lists = self.prefs.lists.0.entry(scope).or_default();
        let y = r.top() - 36.;
        if action(
            ui,
            boxat(r.right() - 137., y - 19., 137., 38.),
            "New list",
            "\u{e710}",
            false,
        ) {
            self.lists.editor = Some(Editor {
                focus: true,
                ..Default::default()
            });
        }
        ui.painter().text(
            pos2(r.right(), r.top() - 90.),
            Align2::RIGHT_CENTER,
            "Saved on this PC",
            font(15., "semibold"),
            DIM,
        );
        let Some(index) = self.lists.active.filter(|i| *i < lists.len()) else {
            if lists.is_empty() {
                let c = r.center();
                center(
                    ui,
                    c - vec2(0., 38.),
                    "Keep favorites together",
                    26.,
                    WHITE,
                    "bold",
                );
                center(
                    ui,
                    c,
                    "Choose Add to list on a movie, series or episode.",
                    16.,
                    DIM,
                    "body",
                );
                if action(
                    ui,
                    Rect::from_center_size(c + vec2(0., 61.), vec2(180., 42.)),
                    "Create a list",
                    "\u{e710}",
                    true,
                ) {
                    self.lists.editor = Some(Editor {
                        focus: true,
                        ..Default::default()
                    });
                }
                return;
            }
            let mut inner = browse::sub(ui, r);
            browse::scroll("my-lists").show(&mut inner, |ui| {
                for (i, list) in lists.iter().enumerate() {
                    let (b, a) = ui.allocate_exact_size(vec2(r.width() - 14., 80.), Sense::click());
                    fill(
                        ui,
                        b,
                        14,
                        if a.hovered() || a.has_focus() {
                            RAISED
                        } else {
                            PANEL
                        },
                    );
                    glyph(
                        ui,
                        b.left_center() + vec2(34., 0.),
                        if list.playlist { PLAY } else { FOLDER },
                        22.,
                        CYAN,
                    );
                    lines(
                        ui,
                        b.left_top() + vec2(70., 12.),
                        &list.name,
                        b.width() - 150.,
                        1,
                        19.,
                        WHITE,
                        "semibold",
                    );
                    let n = list.items.len();
                    text(
                        ui,
                        b.left_center() + vec2(70., 17.),
                        &format!(
                            "{}  ·  {n} {}",
                            list.category(),
                            if n == 1 { "title" } else { "titles" }
                        ),
                        15.,
                        DIM,
                        "body",
                    );
                    glyph(ui, b.right_center() - vec2(32., 0.), "\u{e76c}", 16., DIM);
                    if a.clicked() {
                        self.lists.active = Some(i);
                    }
                    ui.add_space(7.);
                }
            });
            return;
        };
        let list = &mut lists[index];
        if tool(
            ui,
            r.left_top() + vec2(20., 24.),
            BACK,
            "Back to My lists",
            false,
        ) {
            self.lists.back();
            return;
        }
        lines(
            ui,
            r.left_top() + vec2(52., 5.),
            &list.name,
            r.width() - 366.,
            1,
            26.,
            WHITE,
            "bold",
        );
        if action(
            ui,
            boxat(r.right() - 111., r.top() + 5., 111., 38.),
            "Edit list",
            "\u{e70f}",
            false,
        ) {
            self.lists.editor = Some(Editor {
                target: Some(index),
                name: list.name.clone(),
                playlist: list.playlist,
                focus: true,
                ..Default::default()
            });
        }
        let playable = |m: &Member| m.resolve(&self.lib, &self.episodes);
        if list.playlist
            && !list.items.is_empty()
            && action(
                ui,
                boxat(r.right() - 250., r.top() + 5., 127., 38.),
                "Play all",
                PLAY,
                true,
            )
        {
            self.lists.queue = list.items.iter().filter_map(playable).collect();
            if let Some(t) = self.lists.step() {
                self.play(t);
            } else {
                self.notice = "No available titles in this playlist.".into();
            }
            return;
        }
        if list.items.is_empty() {
            center(
                ui,
                r.center(),
                "Use Add to list on any title to fill this list.",
                17.,
                DIM,
                "body",
            );
            return;
        }
        let area = boxat(r.left(), r.top() + 59., r.width(), r.height() - 59.);
        let mut inner = browse::sub(ui, area);
        let mut open = None;
        let mut remove = None;
        let mut swap = None;
        let n = list.items.len();
        browse::scroll(("local-list", index)).show_rows(&mut inner, 89., n, |ui, range| {
            for i in range {
                let item = &list.items[i];
                let t = playable(item);
                let (b, _) = ui.allocate_exact_size(vec2(area.width() - 14., 89.), Sense::hover());
                let content = Rect::from_min_max(b.min, b.max - vec2(143., 0.));
                let a = hit(ui, content, ("my-list-row", index, i));
                fill(
                    ui,
                    b,
                    12,
                    if a.hovered() || a.has_focus() {
                        RAISED
                    } else {
                        PANEL
                    },
                );
                text(
                    ui,
                    b.left_center() + vec2(13., 0.),
                    &(i + 1).to_string(),
                    15.,
                    DIM,
                    "semibold",
                );
                if let Some(t) = t {
                    let cover = boxat(b.left() + 52., b.top() + 7., 50., 75.);
                    if let Some(art) = self.art.as_mut()
                        && !t.poster.is_empty()
                        && let Some(tex) = art.get(&t.poster, 160)
                    {
                        picture(ui, cover, &tex, 7);
                    }
                    lines(
                        ui,
                        b.left_top() + vec2(120., 16.),
                        &label(&t, self.prefs.spoilers),
                        content.width() - 123.,
                        1,
                        18.,
                        WHITE,
                        "semibold",
                    );
                    lines(
                        ui,
                        b.left_top() + vec2(120., 48.),
                        &t.caption(),
                        content.width() - 123.,
                        1,
                        15.,
                        DIM,
                        "body",
                    );
                    if a.clicked() {
                        open = Some(t);
                    }
                } else {
                    text(
                        ui,
                        b.left_center() + vec2(120., 0.),
                        "No longer available",
                        16.,
                        DIM,
                        "body",
                    );
                }
                {
                    // A non-allocating child keeps row stride exact for show_rows.
                    let mut controls =
                        ui.new_child(UiBuilder::new().id_salt(("arrange", index, i)).max_rect(b));
                    let ui = &mut controls;
                    let c = b.right_center() - vec2(24., 0.);
                    if i > 0 && tool(ui, c - vec2(86., 0.), "\u{e70e}", "Move up", false) {
                        swap = Some((i, i - 1));
                    }
                    if i + 1 < n && tool(ui, c - vec2(43., 0.), "\u{e70d}", "Move down", false) {
                        swap = Some((i, i + 1));
                    }
                    if tool(ui, c, CLOSE, "Remove from this list", false) {
                        remove = Some(i);
                    }
                }
            }
        });
        if let Some(i) = remove {
            list.items.remove(i);
        } else if let Some((a, b)) = swap {
            list.items.swap(a, b);
        }
        if (remove.is_some() || swap.is_some()) && self.qa.is_none() {
            self.prefs.write();
        }
        if let Some(t) = open {
            if t.kind == "episode" {
                self.play(t);
            } else {
                self.open(t);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn title(key: &str, kind: &str) -> Title {
        Title {
            key: key.into(),
            name: "Original".into(),
            kind: kind.into(),
            part: "/private-file".into(),
            poster: "/private-art".into(),
            ..Default::default()
        }
    }

    #[test]
    fn local_lists_round_trip_without_tokens_or_media_paths() {
        let server = Server {
            token: "private-token".into(),
            base: "private-endpoint".into(),
            id: "123".into(),
            name: "server".into(),
        };
        let key = scope(&server);
        assert_ne!(
            key,
            scope(&Server {
                token: "another".into(),
                ..server.clone()
            })
        );
        assert_ne!(
            key,
            scope(&Server {
                base: "another".into(),
                ..server
            })
        );
        let mut list = List {
            name: "Friday".into(),
            playlist: true,
            ..Default::default()
        };
        let t = title("32", "movie");
        assert!(list.toggle(&t));
        assert!(!list.toggle(&t));
        assert!(list.items.is_empty());
        list.toggle(&t);
        let mut storage = Options::default();
        storage.0.insert(key.clone(), vec![list]);
        let json = serde_json::to_string(&storage).unwrap();
        assert!(!json.contains("private-"));
        let storage: Options = serde_json::from_str(&json).unwrap();
        let list = &storage.0[&key][0];
        assert_eq!(list.name, "Friday");
        assert!(list.playlist);
        let lib = Library {
            movies: vec![Title {
                name: "Renamed".into(),
                ..t
            }],
            ..Default::default()
        };
        assert_eq!(list.items[0].resolve(&lib, &[]).unwrap().name, "Renamed");
        assert!(list.items[0].resolve(&Library::default(), &[]).is_none());
    }

    #[test]
    fn playlist_follows_series_episode_then_stops_after_the_final_item() {
        let mut state = State::default();
        state
            .queue
            .extend([title("1", "show"), title("2", "episode")]);
        assert_eq!(state.step().unwrap().key, "1");
        assert!(state.finished(&Title {
            show_key: "1".into(),
            ..title("100", "episode")
        }));
        assert_eq!(state.step().unwrap().key, "2");
        assert!(state.finished(&title("2", "episode")));
        assert!(state.step().is_none());
        assert!(!state.finished(&title("2", "episode")));
    }

    #[test]
    fn stale_or_interrupted_playlist_never_advances_unrelated_playback() {
        let mut state = State::default();
        state
            .queue
            .extend([title("1", "movie"), title("2", "movie")]);
        state.step();
        assert!(!state.finished(&title("3", "movie")));
        assert!(state.step().is_none());
        state
            .queue
            .extend([title("4", "movie"), title("5", "movie")]);
        state.step();
        state.stop();
        assert!(!state.finished(&title("4", "movie")));
        assert!(state.step().is_none());
    }
}
