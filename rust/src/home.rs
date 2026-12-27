//! Local Home preferences. Hiding recommendations never mutates Plex.
use super::*;

const ROWS: [&str; 9] = [
    "Top Rated",
    "New Releases",
    "From Your Watchlist",
    "Because you watched",
    "Recently Added",
    "More from favorite genres",
    "Hidden Gems",
    "Watch Again",
    "Explore Your Library",
];

fn row_id(label: &str) -> &str {
    if label.starts_with("Because you watched ") {
        ROWS[3]
    } else if label.starts_with("More ") && label.ends_with(" for You") {
        ROWS[5]
    } else {
        label
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Options {
    order: Vec<String>,
    hidden: Vec<String>,
    pub dismissed: Vec<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            order: ROWS.iter().map(|r| r.to_string()).collect(),
            hidden: vec![],
            dismissed: vec![],
        }
    }
}

impl Options {
    pub fn visible(&self, label: &str) -> bool {
        !self.hidden.iter().any(|r| r == row_id(label))
    }
    pub fn arrange<T>(&self, rows: &mut Vec<(String, Vec<T>)>) {
        rows.retain(|(n, items)| !items.is_empty() && self.visible(n));
        rows.sort_by_key(|(name, _)| {
            self.order
                .iter()
                .position(|r| r == row_id(name))
                .unwrap_or(usize::MAX)
        });
    }

    fn normalize(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.order
            .retain(|n| ROWS.contains(&n.as_str()) && seen.insert(n.clone()));
        self.order.extend(
            ROWS.iter()
                .filter(|r| !seen.contains(**r))
                .map(|r| r.to_string()),
        );
    }
}

#[derive(Default)]
pub(super) struct State {
    last_surprise: String,
    backdrop: String,
    previous: String,
    changed: Option<Instant>,
    page: Option<Id>,
    page_changed: Option<Instant>,
}

impl State {
    pub fn fade_page(&mut self, ui: &Ui, body: Rect, page: Id) {
        if self.page.replace(page).is_some_and(|old| old != page) {
            self.page_changed = Some(Instant::now());
        }
        if let Some(start) = self.page_changed {
            let duration = ui.style().animation_time.clamp(0., 0.2);
            let elapsed = start.elapsed().as_secs_f32();
            if elapsed < duration {
                let remaining = 1. - elapsed / duration;
                fill(ui, body, 0, INK.gamma_multiply(0.7 * remaining * remaining));
                ui.ctx().request_repaint();
            } else {
                self.page_changed = None;
            }
        }
    }

    // Crossfade when Plex has supplied a new backdrop.
    pub fn transition(&mut self, path: &str) -> (&str, f32) {
        if path != self.backdrop {
            self.previous = std::mem::replace(&mut self.backdrop, path.into());
            self.changed = Some(Instant::now());
        }
        let alpha = if self.previous.is_empty() {
            1.
        } else {
            self.changed
                .map_or(1., |time| (time.elapsed().as_secs_f32() / 0.26).min(1.))
        };
        (&self.previous, alpha)
    }

    pub fn surprise(
        &mut self,
        lib: &Library,
        tab: Tab,
        prefs: &Options,
        server: Option<&Server>,
    ) -> Option<Title> {
        let mut active = std::collections::HashSet::new();
        for t in &lib.ongoing {
            active.insert(&t.key);
            active.insert(&t.show_key);
        }
        let mut choices: Vec<_> = lib
            .movies
            .iter()
            .chain(&lib.shows)
            .filter(|t| match tab {
                Tab::Movies => t.kind == "movie",
                Tab::Series => t.kind == "show",
                _ => true,
            })
            .filter(|t| {
                !t.key.is_empty()
                    && !active.contains(&t.key)
                    && continuing::visible(&prefs.dismissed, server, t)
            })
            .collect();
        if choices.iter().any(|t| !t.watched && t.offset == 0.) {
            choices.retain(|t| !t.watched && t.offset == 0.);
        }
        if choices.len() > 1 {
            choices.retain(|t| t.key != self.last_surprise);
        }
        if choices.is_empty() {
            return None;
        }
        let mut seed = [0; 8];
        let _ = getrandom::getrandom(&mut seed);
        let t = choices[(u64::from_ne_bytes(seed) % choices.len() as u64) as usize];
        self.last_surprise.clone_from(&t.key);
        Some(t.clone())
    }
}

impl Preview {
    pub(super) fn dismiss_recommendation(&mut self, t: &Title) {
        if let Some(id) = self
            .preferred
            .as_ref()
            .or(self.server.as_ref())
            .and_then(|s| continuing::identifier(s, t))
            && !self.prefs.home.dismissed.contains(&id)
        {
            self.prefs.home.dismissed.push(id);
            if self.qa.is_none() {
                self.prefs.write();
            }
            self.reset_discovery();
        }
    }

