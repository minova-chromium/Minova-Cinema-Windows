use super::*;

struct Placement {
    // Store absolute desktop pixels. The mini player can move to a display
    // with different DPI before the main window is restored.
    origin: Option<Pos2>,
    size: Vec2,
    maximized: bool,
}

impl Placement {
    fn capture(ctx: &Context) -> Self {
        let scale = ctx.pixels_per_point();
        ctx.input(|i| {
            let v = i.viewport();
            Self {
                origin: v.outer_rect.map(|r| r.min * scale),
                size: v.inner_rect.map_or(i.screen_rect.size(), |r| r.size()) * scale,
                maximized: v.maximized.unwrap_or(false),
            }
        })
    }
}

#[derive(Default)]
pub struct Popout {
    saved: Option<Placement>,
    pinned: bool,
    waiting: bool,
    anchor: Option<Pos2>,
}

impl Popout {
    pub fn active(&self) -> bool {
        self.saved.is_some()
    }

    pub fn enter(&mut self, ctx: &Context) {
        if self.active() {
            return;
        }
        let current = Placement::capture(ctx);
        let full = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        // Stay near the lower-right corner of the original window, including
        // monitors to the left of the primary display with negative origins.
        self.anchor = current.origin.map(|p| p + current.size);
        self.waiting = full || current.maximized;
        self.saved = Some(current);
        self.pinned = true;
        if full {
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
        } else if self.waiting {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
        } else {
            self.shrink(ctx);
        }
        ctx.request_repaint();
    }

