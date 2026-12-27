use super::*;
use crate::details::pill;

// Draw an eclipse in the window's coordinate space. Nothing from a movie
// catalogue or external image service is needed before Plex is connected.
fn horizon(ui: &Ui, r: Rect) {
    let (w, h) = (r.width(), r.height());
    let origin = r.min + vec2(w * 0.96, h * 1.05);
    let radius = (w * 0.48).min(h * 0.81);
    let light = Vec2::angled(-2.16);
    let sun = origin + light * radius;
    let painter = ui.painter();

    fade(
        ui,
        r,
        Color32::from_rgb(6, 14, 30),
        Color32::from_rgb(2, 5, 12),
        false,
    );
    // A soft glow over a fixed star field keeps the artwork stable on input.
    let mut seed = 41_u32;
    let mut sample = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / (1 << 24) as f32
    };
    for _ in 0..490 {
        let p = r.min + vec2(w * sample(), h * sample());
        if (p - origin).length_sq() < radius * radius {
            continue;
        }
        let magnitude = sample().powi(5);
        let tint = Color32::from_white_alpha((37. + 126. * magnitude) as u8);
        painter.circle_filled(p, 0.45 + 0.68 * magnitude, tint);
    }

    // Concentric rings create a thin illuminated limb. Vary the light
    // direction around the surface so the crescent goes from blue to mint.
    let rings = [
        (0.0, [2, 4, 9], 255),
        (0.71, [3, 7, 15], 255),
        (0.9, [5, 16, 33], 255),
        (0.968, [9, 41, 79], 255),
        (0.991, [11, 107, 197], 255),
        (0.998, [46, 204, 255], 255),
        (1.0, [215, 251, 255], 255),
        (1.003, [87, 220, 255], 248),
        (1.011, [31, 159, 255], 234),
        (1.04, [11, 110, 229], 198),
        (1.13, [9, 77, 169], 150),
        (1.38, [8, 41, 108], 100),
        (1.85, [3, 26, 75], 0),
    ];
    let mut mesh = Mesh::default();
    let stride = rings.len() as u32;
    for i in 0..=172 {
        let unit = Vec2::angled(std::f32::consts::TAU * i as f32 / 172.);
        let intensity = unit.dot(light).max(0.).powi(4);
        let mint = (unit.x + 0.6).clamp(0., 1.);
        for (j, (scale, rgb, a)) in rings.iter().enumerate() {
            let channel = |c: u8, base: f32| (base + (c as f32 - base) * intensity) as u8;
            let col = Color32::from_rgba_unmultiplied(
                channel(rgb[0], 2.),
                channel(rgb[1], 5.).saturating_add((mint * intensity * rgb[1] as f32 * 0.4) as u8),
                channel(rgb[2], 12.),
                *a,
            );
            let n = mesh.vertices.len() as u32;
            mesh.colored_vertex(origin + unit * (*scale * radius), col);
            if i > 0 && j > 0 {
                mesh.add_triangle(n - stride - 1, n - 1, n);
                mesh.add_triangle(n - stride - 1, n, n - stride);
            }
        }
    }
    painter.add(Shape::mesh(mesh));

    // The white glint and the two very thin blue diffraction rays share
    // the same point on the edge at every aspect ratio.
    for (width, height, color) in [
        (
            0.28,
            0.28,
            Color32::from_rgba_unmultiplied(69, 214, 255, 140),
        ),
        (0.065, 0.065, Color32::from_white_alpha(205)),
        (0.55, 0.003, Color32::from_white_alpha(188)),
        (
            0.25,
            0.009,
            Color32::from_rgba_unmultiplied(77, 202, 255, 136),
        ),
        (0.016, 0.016, Color32::WHITE),
    ] {
        let mut m = Mesh::default();
        m.colored_vertex(sun, color);
        for i in 0..=48 {
            let u = Vec2::angled(std::f32::consts::TAU * i as f32 / 48.);
            m.colored_vertex(sun + vec2(u.x * width, u.y * height) * radius, CLEAR);
            if i > 0 {
                m.add_triangle(0, i, i + 1)
            }
        }
        painter.add(Shape::mesh(m));
    }
    let ink = Color32::from_rgb(4, 8, 17);
    fill(ui, boxat(r.left(), r.top(), w * 0.31, h), 0, ink);
    fade(
        ui,
        boxat(r.left() + w * 0.31, r.top(), w * 0.3, h),
        ink,
        CLEAR,
        true,
    );
}

