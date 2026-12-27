//! Translate custom keys to the player's native actions before egui sees them.
//! Text entry, file and search shortcuts, and keyboard navigation stay unchanged.
use super::*;

const BINDINGS: &[(Key, &str)] = &[
    (Key::F, "Fullscreen"),
    (Key::P, "Pop out or restore"),
    (Key::M, "Mute"),
    (Key::A, "Audio"),
    (Key::T, "Subtitles"),
    (Key::E, "Episodes"),
    (Key::K, "Chapters"),
    (Key::H, "Continue elsewhere"),
    (Key::V, "Picture"),
    (Key::S, "Shadow detail"),
    (Key::I, "Playback info"),
    (Key::R, "Resync audio and video"),
    (Key::C, "Compare with original (hold)"),
];

const FIXED: &[(&str, &str)] = &[
    ("Search", "/   or   Ctrl+K   or   Ctrl+F"),
    ("Open a local file", "Ctrl+O"),
    ("Jump to a letter in the grid", "A–Z"),
    ("First or last grid item", "Home   /   End"),
    ("Toggle fullscreen", "F11"),
    ("Go back", "Esc   /   Backspace"),
    ("Play or pause", "Space   /   Enter"),
    ("Seek 10 seconds", "Left   /   Right"),
    ("Adjust volume", "Up   /   Down"),
    ("Navigate a menu", "Arrow keys"),
    ("Select a menu option", "Enter"),
];

#[derive(Default, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct Options(std::collections::BTreeMap<String, String>);

#[derive(Default)]
pub(super) struct State {
    pub(super) page: settings::Page,
    capture: Option<Key>,
    message: String,
    // Preserve the key-up event even if Ctrl or Alt was pressed in between.
    held: Vec<(Key, Key)>,
}

fn allowed(key: Key) -> bool {
    key.name().len() == 1 && key.name().as_bytes()[0].is_ascii_alphanumeric()
}
impl Options {
    pub(super) fn label(&self, default: Key) -> &'static str {
        self.binding(default).name()
    }

    fn binding(&self, default: Key) -> Key {
        self.0
            .get(default.name())
            .and_then(|v| Key::from_name(v))
            .filter(|&key| allowed(key))
            .unwrap_or(default)
    }

    fn set(&mut self, default: Key, key: Key) {
        if key == default {
            self.0.remove(default.name());
        } else {
            self.0.insert(default.name().into(), key.name().into());
        }
    }

    fn assign(&mut self, action: Key, key: Key) -> Option<&'static str> {
        let prior = self.binding(action);
        let conflict = BINDINGS
            .iter()
            .find(|&&(k, _)| k != action && self.binding(k) == key)
            .copied();
        if let Some((other, _)) = conflict {
            self.set(other, prior);
        }
        self.set(action, key);
        conflict.map(|(_, name)| name)
    }

    fn translate(&self, key: Key) -> Option<Key> {
        if self.0.is_empty() || !allowed(key) {
            return Some(key);
        }
        if let Some(&(canonical, _)) = BINDINGS.iter().find(|&&(k, _)| self.binding(k) == key) {
            Some(canonical)
        } else if BINDINGS.iter().any(|&(k, _)| k == key) {
            // The original shortcut no longer triggers this action.
            None
        } else {
            Some(key)
        }
    }
}

impl State {
    pub(super) fn cancel_capture(&mut self) {
        self.capture = None;
        self.message.clear();
    }

    fn player_keys(&mut self, options: &Options, raw: &mut RawInput) {
        if !raw.focused {
            self.held.clear();
        }
        raw.events.retain_mut(|event| {
            let Event::Key {
                key,
                modifiers,
                pressed,
                ..
            } = event
            else {
                return true;
            };
            if !*pressed {
                if let Some(index) = self.held.iter().position(|(k, _)| *k == *key) {
                    *key = self.held.swap_remove(index).1;
                } else if self.held.iter().any(|(_, logical)| *logical == *key) {
                    // A second, displaced key must not clear the held comparison.
                    return false;
                }
                return true;
            }
            if modifiers.ctrl || modifiers.command || modifiers.alt || !allowed(*key) {
                return true;
            }
            let Some(target) = options.translate(*key) else {
                return false;
            };
            if *key != target {
                if !self.held.iter().any(|(k, _)| *k == *key) {
                    self.held.push((*key, target));
                }
                *key = target;
            }
            true
        });
    }

