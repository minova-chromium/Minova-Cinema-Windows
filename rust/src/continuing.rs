//! Local visibility controls leave the Plex watch history and resume points intact.
use super::*;

fn scope(server: &Server) -> String {
    offline::digest(&["continue", &server.base, &server.token])
}

pub(super) fn identifier(server: &Server, item: &Title) -> Option<String> {
    let key = if item.show_key.is_empty() {
        &item.key
    } else {
        &item.show_key
    };
    if key.is_empty() {
        return None;
    }
    let connection = scope(server);
    let id = offline::digest(&[&connection, key]);
    Some(format!("{connection}.{id}"))
}

pub(super) fn visible(hidden: &[String], server: Option<&Server>, item: &Title) -> bool {
    hidden.is_empty()
        || server
            .and_then(|s| identifier(s, item))
            .is_none_or(|id| !hidden.contains(&id))
}

pub(super) fn hidden_count(hidden: &[String], server: &Server) -> usize {
    let connection = scope(server);
    hidden
        .iter()
        .filter(|id| id.starts_with(&connection))
        .count()
}

pub(super) fn restore(hidden: &mut Vec<String>, server: &Server) {
    let connection = scope(server);
    hidden.retain(|id| !id.starts_with(&connection));
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Restart,
    Series,
    Hide,
    Dismiss,
    AddToList,
}

pub(super) struct Selection {
    action: Action,
    title: Title,
}

// Plex puts both partially watched items and brand-new next episodes here.
// Present that distinction before someone clicks the card.
pub(super) fn status(t: &Title) -> String {
    if t.offset > 0. {
        let left = t.duration - t.offset;
        if left > 0. && left.is_finite() {
            let minutes = (left / 60.).ceil() as u64;
            return format!("Resume  ·  {minutes} min left");
        }
        return "Resume".into();
    }
    if t.kind == "episode" {
        if t.episode == 0 {
            "Up next".into()
        } else {
            format!("Up next  ·  S{} E{}", t.season, t.episode)
        }
    } else {
        "Play".into()
    }
}

pub(super) fn menu(ui: &Ui, b: Rect, t: &Title, resume: bool) -> Option<Selection> {
    let c = b.right_top() + vec2(if !resume && t.watched { -55. } else { -25. }, 25.);
    let r = Rect::from_center_size(c, vec2(36., 36.));
    // Register the hit target even before hover so the first press cannot
    // accidentally select the larger Play target drawn underneath.
    let a = hit(ui, r, ("card-actions", &t.key));
    a.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "More options"));
    let secondary = ui.rect_contains_pointer(b) && ui.input(|i| i.pointer.secondary_clicked());
    let popup = a.id.with("menu");
    if secondary {
        ui.memory_mut(|m| m.open_popup(popup));
        ui.ctx().request_repaint();
        // Consume this click before the popup starts closing on outside clicks.
        return None;
    }
    let opened = ui.memory(|m| m.is_popup_open(popup));
    if opened && (ui.input(|i| i.raw_scroll_delta != Vec2::ZERO) || !ui.is_rect_visible(r)) {
        ui.memory_mut(|m| m.close_popup());
        return None;
    }
    if !ui.rect_contains_pointer(b) && !opened && !a.has_focus() && !a.clicked() {
        return None;
    }
    let hot = opened || a.hovered() || a.has_focus();
    ui.painter().circle_filled(
        c,
        17.,
        if hot {
            WHITE
        } else {
            Color32::from_black_alpha(195)
        },
    );
    for dx in [-6., 0., 6.] {
        ui.painter()
            .circle_filled(c + vec2(dx, 0.), 1.8, if hot { INK } else { WHITE });
    }
    if a.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup));
    }
    let side = if c.y + 220. > ui.ctx().screen_rect().bottom() {
        AboveOrBelow::Above
    } else {
        AboveOrBelow::Below
    };
    popup_above_or_below_widget(
        ui,
        popup,
        &a,
        side,
        PopupCloseBehavior::CloseOnClick,
        |ui| {
            ui.set_width(268.);
            ui.spacing_mut().item_spacing.y = 2.;
            let mut selected = None;
            for (action, icon, label) in [
                (Action::Restart, "\u{e72c}", "Play from beginning"),
                (Action::Series, TV, "Go to series"),
                (Action::Hide, "\u{ed1a}", "Hide from Continue Watching"),
                (Action::Dismiss, "\u{e738}", "Not interested"),
                (Action::AddToList, "\u{e710}", "Add to list"),
            ] {
                if match action {
                    Action::Series => !resume || t.show_key.is_empty(),
                    Action::Restart | Action::Hide => !resume,
                    Action::Dismiss => resume,
                    Action::AddToList => false,
                } {
                    continue;
                }
                let (row, response) = ui.allocate_exact_size(vec2(268., 42.), Sense::click());
                let response = response.on_hover_cursor(CursorIcon::PointingHand);
                let active = response.hovered() || response.has_focus();
                if active {
                    fill(ui, row, 8, RAISED);
                }
                glyph(
                    ui,
                    row.left_center() + vec2(21., 0.),
                    icon,
                    16.,
                    if active { CYAN } else { DIM },
                );
                text(
                    ui,
                    row.left_center() + vec2(43., 0.),
                    label,
                    15.,
                    WHITE,
                    "semibold",
                );
                if response.clicked() {
                    selected = Some(Selection {
                        action,
                        title: t.clone(),
                    });
                }
            }
            selected
        },
    )
    .flatten()
}