    pub(super) fn home_options(&mut self, ui: &mut Ui) {
        let opts = &mut self.prefs.home;
        opts.normalize();
        let hidden = self
            .preferred
            .as_ref()
            .or(self.server.as_ref())
            .map_or(0, |s| continuing::hidden_count(&opts.dismissed, s));
        let (r, _) = ui.allocate_exact_size(
            vec2(ui.available_width(), 88. + 44. * ROWS.len() as f32 + 75.),
            Sense::hover(),
        );
        let x = r.left();
        let y = r.top();
        let right = r.right();
        settings::heading(ui, pos2(x, y + 15.), "Customize Home");
        lines(
            ui,
            pos2(x, y + 40.),
            "Choose and reorder rows below Continue Watching and Top Picks for You.",
            r.width(),
            2,
            15.,
            DIM,
            "body",
        );
        let mut changed = false;
        let mut swap = None;
        for (i, name) in opts.order.iter().enumerate() {
            let b = boxat(x, y + 88. + 44. * i as f32, r.width(), 42.);
            if !ui.is_rect_visible(b) {
                continue;
            }
            let on = opts.visible(name);
            let area = Rect::from_min_max(b.min, b.max - vec2(98., 0.));
            let a = hit(ui, area, ("home-row", name));
            a.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, on, name));
            if a.has_focus() || a.hovered() {
                fill(ui, area, 8, PANEL);
            }
            let check =
                Rect::from_center_size(area.left_center() + vec2(17., 0.), Vec2::splat(21.));
            if on {
                fill(ui, check, 5, CYAN);
                glyph(ui, check.center(), CHECK, 13., INK);
            } else {
                border(ui, check, 5, DIM);
            }
            text(
                ui,
                b.left_center() + vec2(45., 0.),
                name,
                16.,
                if on { WHITE } else { DIM },
                "semibold",
            );
            if a.clicked() {
                if on {
                    opts.hidden.push(name.clone())
                } else {
                    opts.hidden.retain(|n| n != name)
                }
                changed = true;
            }
            if i > 0
                && tool(
                    ui,
                    pos2(right - 68., b.center().y),
                    "\u{e70e}",
                    &format!("Move {name} up"),
                    false,
                )
            {
                swap = Some((i, i - 1));
            }
            if i + 1 < ROWS.len()
                && tool(
                    ui,
                    pos2(right - 21., b.center().y),
                    "\u{e70d}",
                    &format!("Move {name} down"),
                    false,
                )
            {
                swap = Some((i, i + 1));
            }
        }
        if let Some((from, to)) = swap {
            opts.order.swap(from, to);
            changed = true;
        }
        if action(
            ui,
            boxat(right - 155., y - 4., 155., 39.),
            "Reset layout",
            "",
            false,
        ) {
            opts.order = Options::default().order;
            opts.hidden.clear();
            changed = true;
        }
        let p = pos2(x, r.bottom() - 43.);
        lines(
            ui,
            p - vec2(0., 19.),
            &format!("Not interested  ·  {hidden} hidden on this server"),
            r.width() - 168.,
            1,
            16.,
            WHITE,
            "semibold",
        );
        lines(
            ui,
            p + vec2(0., 6.),
            "Your library and Plex watch history stay unchanged.",
            r.width() - 168.,
            2,
            14.,
            DIM,
            "body",
        );
        if hidden > 0
            && action(
                ui,
                boxat(right - 155., p.y - 18., 155., 39.),
                "Restore titles",
                RELOAD,
                false,
            )
            && let Some(s) = self.preferred.as_ref().or(self.server.as_ref())
        {
            continuing::restore(&mut opts.dismissed, s);
            changed = true;
        }
        if changed {
            self.reset_discovery();
            if self.qa.is_none() {
                self.prefs.write();
            }
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changing_anchors_and_favorite_genres_respect_saved_row_choices() {
        let mut o = Options {
            order: vec![ROWS[5].into(), ROWS[5].into(), "Unknown".into()],
            hidden: vec![ROWS[3].into()],
            ..Default::default()
        };
        o.normalize();
        assert_eq!(o.order.len(), ROWS.len());
        let mut rows = vec![
            ("New Releases".into(), vec![1]),
            ("More Action for You".into(), vec![2]),
            ("Because you watched A".into(), vec![3]),
        ];
        o.arrange(&mut rows);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].0, "More Action for You");
        assert!(!o.visible("Because you watched B"));
    }

    #[test]
    fn surprise_favors_fresh_titles_and_never_chooses_an_active_show() {
        let item = |key: &str| Title {
            key: key.into(),
            kind: "show".into(),
            ..Default::default()
        };
        let mut lib = Library {
            shows: vec![item("1"), item("2"), item("3")],
            ..Default::default()
        };
        lib.ongoing.push(Title {
            show_key: "1".into(),
            ..item("10")
        });
        let mut s = State::default();
        let mut pick = || {
            s.surprise(&lib, Tab::Series, &Options::default(), None)
                .unwrap()
                .key
        };
        let (a, b) = (pick(), pick());
        assert_ne!(a, b);
        assert!(a != "1" && b != "1");
    }
}
