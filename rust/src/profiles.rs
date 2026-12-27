//! Saved Plex connections for one Windows user. Keep sign-in separate from
//! library navigation until a complete catalog is ready for the new identity.
use super::*;

#[derive(Clone, Serialize, Deserialize)]
struct Profile {
    server: Server,
    alias: String,
}

fn same(a: &Server, b: &Server) -> bool {
    a.id == b.id && a.base == b.base && a.token == b.token
}

#[derive(Default)]
pub(super) struct State {
    pub switching: bool,
    loaded: bool,
    items: Vec<Profile>,
    removing: Option<usize>,
    rename: Option<(usize, String)>,
    failed: bool,
}

impl State {
    fn load(&mut self, qa: bool) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        if qa {
            return;
        }
        let path = plex::dir().join("profiles.bin");
        if !path.exists() {
            return;
        }
        if let Some(items) = fs::read(path)
            .ok()
            .and_then(|b| plex::protect(&b, false).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
        {
            self.items = items;
        } else {
            // Don't overwrite protected data we could not read.
            self.failed = true;
        }
    }

    fn store(&self) -> plex::Result<()> {
        if self.failed {
            return Err("Couldn’t open saved profiles on this Windows account.");
        }
        let err = "Couldn’t save profiles on this PC.";
        let path = plex::dir().join("profiles.bin");
        let bytes = plex::protect(&serde_json::to_vec(&self.items).map_err(|_| err)?, true)?;
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&tmp, bytes)
            .and_then(|_| fs::rename(tmp, path))
            .map_err(|_| err)
    }

    fn add(&mut self, s: &Server) {
        if !self.items.iter().any(|p| same(&p.server, s)) {
            self.items.push(Profile {
                server: s.clone(),
                alias: String::new(),
            });
        }
    }

    fn remove(&mut self, s: &Server) {
        self.items.retain(|p| !same(&p.server, s));
    }
}

fn label(p: &Profile, index: usize) -> String {
    if p.alias.trim().is_empty() {
        format!("{}  ·  Profile {}", p.server.name, index + 1)
    } else {
        p.alias.clone()
    }
}

fn row(ui: &mut Ui, height: f32) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover())
        .0
}

impl Preview {
    pub(super) fn profile_connected(&mut self, s: &Server, fallback: bool) {
        let adding = self.profiles.switching;
        self.profiles.switching = false;
        self.profiles.removing = None;
        self.profiles.rename = None;
        if self.qa.is_some() {
            return;
        }
        let active = if fallback {
            self.preferred.as_ref().unwrap_or(s)
        } else {
            s
        };
        self.profiles.load(false);
        // Only adding another account deliberately retains the previous login.
        // An ordinary server edit must not leave the old credential behind.
        if let Some(old) = plex::saved() {
            if adding {
                self.profiles.add(&old);
            } else if !same(&old, active) {
                self.profiles.remove(&old);
            }
        }
        if adding || !self.profiles.items.is_empty() || plex::dir().join("profiles.bin").exists() {
            self.profiles.add(active);
            if let Err(e) = self.profiles.store() {
                self.notice = e.into();
            }
        }
        if let Err(e) = plex::save(active) {
            self.notice = e.into();
        }
    }

    pub(super) fn forget_profile(&mut self) {
        self.cache = Default::default();
        self.activity = Default::default();
        self.lists = Default::default();
        self.home = Default::default();
        self.profiles.load(self.qa.is_some());
        if let Some(s) = self.preferred.as_ref().or(self.server.as_ref()) {
            self.profiles.remove(s);
        }
        if self.qa.is_none() {
            plex::forget();
            if let Err(e) = self.profiles.store() {
                self.notice = e.into();
            }
        }
    }

    pub(super) fn profile_options(&mut self, ui: &mut Ui) {
        self.profiles.load(self.qa.is_some());
        let Some(active) = self.preferred.as_ref().or(self.server.as_ref()).cloned() else {
            return;
        };
        self.profiles.add(&active);
        self.profile_rows(ui, Some(&active));
    }