impl Preview {
    pub(super) fn welcome(&mut self, ui: &mut Ui, r: Rect) {
        horizon(ui, r);
        let w = r.width();
        let h = r.height();
        let x = r.left() + (w * 0.087).min(194.);
        let width = (w * 0.415).clamp(365., 490.);
        let logo_y = r.top() + (h * 0.105).clamp(64., 122.);
        let size = (w * 0.119).clamp(123., 172.);
        picture(
            ui,
            boxat(x - size * 0.056, logo_y - size * 0.19, size, size * 0.38),
            &self.logo,
            0,
        );

        let top = logo_y + 72.;
        let room = (r.bottom() - top - 80.).max(330.);
        let origin = |size: f32| top + ((room - size) * 0.46).max(0.);
        let heading = |ui: &Ui, y: f32, s: &str| {
            let size = (width * 0.095).min(44.);
            let natural = ui
                .painter()
                .layout_no_wrap(s.to_owned(), font(size, "bold"), WHITE)
                .size()
                .x;
            text(
                ui,
                pos2(x, y + 24.),
                s,
                size * (width / natural).min(1.),
                WHITE,
                "bold",
            );
        };

        if !self.pin.is_empty() {
            let y = origin(272.);
            heading(ui, y, "Link this PC");
            lines(
                ui,
                pos2(x, y + 63.),
                "Approve in your browser or enter this code at plex.tv/link on your phone.",
                width,
                2,
                17.,
                DIM,
                "body",
            );
            let n = self.pin.chars().count() as f32;
            let cell = ((width + 10.) / n - 10.).min(66.);
            for (i, c) in self.pin.chars().enumerate() {
                let b = boxat(x + i as f32 * (cell + 10.), y + 130., cell, 72.);
                fill(ui, b, 13, PANEL);
                border(ui, b, 13, LINE);
                center(ui, b.center(), &c.to_string(), 35., CYAN, "bold");
            }
            if pill(
                ui,
                boxat(x, y + 230., 217., 48.),
                "Open Plex again",
                LINK,
                true,
            ) && self.qa.is_none()
            {
                plex::open_link(&self.pin);
            }
            if pill(
                ui,
                boxat(x + 229., y + 230., 116., 48.),
                "Cancel",
                "",
                false,
            ) || ui.input(|i| i.key_pressed(Key::Escape))
            {
                self.cancel_job();
            }
        } else if !self.choices.is_empty() {
            let list_h = (self.choices.len() as f32 * 62.).min((room - 155.).clamp(124., 314.));
            let y = origin(list_h + 152.);
            heading(ui, y, "Choose your server");
            let panel = boxat(x, y + 76., width, list_h);
            let mut list = ui.new_child(UiBuilder::new().max_rect(panel));
            list.set_clip_rect(panel.intersect(ui.clip_rect()));
            list.spacing_mut().item_spacing.y = 6.;
            let mut selected = None;
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .id_salt("servers")
                .show(&mut list, |ui| {
                    for (i, c) in self.choices.iter().enumerate() {
                        let (b, a) = ui.allocate_exact_size(
                            vec2(ui.available_width() - 12., 56.),
                            Sense::click(),
                        );
                        let a = a.on_hover_cursor(CursorIcon::PointingHand);
                        let label = if c.owned { "Owned" } else { "Shared" };
                        a.widget_info(|| {
                            WidgetInfo::labeled(
                                WidgetType::Button,
                                true,
                                format!("{} · {label}", c.name),
                            )
                        });
                        if a.gained_focus() {
                            a.scroll_to_me(None);
                        }
                        let hot = a.hovered() || a.has_focus();
                        fill(ui, b, 12, if hot { RAISED } else { PANEL });
                        glyph(ui, b.left_center() + vec2(25., 0.), TV, 19., CYAN);
                        lines(
                            ui,
                            b.min + vec2(48., 16.),
                            &c.name,
                            b.width() - 160.,
                            1,
                            16.,
                            WHITE,
                            "semibold",
                        );
                        text(
                            ui,
                            b.right_center() - vec2(98., 0.),
                            label,
                            14.,
                            if c.owned { TEAL } else { DIM },
                            "semibold",
                        );
                        glyph(
                            ui,
                            b.right_center() - vec2(24., 0.),
                            NEXT,
                            13.,
                            if hot { CYAN } else { DIM },
                        );
                        if a.clicked() {
                            selected = Some(i);
                        }
                    }
                });
            if let Some(i) = selected {
                let choice = self.choices.swap_remove(i);
                self.connect(choice.endpoints);
            }
            if pill(
                ui,
                boxat(x, panel.bottom() + 21., 118., 46.),
                "Back",
                BACK,
                false,
            ) {
                self.back()
            }
        } else if self.busy {
            let y = origin(170.);
            heading(ui, y, "Connecting to Plex");
            let t = ui.input(|i| i.time) as f32;
            for i in 0..3 {
                let brightness = ((t * 5. - i as f32 * 0.9).cos() + 1.) * 0.36 + 0.28;
                ui.painter().circle_filled(
                    pos2(x + 5. + 18. * i as f32, y + 77.),
                    4.,
                    CYAN.gamma_multiply(brightness),
                );
            }
            ui.ctx().request_repaint_after(Duration::from_millis(32));
            if pill(ui, boxat(x, y + 121., 123., 48.), "Cancel", "", false) {
                self.cancel_job()
            }
        } else if self.manual {
            let y = origin(301.);
            heading(ui, y, "Connect manually");
            text(ui, pos2(x, y + 80.), "Plex server", 15., DIM, "semibold");
            let next = field(
                ui,
                boxat(x, y + 98., width, 46.),
                "http://server:32400",
                &mut self.host,
                false,
                false,
            );
            let reuse = self
                .preferred
                .as_ref()
                .is_some_and(|s| plex::can_reuse(&self.host, s));
            let label = if reuse {
                "Plex token · optional"
            } else {
                "Plex token · required"
            };
            text(ui, pos2(x, y + 173.), label, 15., DIM, "semibold");
            let enter = field(
                ui,
                boxat(x, y + 191., width, 46.),
                if reuse {
                    "Leave blank to use your saved token"
                } else {
                    "X-Plex-Token"
                },
                &mut self.token,
                true,
                next,
            );
            if pill(ui, boxat(x, y + 266., 165., 48.), "Connect", LINK, true) || enter {
                match plex::manual_server(&self.host, &self.token, self.preferred.as_ref()) {
                    Ok(server) => {
                        self.token.clear();
                        self.connect(vec![server]);
                    }
                    Err(e) => self.notice = e.into(),
                }
            }
            if pill(
                ui,
                boxat(x + 178., y + 266., 124., 48.),
                "Back",
                BACK,
                false,
            ) {
                self.back()
            }
        } else {
            let y = origin(243.);
            heading(ui, y, "Start watching");
            lines(
                ui,
                pos2(x, y + 65.),
                "Sign in through your browser to watch Plex or open a video from this PC.",
                width.min(410.),
                2,
                18.,
                DIM,
                "body",
            );
            let primary = width.min(404.) - 166.;
            if pill(
                ui,
                boxat(x, y + 145., primary, 52.),
                "Sign in with Plex",
                LINK,
                true,
            ) {
                self.signin()
            }
            if pill(
                ui,
                boxat(x + primary + 12., y + 145., 154., 52.),
                "Open file",
                FOLDER,
                false,
            ) {
                self.pick()
            }
            let b = boxat(x, y + 211., 169., 40.);
            let a = hit(ui, b, "manual");
            let color = if a.hovered() || a.has_focus() {
                WHITE
            } else {
                CYAN
            };
            text(
                ui,
                b.left_center(),
                "Connect manually",
                15.,
                color,
                "semibold",
            );
            glyph(ui, b.left_center() + vec2(140., 1.), NEXT, 11., color);
            self.saved_profiles_button(ui, boxat(b.right() + 14., b.top(), 160., 40.));
            if a.clicked() {
                // Only populate the address. Reuse of the encrypted credential
                // is decided at submission, after validating the edited origin.
                self.preferred = self.qa.is_none().then(plex::saved).flatten();
                self.host = self
                    .preferred
                    .as_ref()
                    .map(plex::editable_address)
                    .unwrap_or_default();
                self.token.clear();
                self.manual = true;
                self.notice.clear();
            }
        }
    }
}