    fn shrink(&self, ctx: &Context) {
        let size = vec2(512., 288.);
        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(320., 180.)));
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        if let Some(anchor) = self.anchor {
            let pos = anchor / ctx.pixels_per_point() - size - vec2(36., 76.);
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos));
        }
        ctx.send_viewport_cmd(ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop));
    }

    pub fn restore(&mut self, ctx: &Context) {
        let Some(saved) = self.saved.take() else {
            return;
        };
        ctx.send_viewport_cmd(ViewportCommand::WindowLevel(WindowLevel::Normal));
        if !self.waiting {
            let scale = ctx.pixels_per_point();
            ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(940., 600.)));
            if let Some(pos) = saved.origin {
                ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos / scale));
            }
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(saved.size / scale));
        }
        if saved.maximized {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
        }
        self.waiting = false;
        self.pinned = false;
        ctx.request_repaint();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        p: &mut video::Player,
        controls: bool,
        current: &Playback,
        restore_key: &str,
        markers: &markers::Markers,
    ) -> bool {
        let ctx = ui.ctx();
        if self.waiting {
            // Let Windows restore the underlying window before we measure it.
            // Fullscreen bounds are not the user's saved windowed dimensions.
            let mut normal = Placement::capture(ctx);
            if ctx.input(|i| i.viewport().fullscreen.unwrap_or(false)) {
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
            } else if normal.maximized {
                if let Some(saved) = &mut self.saved {
                    saved.maximized = true;
                }
                ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
            } else {
                normal.maximized = self.saved.as_ref().is_some_and(|s| s.maximized);
                self.saved = Some(normal);
                self.waiting = false;
                self.shrink(ctx);
            }
            ctx.request_repaint();
            return false;
        }
        if ctx.input(|i| {
            i.pointer.button_pressed(PointerButton::Extra1)
                || i.events.iter().any(|e| {
                    matches!(
                        e,
                        Event::Key {
                            key: Key::P | Key::Escape | Key::Backspace,
                            modifiers,
                            pressed: true,
                            repeat: false,
                            ..
                        } if !modifiers.ctrl && !modifiers.command && !modifiers.alt
                    )
                })
        }) {
            self.restore(ctx);
            return false;
        }
        let show = controls || p.paused || p.error || !p.ready;
        let mut video = r.shrink(7.);
        let labeled = r.width() >= 410.;
        let reserve = if labeled { 232. } else { 176. };
        if show {
            video.max.y = r.bottom() - 70.;
            video.min.y = r.top() + 42.;
            drag(
                ui,
                boxat(r.left() + 8., r.top() + 7., r.width() - reserve, 35.),
                "header",
            );
        }
        drag(ui, video, "picture");
        let mut exit = false;
        if show {
            let id = ui.id();
            let muted = p.get("mute") == "yes";
            let pin = if self.pinned { "Unpin" } else { "Keep on top" };
            let restore = format!("Return to player ({restore_key})");
            let mut buttons = Vec::with_capacity(8);
            if p.ready && !p.error {
                buttons.extend([
                    id.with("mini-play"),
                    id.with(("seek-ten", false)),
                    id.with(("seek-ten", true)),
                    id.with(("mini", if muted { "Unmute" } else { "Mute" })),
                ]);
            }
            buttons.extend([
                id.with(("mini", pin)),
                id.with(("mini", restore.as_str())),
                if labeled {
                    id.with("mini-library")
                } else {
                    id.with(("mini", "Back to library"))
                },
            ]);
            playback::navigate(ui, &buttons, false);
            let left = r.left();
            let right = r.right();
            let y = r.top() + 24.;
            fade(
                ui,
                boxat(left, r.top(), r.width(), 62.),
                Color32::from_black_alpha(222),
                CLEAR,
                false,
            );
            fade(
                ui,
                boxat(left, r.bottom() - 92., r.width(), 92.),
                CLEAR,
                Color32::from_black_alpha(245),
                false,
            );
            prism(ui, pos2(left + 23., y), 17.);
            text(
                ui,
                pos2(left + 40., y),
                if p.ready && !p.error && p.frames > 0 {
                    current.delivery_label()
                } else {
                    "Minova Cinema"
                },
                13.,
                if p.ready && !p.error && current.source == Source::DirectPlay {
                    TEAL
                } else {
                    WHITE
                },
                "semibold",
            );
            if mini_button(
                ui,
                pos2(right - reserve + 30., y),
                "\u{e718}",
                pin,
                self.pinned,
            ) {
                self.pinned = !self.pinned;
                let level = if self.pinned {
                    WindowLevel::AlwaysOnTop
                } else {
                    WindowLevel::Normal
                };
                ctx.send_viewport_cmd(ViewportCommand::WindowLevel(level));
            }
            if mini_button(ui, pos2(right - reserve + 68., y), FULL, &restore, false) {
                self.restore(ctx);
                return false;
            }
            if labeled {
                let b = Rect::from_center_size(pos2(right - 94., y), vec2(88., 32.));
                let a =
                    hit(ui, b, "mini-library").on_hover_text("Stop playback and return to library");
                fill(
                    ui,
                    b,
                    16,
                    if a.hovered() || a.has_focus() {
                        RAISED
                    } else {
                        Color32::from_black_alpha(140)
                    },
                );
                glyph(ui, b.left_center() + vec2(18., 0.), BACK, 14., WHITE);
                text(
                    ui,
                    b.left_center() + vec2(32., 0.),
                    "Library",
                    13.,
                    WHITE,
                    "semibold",
                );
                exit = a.clicked();
            } else {
                exit = mini_button(ui, pos2(right - 68., y), BACK, "Back to library", false);
            }
            fill(
                ui,
                boxat(right - 45., y - 9., 1., 18.),
                0,
                Color32::from_white_alpha(110),
            );
            if mini_button(
                ui,
                pos2(right - 24., y),
                CLOSE,
                "Close Minova Cinema",
                false,
            ) {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            if !p.ready || p.error {
                center(
                    ui,
                    r.center() - vec2(0., 8.),
                    if p.error {
                        "Playback unavailable"
                    } else {
                        "Opening video…"
                    },
                    15.,
                    WHITE,
                    "semibold",
                );
            }
            let y = r.bottom() - 27.;
            if p.ready && !p.error {
                let b = boxat(left + 15., r.bottom() - 58., r.width() - 30., 3.);
                timeline(ui, b, p, markers);
                let pt = pos2(left + 29., y);
                let a = hit(ui, Rect::from_center_size(pt, vec2(36., 36.)), "mini-play")
                    .on_hover_text(if p.paused { "Play" } else { "Pause" });
                ui.painter().circle_filled(
                    pt,
                    17.,
                    if a.hovered() || a.has_focus() {
                        WHITE
                    } else {
                        CYAN
                    },
                );
                glyph(ui, pt, if p.paused { PLAY } else { PAUSE }, 15., INK);
                if a.clicked() {
                    p.toggle()
                }
                if controls::seek_button(ui, pos2(left + 69., y), false, true) {
                    p.seek(p.position - 10.)
                }
                if controls::seek_button(ui, pos2(left + 106., y), true, true) {
                    p.seek(p.position + 10.)
                }
                let s = format!("{}  /  {}", clock(p.position), clock(p.duration));
                text(ui, pos2(left + 135., y), &s, 13., WHITE, "semibold");
                if mini_button(
                    ui,
                    pos2(right - 27., y),
                    if muted { MUTE } else { SOUND },
                    if muted { "Unmute" } else { "Mute" },
                    false,
                ) {
                    p.command(&["cycle", "mute"]);
                }
            }
        }
        resize(ui, r);
        exit
    }
}