    fn profile_rows(&mut self, ui: &mut Ui, active: Option<&Server>) {
        let header = row(ui, 48.);
        settings::heading(ui, header.left_center(), "Saved profiles");
        if active.is_some()
            && !self.busy
            && !self.profiles.failed
            && action(
                ui,
                boxat(header.right() - 153., header.top() + 3., 153., 42.),
                "Add profile",
                LINK,
                true,
            )
        {
            self.clear_editor();
            self.profiles.switching = true;
            self.notice.clear();
            self.profiles.rename = None;
            self.profiles.removing = None;
        }
        ui.add_space(6.);
        if self.profiles.failed {
            ui.label("Windows couldn’t open your saved profiles.");
            return;
        }
        let mut switch = None;
        let mut remove = None;
        let mut save = None;
        for (i, p) in self.profiles.items.iter().enumerate() {
            let current = active.is_some_and(|s| same(s, &p.server));
            ui.push_id(("profile", i), |ui| {
                let b = row(ui, 66.);
                fill(
                    ui,
                    b,
                    12,
                    if current {
                        Color32::from_rgb(12, 39, 49)
                    } else {
                        PANEL
                    },
                );
                if let Some((idx, name)) = &mut self.profiles.rename
                    && *idx == i
                {
                    let edit = ui.put(
                        boxat(b.left() + 15., b.top() + 14., b.width() - 214., 38.),
                        TextEdit::singleline(name)
                            .font(font(16., "body"))
                            .char_limit(48)
                            .hint_text("Profile name"),
                    );
                    if action(
                        ui,
                        boxat(b.right() - 186., b.top() + 14., 84., 38.),
                        "Cancel",
                        "",
                        false,
                    ) {
                        self.profiles.rename = None;
                    } else if action(
                        ui,
                        boxat(b.right() - 94., b.top() + 14., 80., 38.),
                        "Save",
                        "",
                        true,
                    ) || (edit.lost_focus() && ui.input(|k| k.key_pressed(Key::Enter)))
                    {
                        save = self.profiles.rename.take();
                    }
                    return;
                }
                let x = b.left() + 18.;
                let y = b.center().y;
                if self.profiles.removing == Some(i) {
                    text(
                        ui,
                        pos2(x, y),
                        "Remove this saved sign-in?",
                        15.,
                        WHITE,
                        "semibold",
                    );
                    if action(
                        ui,
                        boxat(b.right() - 200., y - 19., 84., 38.),
                        "Cancel",
                        "",
                        false,
                    ) {
                        self.profiles.removing = None;
                    }
                    if action(
                        ui,
                        boxat(b.right() - 108., y - 19., 94., 38.),
                        "Remove",
                        "",
                        true,
                    ) {
                        remove = Some(i);
                    }
                    return;
                }
                lines(
                    ui,
                    pos2(x, y - 24.),
                    &label(p, i),
                    b.width() - 273.,
                    1,
                    16.,
                    WHITE,
                    "semibold",
                );
                lines(
                    ui,
                    pos2(x, y + 1.),
                    &p.server.name,
                    b.width() - 273.,
                    1,
                    14.,
                    DIM,
                    "body",
                );
                if current {
                    text(
                        ui,
                        pos2(b.right() - 230., y),
                        "In use",
                        14.,
                        CYAN,
                        "semibold",
                    );
                } else if !self.busy
                    && action(
                        ui,
                        boxat(b.right() - 247., y - 18., 85., 36.),
                        "Switch",
                        "",
                        false,
                    )
                {
                    switch = Some(p.server.clone());
                }
                if action(
                    ui,
                    boxat(b.right() - 154., y - 18., 94., 36.),
                    "Rename",
                    "",
                    false,
                ) {
                    self.profiles.rename = Some((i, p.alias.clone()));
                    self.profiles.removing = None;
                }
                if !current
                    && !self.busy
                    && tool(ui, pos2(b.right() - 29., y), CLOSE, "Remove profile", false)
                {
                    self.profiles.removing = Some(i);
                    self.profiles.rename = None;
                }
            });
            ui.add_space(5.);
        }
        if let Some(s) = switch {
            self.profiles.switching = true;
            self.connect(vec![s]);
        }
        let changed = save.is_some() || remove.is_some();
        if let Some((i, name)) = save {
            self.profiles.items[i].alias = name.trim().to_owned();
        }
        if let Some(i) = remove {
            self.profiles.items.remove(i);
            self.profiles.removing = None;
        }
        if changed
            && self.qa.is_none()
            && let Err(e) = self.profiles.store()
        {
            self.notice = e.into();
        }
    }