    fn capture_key(&mut self, options: &mut Options, raw: &mut RawInput) -> bool {
        let Some(action) = self.capture else {
            return false;
        };
        let mut changed = false;
        if !raw.focused {
            self.cancel_capture();
            return false;
        }
        raw.events.retain(|event| match event {
            Event::Key {
                key,
                modifiers,
                pressed: true,
                repeat: false,
                ..
            } => {
                if self.capture.is_some() {
                    if *key == Key::Escape {
                        self.cancel_capture();
                    } else if modifiers.ctrl
                        || modifiers.command
                        || modifiers.alt
                        || modifiers.shift
                        || !allowed(*key)
                    {
                        self.message = "Press a single letter or number. Esc cancels.".into();
                    } else {
                        let previous = options.binding(action);
                        let swapped = options.assign(action, *key);
                        self.cancel_capture();
                        if let Some(name) = swapped {
                            self.message =
                                format!("Swapped keys. {name} now uses {}.", previous.name());
                        }
                        changed = previous != *key;
                    }
                }
                false
            }
            Event::Key { pressed: true, .. } | Event::Text(_) => false,
            _ => true,
        });
        changed
    }
}

impl Preview {
    pub(super) fn remap_shortcuts(&mut self, ctx: &Context, raw: &mut RawInput) -> bool {
        if self.current.is_some() {
            self.shortcuts.player_keys(&self.prefs.shortcuts, raw);
            return false;
        }
        self.shortcuts.held.clear();
        if self.shortcuts.capture.is_none() {
            return false;
        }
        if self.tab != Tab::Settings || self.shortcuts.page != settings::Page::Shortcuts {
            self.shortcuts.cancel_capture();
            return false;
        }
        if self.shortcuts.capture_key(&mut self.prefs.shortcuts, raw) && self.qa.is_none() {
            self.prefs.write();
        }
        ctx.request_repaint_after(Duration::from_millis(250));
        true
    }

