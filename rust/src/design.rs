use eframe::egui::*;
use std::sync::Arc;
pub const INK: Color32 = Color32::from_rgb(6, 9, 16);
pub const PANEL: Color32 = Color32::from_rgb(21, 32, 45);
pub const RAISED: Color32 = Color32::from_rgb(36, 52, 68);
pub const LINE: Color32 = Color32::from_rgb(44, 59, 75);
pub const DIM: Color32 = Color32::from_rgb(161, 179, 196);
pub const WHITE: Color32 = Color32::from_rgb(245, 249, 252);
pub const CYAN: Color32 = Color32::from_rgb(25, 221, 222);
pub const TEAL: Color32 = Color32::from_rgb(43, 224, 183);
pub const BLUE: Color32 = Color32::from_rgb(23, 105, 255);
pub const CLEAR: Color32 = Color32::TRANSPARENT;
pub const PLAY: &str = "\u{e768}";
pub const PAUSE: &str = "\u{e769}";
pub const BACK: &str = "\u{e72b}";
pub const FOLDER: &str = "\u{e8b7}";
pub const NEXT: &str = "\u{e76c}";
pub const PREV: &str = "\u{e76b}";
pub const CHECK: &str = "\u{e73e}";
pub const CLOSE: &str = "\u{e8bb}";
pub const FULL: &str = "\u{e740}";
pub const SMALL: &str = "\u{e73f}";
pub const INFO: &str = "\u{e946}";
pub const SEARCH: &str = "\u{e721}";
pub const GEAR: &str = "\u{e713}";
pub const TV: &str = "\u{e7f4}";
pub const SOUND: &str = "\u{e767}";
pub const MUTE: &str = "\u{e74f}";
pub const LINK: &str = "\u{e8a7}";
pub const SUBS: &str = "\u{e7f0}";
pub const RELOAD: &str = "\u{e72c}";
pub fn boxat(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}
pub fn style(ctx: &Context) {
    let mut f = FontDefinitions::default();
    let dir = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("Fonts");
    for (name, file) in [
        ("body", "segoeui.ttf"),
        ("bold", "segoeuib.ttf"),
        ("display", "seguibl.ttf"),
        ("semibold", "seguisb.ttf"),
        ("icons", "SegoeIcons.ttf"),
    ] {
        let data =
            std::fs::read(dir.join(file)).or_else(|_| std::fs::read(dir.join("segmdl2.ttf")));
        let mut fallbacks = f.families[&FontFamily::Proportional].clone();
        if let Ok(b) = data {
            f.font_data
                .insert(name.into(), Arc::new(FontData::from_owned(b)));
            fallbacks.insert(0, name.into());
        }
        f.families.insert(FontFamily::Name(name.into()), fallbacks);
    }
    ctx.set_fonts(f);
    let mut v = Visuals::dark();
    v.panel_fill = INK;
    v.override_text_color = Some(WHITE);
    v.selection.bg_fill = Color32::from_rgb(10, 110, 130);
    v.selection.stroke = Stroke::new(1_f32, CYAN);
    v.extreme_bg_color = PANEL;
    v.widgets.active.fg_stroke.color = CYAN;
    ctx.set_visuals(v);
}
pub fn font(size: f32, face: &'static str) -> FontId {
    FontId::new(size, FontFamily::Name(face.into()))
}
pub fn text(ui: &Ui, p: Pos2, s: &str, sz: f32, c: Color32, face: &'static str) -> Rect {
    ui.painter()
        .text(p, Align2::LEFT_CENTER, s, font(sz, face), c)
}
pub fn center(ui: &Ui, p: Pos2, s: &str, sz: f32, c: Color32, face: &'static str) {
    ui.painter()
        .text(p, Align2::CENTER_CENTER, s, font(sz, face), c);
}
#[allow(clippy::too_many_arguments)]
pub fn lines(
    ui: &Ui,
    p: Pos2,
    s: &str,
    w: f32,
    count: usize,
    sz: f32,
    c: Color32,
    face: &'static str,
) -> f32 {
    let mut job = text::LayoutJob::simple(s.to_owned(), font(sz, face), c, w);
    job.wrap.max_rows = count;
    job.wrap.break_anywhere = count == 1;
    let galley = ui.painter().layout_job(job);
    let h = galley.size().y;
    ui.painter().galley(p, galley, c);
    h
}
pub fn glyph(ui: &Ui, p: Pos2, s: &str, sz: f32, c: Color32) {
    center(ui, p, s, sz, c, "icons")
}
pub fn fill(ui: &Ui, r: Rect, radius: u8, c: Color32) {
    ui.painter().rect_filled(r, radius, c);
}
pub fn border(ui: &Ui, r: Rect, radius: u8, c: Color32) {
    ui.painter()
        .rect_stroke(r, radius, Stroke::new(1_f32, c), StrokeKind::Inside);
}
pub fn hit(ui: &Ui, r: Rect, id: impl std::hash::Hash) -> Response {
    ui.interact(r, ui.id().with(id), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
}
pub fn action(ui: &Ui, r: Rect, label: &str, icon: &str, primary: bool) -> bool {
    let a = hit(ui, r, (label, icon));
    let hover = a.hovered() || a.has_focus();
    let bg = match (primary, hover) {
        (true, true) => Color32::from_rgb(111, 245, 242),
        (true, false) => CYAN,
        (false, true) => RAISED,
        _ => PANEL,
    };
    fill(ui, r, 10, bg);
    if !primary {
        border(ui, r, 10, if hover { DIM } else { LINE });
    }
    let color = if primary { INK } else { WHITE };
    let w = ui
        .painter()
        .layout_no_wrap(label.into(), font(16., "semibold"), color)
        .size()
        .x;
    let x = r.center().x - w / 2.;
    if !icon.is_empty() {
        glyph(ui, pos2(x - 6., r.center().y), icon, 17., color)
    }
    text(
        ui,
        pos2(x + if icon.is_empty() { 0. } else { 14. }, r.center().y),
        label,
        16.,
        color,
        "semibold",
    );
    a.clicked()
}
pub fn tool(ui: &Ui, p: Pos2, icon: &str, label: &str, on: bool) -> bool {
    let r = Rect::from_center_size(p, vec2(38., 38.));
    let a = hit(ui, r, label).on_hover_text(label);
    if a.hovered() || a.has_focus() || on {
        fill(
            ui,
            r,
            9,
            if on {
                Color32::from_rgb(12, 60, 66)
            } else {
                RAISED
            },
        )
    }
    glyph(ui, p, icon, 18., if on { CYAN } else { WHITE });
    a.clicked()
}
fn mesh(ui: &Ui, pts: &[(Pos2, Color32)]) {
    let mut m = Mesh::default();
    for (p, c) in pts {
        m.colored_vertex(*p, *c)
    }
    for i in 2..pts.len() as u32 {
        m.add_triangle(0, i - 1, i)
    }
    ui.painter().add(Shape::mesh(m));
}
pub fn fade(ui: &Ui, r: Rect, a: Color32, b: Color32, h: bool) {
    mesh(
        ui,
        &[
            (r.left_top(), a),
            (r.right_top(), if h { b } else { a }),
            (r.right_bottom(), b),
            (r.left_bottom(), if h { a } else { b }),
        ],
    )
}
pub fn prism(ui: &Ui, o: Pos2, size: f32) {
    let point = |x: f32, y: f32| o + vec2(x - 0.5, y - 0.5) * size;
    let poly = |v: &[(f32, f32, Color32)]| {
        mesh(
            ui,
            &v.iter()
                .map(|(x, y, c)| (point(*x, *y), *c))
                .collect::<Vec<_>>(),
        )
    };
    let sky = Color32::from_rgb(0, 171, 251);
    let mint = Color32::from_rgb(59, 243, 210);
    poly(&[
        (0., 0.14, BLUE),
        (0.235, 0.14, sky),
        (0.235, 0.86, CYAN),
        (0., 0.86, sky),
    ]);
    poly(&[
        (0.765, 0.14, CYAN),
        (1., 0.14, TEAL),
        (1., 0.86, CYAN),
        (0.765, 0.86, sky),
    ]);
    poly(&[
        (0., 0.14, BLUE),
        (0.235, 0.14, sky),
        (0.5, 0.46, CYAN),
        (0.5, 0.78, sky),
    ]);
    poly(&[
        (0.5, 0.46, CYAN),
        (0.765, 0.14, TEAL),
        (1., 0.14, mint),
        (0.5, 0.78, sky),
    ]);
    poly(&[
        (0.235, 0.44, Color32::from_black_alpha(95)),
        (0.32, 0.55, CLEAR),
        (0.235, 0.86, CLEAR),
    ]);
    poly(&[
        (0.765, 0.44, Color32::from_black_alpha(70)),
        (0.68, 0.55, CLEAR),
        (0.765, 0.86, CLEAR),
    ]);
    poly(&[
        (0.44, 0.53, sky),
        (0.5, 0.46, TEAL),
        (0.56, 0.53, CYAN),
        (0.5, 0.78, Color32::from_rgb(5, 124, 186)),
    ]);
}
pub fn texture(ctx: &Context, label: &str, img: image::RgbaImage) -> TextureHandle {
    let size = [img.width() as usize, img.height() as usize];
    ctx.load_texture(
        label,
        ColorImage::from_rgba_unmultiplied(size, &img),
        TextureOptions::LINEAR,
    )
}
pub fn asset(ctx: &Context, bytes: &[u8]) -> TextureHandle {
    texture(
        ctx,
        "Minova",
        image::load_from_memory(bytes).unwrap().into_rgba8(),
    )
}
pub fn picture(ui: &Ui, r: Rect, img: &TextureHandle, round: u8) {
    let crop = (r.aspect_ratio() / img.aspect_ratio()).max(0.01);
    let uv = Rect::from_center_size(pos2(0.5, 0.5), vec2(crop.min(1.), (1. / crop).min(1.)));
    Image::new(img).uv(uv).corner_radius(round).paint_at(ui, r)
}
pub fn clock(seconds: f64) -> String {
    let n = seconds.max(0.) as u64;
    if n >= 3600 {
        format!("{}:{:02}:{:02}", n / 3600, (n / 60) % 60, n % 60)
    } else {
        format!("{}:{:02}", n / 60, n % 60)
    }
}
pub fn window(ui: &Ui, r: Rect, drag: bool) {
    let ctx = ui.ctx();
    let v = ctx.input(|i| i.viewport().clone());
    let max = v.maximized.unwrap_or(false);
    let full = v.fullscreen.unwrap_or(false);
    if full {
        return;
    }
    let w = r.width();
    let h = r.height();
    if drag {
        let a = ui.interact(
            boxat(6., 5., w - 145., 35.),
            Id::new("move"),
            Sense::click_and_drag(),
        );
        if a.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag)
        }
        if a.double_clicked() {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(!max))
        }
    }
    for (i, (icon, cmd)) in [
        (CLOSE, ViewportCommand::Close),
        (
            if max { "\u{e923}" } else { "\u{e922}" },
            ViewportCommand::Maximized(!max),
        ),
        ("\u{e921}", ViewportCommand::Minimized(true)),
    ]
    .into_iter()
    .enumerate()
    {
        let b = boxat(w - (i + 1) as f32 * 46., 0., 46., 36.);
        let a = hit(ui, b, ("window", i));
        if a.hovered() {
            fill(
                ui,
                b,
                0,
                if i == 0 {
                    Color32::from_rgb(192, 35, 55)
                } else {
                    RAISED
                },
            )
        }
        glyph(
            ui,
            b.center(),
            icon,
            12.,
            if a.hovered() { WHITE } else { DIM },
        );
        if a.clicked() {
            ctx.send_viewport_cmd(cmd)
        }
    }
    if !max {
        use ResizeDirection::*;
        for (i, (rect, dir, cursor)) in [
            (boxat(0., 0., w, 5.), North, CursorIcon::ResizeVertical),
            (boxat(0., h - 5., w, 5.), South, CursorIcon::ResizeVertical),
            (boxat(0., 0., 5., h), West, CursorIcon::ResizeHorizontal),
            (boxat(w - 5., 0., 5., h), East, CursorIcon::ResizeHorizontal),
            (boxat(0., 0., 10., 10.), NorthWest, CursorIcon::ResizeNwSe),
            (
                boxat(w - 10., h - 10., 10., 10.),
                SouthEast,
                CursorIcon::ResizeNwSe,
            ),
            (
                boxat(0., h - 10., 10., 10.),
                SouthWest,
                CursorIcon::ResizeNeSw,
            ),
            (
                boxat(w - 10., 0., 10., 10.),
                NorthEast,
                CursorIcon::ResizeNeSw,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let a = ui
                .interact(rect, Id::new(("resize", i)), Sense::drag())
                .on_hover_cursor(cursor);
            if a.drag_started() {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir))
            }
        }
    }
}