    pub(super) fn profile_dialog(&mut self, ctx: &Context) {
        if !self.profiles.switching {
            return;
        }
        let mut cancel = false;
        let profile_hint = "Choose the account in your browser, then select a server. \
            Your current library stays open until the new one is ready.";
        let modal = egui::Modal::new(Id::new("switch-profile"))
            .backdrop_color(Color32::from_black_alpha(185))
            .frame(
                egui::Frame::new()
                    .fill(INK)
                    .stroke(Stroke::new(1_f32, LINE))
                    .corner_radius(18)
                    .inner_margin(26),
            )
            .show(ctx, |ui| {
                ui.set_width(480.);
                let title = row(ui, 46.);
                settings::heading(
                    ui,
                    title.left_center(),
                    if self.server.is_some() {
                        "Connect a profile"
                    } else {
                        "Choose a profile"
                    },
                );
                if tool(
                    ui,
                    title.right_center() - vec2(16., 0.),
                    CLOSE,
                    "Close",
                    false,
                ) {
                    cancel = true;
                }
                ui.add_space(12.);
                if !self.pin.is_empty() {
                    ui.label(
                        RichText::new(
                            "Approve in your browser or enter this code at plex.tv/link.",
                        )
                        .font(font(16., "body"))
                        .color(DIM),
                    );
                    let b = row(ui, 85.);
                    center(ui, b.center(), &self.pin, 40., CYAN, "bold");
                    let b = row(ui, 44.);
                    if action(ui, b, "Open Plex again", LINK, false) && self.qa.is_none() {
                        plex::open_link(&self.pin);
                    }
                } else if self.busy {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("Connecting to Plex…").font(font(17., "semibold")));
                    });
                } else if !self.choices.is_empty() {
                    let mut select = None;
                    ScrollArea::vertical().max_height(280.).show(ui, |ui| {
                        for (i, c) in self.choices.iter().enumerate() {
                            let b = row(ui, 58.);
                            let a = hit(ui, b, ("choose-server", i));
                            fill(
                                ui,
                                b,
                                9,
                                if a.hovered() || a.has_focus() {
                                    RAISED
                                } else {
                                    PANEL
                                },
                            );
                            lines(
                                ui,
                                b.min + vec2(15., 16.),
                                &c.name,
                                b.width() - 122.,
                                1,
                                17.,
                                WHITE,
                                "semibold",
                            );
                            text(
                                ui,
                                b.right_center() - vec2(82., 0.),
                                if c.owned { "Owned" } else { "Shared" },
                                14.,
                                CYAN,
                                "semibold",
                            );
                            if a.clicked() {
                                select = Some(i);
                            }
                        }
                    });
                    if let Some(i) = select {
                        let choice = self.choices.swap_remove(i);
                        self.connect(choice.endpoints);
                    }
                } else if self.server.is_none() {
                    ScrollArea::vertical()
                        .max_height(290.)
                        .show(ui, |ui| self.profile_rows(ui, None));
                } else {
                    ui.label(
                        RichText::new(profile_hint)
                            .font(font(16., "body"))
                            .color(DIM),
                    );
                    ui.add_space(20.);
                    let b = row(ui, 46.);
                    if action(ui, b, "Sign in with Plex", LINK, true) && self.qa.is_none() {
                        self.signin();
                    }
                }
                if !self.notice.is_empty() {
                    ui.add_space(12.);
                    ui.label(
                        RichText::new(&self.notice)
                            .font(font(15., "body"))
                            .color(DIM),
                    );
                }
            });
        if cancel || modal.should_close() {
            self.cancel_job();
            self.choices.clear();
            self.profiles.switching = false;
        }
    }

    pub(super) fn saved_profiles_button(&mut self, ui: &Ui, b: Rect) {
        self.profiles.load(self.qa.is_some());
        if !self.profiles.items.is_empty() && action(ui, b, "Saved profiles", "", false) {
            self.profiles.switching = true;
            self.notice.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn server(token: &str) -> Server {
        Server {
            name: "Living room".into(),
            base: "https://local.test".into(),
            token: token.into(),
            id: "test".into(),
        }
    }
    #[test]
    fn two_accounts_can_share_a_server_and_forget_just_one() {
        let mut s = State::default();
        s.add(&server("a"));
        s.add(&server("b"));
        s.add(&server("a"));
        assert_eq!(s.items.len(), 2);
        s.remove(&server("a"));
        assert_eq!(s.items.len(), 1);
        assert!(same(&s.items[0].server, &server("b")));
    }
    #[test]
    fn aliases_are_private_to_the_windows_user() {
        let p = Profile {
            server: server("sensitive-placeholder"),
            alias: "Movie evenings".into(),
        };
        let clear = serde_json::to_vec(&p).unwrap();
        let blob = plex::protect(&clear, true).unwrap();
        assert!(!blob.windows(10).any(|w| w == b"sensitive-"));
        assert_eq!(plex::protect(&blob, false).unwrap(), clear);
    }
}