    pub(super) fn shortcut_options(&mut self, ui: &mut Ui) {
        let w = ui.available_width();
        let row = |ui: &mut Ui, h: f32| ui.allocate_exact_size(vec2(w, h), Sense::hover()).0;
        let head = row(ui, 75.);
        settings::heading(ui, head.min + vec2(0., 19.), "Player shortcuts");
        let reset = boxat(head.right() - 165., head.top(), 165., 40.);
        if action(ui, reset, "Restore defaults", "", false) {
            self.shortcuts.cancel_capture();
            self.prefs.shortcuts = Options::default();
            self.shortcuts.message = "Default shortcuts restored.".into();
            if self.qa.is_none() {
                self.prefs.write();
            }
        }
        let hint = if !self.shortcuts.message.is_empty() {
            &self.shortcuts.message
        } else if self.shortcuts.capture.is_some() {
            "Press a letter or number. Esc cancels."
        } else {
            "Select a key to change it. Choosing a key in use swaps the two shortcuts."
        };
        lines(ui, head.min + vec2(0., 47.), hint, w, 1, 14., DIM, "body");
        for &(key, name) in BINDINGS {
            let r = row(ui, 52.);
            let active = self.shortcuts.capture == Some(key);
            let button = Rect::from_center_size(r.right_center() - vec2(62., 0.), vec2(124., 36.));
            text(ui, r.left_center(), name, 16., WHITE, "semibold");
            let input = hit(ui, button, ("binding", key));
            input.widget_info(|| {
                WidgetInfo::labeled(
                    WidgetType::Button,
                    true,
                    format!("{name}, {}", self.prefs.shortcuts.label(key)),
                )
            });
            let hovered = input.hovered() || input.has_focus();
            fill(
                ui,
                button,
                10,
                if active {
                    CYAN
                } else if hovered {
                    RAISED
                } else {
                    PANEL
                },
            );
            border(ui, button, 10, if hovered || active { CYAN } else { LINE });
            let current = self.prefs.shortcuts.binding(key);
            center(
                ui,
                button.center(),
                if active {
                    "Press a key"
                } else {
                    current.name()
                },
                15.,
                if active {
                    INK
                } else if current != key {
                    CYAN
                } else {
                    WHITE
                },
                "semibold",
            );
            if active {
                text(
                    ui,
                    button.left_center() - vec2(99., 0.),
                    "Esc to cancel",
                    14.,
                    DIM,
                    "body",
                );
            } else if current != key {
                text(
                    ui,
                    button.left_center() - vec2(96., 0.),
                    &format!("Default  {}", key.name()),
                    14.,
                    DIM,
                    "body",
                );
            }
            if input.clicked() {
                self.shortcuts.cancel_capture();
                if !active {
                    self.shortcuts.capture = Some(key);
                }
                ui.scroll_to_rect(r, Some(Align::Center));
            }
            fill(ui, boxat(r.left(), r.bottom() - 1., w, 1.), 0, LINE);
        }
        ui.add_space(24.);
        let hdr = row(ui, 46.);
        settings::heading(ui, hdr.min + vec2(0., 19.), "Navigation and fixed keys");
        for &(name, keys) in FIXED {
            let r = row(ui, 40.);
            text(ui, r.left_center(), name, 15., DIM, "body");
            let width = ui
                .painter()
                .layout_no_wrap(keys.into(), font(14., "semibold"), WHITE)
                .size()
                .x
                + 24.;
            let b =
                Rect::from_center_size(r.right_center() - vec2(width / 2., 0.), vec2(width, 28.));
            fill(ui, b, 7, PANEL);
            center(ui, b.center(), keys, 14., WHITE, "semibold");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overrides_persist_without_duplicates() {
        let mut o = Options::default();
        o.assign(Key::C, Key::Z);
        assert_eq!(o.translate(Key::Z), Some(Key::C));
        assert_eq!(o.translate(Key::C), None);
        assert!(o.assign(Key::M, Key::Z).is_some());
        let serialized = serde_json::to_string(&o).unwrap();
        let restored: Options = serde_json::from_str(&serialized).unwrap();
        assert_eq!(restored.translate(Key::Z), Some(Key::M));
        assert_eq!(restored.translate(Key::M), Some(Key::C));
        assert_eq!(restored.translate(Key::Escape), Some(Key::Escape));
    }
    #[test]
    fn capture_is_scoped_and_cancelable() {
        let mut state = State {
            capture: Some(Key::P),
            ..Default::default()
        };
        let mut options = Options::default();
        for (key, modifiers, active) in [
            (Key::O, Modifiers::CTRL, true),
            (Key::Enter, Modifiers::NONE, true),
            (Key::Escape, Modifiers::NONE, false),
        ] {
            let mut raw = RawInput::default();
            raw.events.push(Event::Key {
                key,
                modifiers,
                pressed: true,
                repeat: false,
                physical_key: None,
            });
            raw.events.push(Event::Text("ignored".into()));
            assert!(!state.capture_key(&mut options, &mut raw));
            assert!(raw.events.is_empty());
            assert_eq!(state.capture.is_some(), active);
            assert!(options.0.is_empty());
        }
    }

    #[test]
    fn release_survives_modifier_changes() {
        let mut o = Options::default();
        o.assign(Key::C, Key::Z);
        let mut state = State::default();
        let mut raw = RawInput::default();
        for (pressed, modifiers, expected) in [
            (true, Modifiers::NONE, Key::C),
            (false, Modifiers::CTRL, Key::C),
            (true, Modifiers::CTRL, Key::Z),
        ] {
            raw.events = vec![Event::Key {
                key: Key::Z,
                pressed,
                physical_key: None,
                repeat: false,
                modifiers,
            }];
            state.player_keys(&o, &mut raw);
            assert!(matches!(raw.events[0],Event::Key{key,..} if key==expected));
        }
    }
}