impl Preview {
    pub(super) fn handle_selection(&mut self, selection: Selection) {
        let t = selection.title;
        match selection.action {
            Action::Dismiss => self.dismiss_recommendation(&t),
            Action::AddToList => self.edit_lists(t),
            Action::Restart => self.play_from_start(t),
            Action::Series => {
                if let Some(show) = self.lib.shows.iter().find(|s| s.key == t.show_key) {
                    self.open(show.clone());
                } else {
                    self.notice = "This series is no longer available on this server.".into();
                }
            }
            Action::Hide => {
                if let Some(id) = self.preferred.as_ref().and_then(|s| identifier(s, &t))
                    && !self.prefs.hidden.contains(&id)
                {
                    self.prefs.hidden.push(id);
                    if self.qa.is_none() {
                        self.prefs.write();
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_episode_and_partial_resume_have_distinct_status() {
        let mut item = Title {
            kind: "episode".into(),
            season: 2,
            episode: 3,
            duration: 2700.,
            ..Default::default()
        };
        assert_eq!(status(&item), "Up next  ·  S2 E3");
        item.offset = 1981.5;
        assert_eq!(status(&item), "Resume  ·  12 min left");
        item.offset = 2699.;
        assert_eq!(status(&item), "Resume  ·  1 min left");
        item.duration = 0.;
        assert_eq!(status(&item), "Resume");
    }

    #[test]
    fn overflow_and_its_menu_do_not_start_the_underlying_video() {
        let ctx = Context::default();
        style(&ctx);
        let b = boxat(100., 100., 300., 169.);
        let button = b.right_top() + vec2(-25., 25.);
        let item = Title {
            key: "movie".into(),
            kind: "movie".into(),
            ..Default::default()
        };
        let frame = |pos: Pos2, press: Option<bool>| {
            let mut input = RawInput::default();
            input.events.push(Event::PointerMoved(pos));
            if let Some(pressed) = press {
                input.events.push(Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
            let mut result = None;
            let _ = ctx.run(input, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    assert!(!hit(ui, b, "play").clicked());
                    result = menu(ui, b, &item, true);
                });
            });
            result
        };
        frame(button, None);
        frame(button, Some(true));
        frame(button, Some(false));
        assert!(ctx.memory(|m| m.any_popup_open()));
        let restart = button + vec2(0., 45.);
        frame(restart, None);
        frame(restart, Some(true));
        let result = frame(restart, Some(false));
        assert!(result.is_some_and(|s| s.action == Action::Restart));
        assert!(!ctx.memory(|m| m.any_popup_open()));
    }
    fn server(base: &str, token: &str) -> Server {
        Server {
            base: base.into(),
            token: token.into(),
            id: "pc".into(),
            name: "Plex".into(),
        }
    }
    #[test]
    fn hide_follows_the_series_and_restore_only_affects_current_connection() {
        let s = server("server-one", "user-one");
        let account = server("server-one", "user-two");
        let other = server("server-two", "user-one");
        let episode = Title {
            kind: "episode".into(),
            key: "101".into(),
            show_key: "99".into(),
            ..Default::default()
        };
        let next = Title {
            key: "102".into(),
            ..episode.clone()
        };
        let movie = Title {
            key: "98".into(),
            kind: "movie".into(),
            ..Default::default()
        };
        let mut hidden = vec![identifier(&s, &episode).unwrap()];
        assert!(!visible(&hidden, Some(&s), &next));
        assert!(visible(&hidden, Some(&s), &movie));
        assert!(visible(&hidden, Some(&account), &next));
        assert!(visible(&hidden, Some(&other), &next));
        assert!(!hidden[0].contains(&s.token));
        hidden.push(identifier(&account, &movie).unwrap());
        assert_eq!(hidden_count(&hidden, &s), 1);
        restore(&mut hidden, &s);
        assert!(visible(&hidden, Some(&s), &next));
        assert!(!visible(&hidden, Some(&account), &movie));
    }
}