fn timeline(ui: &Ui, b: Rect, p: &mut video::Player, markers: &markers::Markers) {
    let a = ui
        .interact(
            b.expand2(vec2(0., 8.)),
            Id::new("mini-seek"),
            Sense::click_and_drag(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    let time_at = |x: f32| ((x - b.left()) / b.width()).clamp(0., 1.) as f64 * p.duration;
    let mut time = p.position;
    if (a.hovered() || a.dragged() || a.drag_stopped())
        && let Some(pt) = ui.ctx().pointer_latest_pos()
    {
        let target = time_at(pt.x);
        let bubble = Rect::from_center_size(
            pos2(pt.x.clamp(b.left() + 36., b.right() - 36.), b.top() - 24.),
            vec2(72., 25.),
        );
        fill(ui, bubble, 8, PANEL);
        center(ui, bubble.center(), &clock(target), 13., WHITE, "semibold");
        if a.dragged() {
            time = target;
        }
        if (a.clicked() || a.drag_stopped()) && p.duration > 0. {
            time = target;
            p.seek(target);
        }
    }
    let fraction = (time / p.duration.max(0.01)).clamp(0., 1.) as f32;
    let played = Rect::from_min_size(b.min, vec2(b.width() * fraction, b.height()));
    fill(ui, b, 2, Color32::from_white_alpha(96));
    fill(ui, played, 2, CYAN);
    markers.timeline(ui, b, p.duration);
    ui.painter().circle_filled(
        played.right_center(),
        if a.dragged() || a.hovered() { 5. } else { 3. },
        CYAN,
    );
}

fn mini_button(ui: &Ui, p: Pos2, icon: &str, label: &str, active: bool) -> bool {
    let b = Rect::from_center_size(p, vec2(32., 32.));
    let a = hit(ui, b, ("mini", label)).on_hover_text(label);
    let hot = a.hovered() || a.has_focus();
    let bg = if hot && icon == CLOSE {
        Color32::from_rgb(190, 43, 59)
    } else if icon == CLOSE {
        Color32::from_rgba_unmultiplied(66, 20, 33, 180)
    } else if active {
        Color32::from_rgb(12, 65, 75)
    } else if hot {
        RAISED
    } else {
        Color32::from_black_alpha(90)
    };
    fill(ui, b, 16, bg);
    if a.has_focus() {
        border(ui, b, 16, CYAN);
    }
    glyph(ui, p, icon, 15., if active { CYAN } else { WHITE });
    a.clicked()
}

fn drag(ui: &Ui, r: Rect, id: &str) {
    let a = ui
        .interact(r, Id::new(("mini-drag", id)), Sense::drag())
        .on_hover_cursor(CursorIcon::Grab);
    if a.drag_started_by(PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

fn resize(ui: &Ui, r: Rect) {
    use ResizeDirection::*;
    let x = r.left();
    let y = r.top();
    let w = r.width();
    let h = r.height();
    let edge = 6.;
    let c = 11.;
    for (i, (b, dir, cursor)) in [
        (
            boxat(x + c, y, w - 2. * c, edge),
            North,
            CursorIcon::ResizeVertical,
        ),
        (
            boxat(x + c, y + h - edge, w - 2. * c, edge),
            South,
            CursorIcon::ResizeVertical,
        ),
        (
            boxat(x, y + c, edge, h - 2. * c),
            West,
            CursorIcon::ResizeHorizontal,
        ),
        (
            boxat(x + w - edge, y + c, edge, h - 2. * c),
            East,
            CursorIcon::ResizeHorizontal,
        ),
        (boxat(x, y, c, c), NorthWest, CursorIcon::ResizeNwSe),
        (
            boxat(x + w - c, y + h - c, c, c),
            SouthEast,
            CursorIcon::ResizeNwSe,
        ),
        (boxat(x, y + h - c, c, c), SouthWest, CursorIcon::ResizeNeSw),
        (boxat(x + w - c, y, c, c), NorthEast, CursorIcon::ResizeNeSw),
    ]
    .into_iter()
    .enumerate()
    {
        let a = ui
            .interact(b, Id::new(("mini-resize", i)), Sense::drag())
            .on_hover_cursor(cursor);
        if a.drag_started_by(PointerButton::Primary) {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::BeginResize(dir));
        }
    }
}
