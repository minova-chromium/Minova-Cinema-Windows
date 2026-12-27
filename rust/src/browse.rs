use super::*;

pub(super) fn columns(width: f32, target: f32) -> (usize, f32) {
    let count = ((width + 18.) / (target + 18.)).round().max(2.) as usize;
    (count, (width + 18.) / count as f32 - 18.)
}
pub(super) fn sub(ui: &mut Ui, r: Rect) -> Ui {
    let mut ch = ui.new_child(UiBuilder::new().max_rect(r));
    ch.set_clip_rect(r.intersect(ui.clip_rect()));
    ch
}

const HEADER: f32 = 93.;
/// Reserved below every poster for two lines of title and a metadata line.
pub(super) const POSTER_CAPTION: f32 = 74.;

pub(super) fn play_icon(ui: &Ui, center: Pos2, size: f32, color: Color32) {
    let point = |x, y| center + vec2(x, y) * size;
    ui.painter().add(Shape::convex_polygon(
        vec![point(-0.31, -0.5), point(0.5, 0.), point(-0.31, 0.5)],
        color,
        Stroke::NONE,
    ));
}

pub(super) fn bookmark(ui: &Ui, center: Pos2, size: f32, saved: bool, color: Color32) {
    let point = |x, y| center + vec2(x, y) * size;
    let outline = [
        point(-0.34, -0.44),
        point(0.34, -0.44),
        point(0.34, 0.45),
        point(0., 0.24),
        point(-0.34, 0.45),
    ];
    if saved {
        // The notch makes this a concave shape.
        let mut mesh = Mesh::default();
        for p in outline {
            mesh.colored_vertex(p, color);
        }
        mesh.add_triangle(0, 1, 3);
        mesh.add_triangle(1, 2, 3);
        mesh.add_triangle(0, 3, 4);
        ui.painter().add(Shape::mesh(mesh));
    }
    ui.painter().add(Shape::closed_line(
        outline.to_vec(),
        Stroke::new(size * 0.085, color),
    ));
}

pub(super) fn scroll(id: impl std::hash::Hash) -> ScrollArea {
    ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink([false, false])
}
pub(super) fn card(
    ui: &Ui,
    art: &mut art::Art,
    r: Rect,
    t: &Title,
    wide: bool,
    id: impl std::hash::Hash,
) -> bool {
    draw_card(
        ui,
        art,
        r,
        t,
        if wide { Layout::Wide } else { Layout::Poster },
        None,
        id,
    )
}

fn poster_caption(t: &Title) -> String {
    if t.kind == "episode"
        && let Some((series, ep)) = t.extra.rsplit_once("   ·   ")
    {
        return format!("{ep}  ·  {series}");
    }
    // Filmographies and collections supply a more specific caption.
    if t.extra.is_empty()
        && t.kind == "show"
        && !t.watched
        && let Some(n) = t.remaining.filter(|&n| n > 0)
    {
        let year = if t.year > 0 {
            format!("{}  ·  ", t.year)
        } else {
            String::new()
        };
        let noun = if n == 1 { "episode" } else { "episodes" };
        return format!("{year}{n} {noun} left");
    }
    t.caption().replace("   ·   ", "  ·  ")
}

fn wide_title(t: &Title) -> (&str, String) {
    if t.kind == "episode"
        && let Some((series, ep)) = t.extra.rsplit_once("   ·   ")
    {
        let series = if series.is_empty() { &t.name } else { series };
        let generic = t.name.is_empty()
            || t.name
                .eq_ignore_ascii_case(&format!("Episode {}", t.episode));
        // Fresh episodes have their season and episode number in the Up next label.
        let meta = match (t.offset > 0., generic || series == t.name) {
            (true, false) => format!("{ep}  ·  {}", t.name),
            (true, true) => ep.into(),
            (false, false) => t.name.clone(),
            (false, true) => String::new(),
        };
        (series, meta)
    } else {
        (&t.name, t.caption())
    }
}

fn draw_card(
    ui: &Ui,
    art: &mut art::Art,
    bounds: Rect,
    t: &Title,
    layout: Layout,
    rank: Option<usize>,
    id: impl std::hash::Hash,
) -> bool {
    let wide = matches!(layout, Layout::Wide | Layout::Resume);
    let mut target = bounds;
    if !wide {
        target.max.y += POSTER_CAPTION;
    }
    if !ui.is_rect_visible(target.expand(6.)) {
        return false;
    }
    let response = hit(ui, target, id);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &t.name));
    let hot = response.hovered() || response.has_focus();
    let r = bounds.expand(ui.ctx().animate_bool_with_time(response.id, hot, 0.14) * 3.);
    fill(ui, r, 11, PANEL);
    if let Some(img) = art.get(
        if (wide || t.kind == "episode" || t.poster.is_empty()) && !t.wide.is_empty() {
            &t.wide
        } else {
            &t.poster
        },
        if wide { 640 } else { 360 },
    ) {
        picture(ui, r, &img, 11)
    } else if !wide {
        border(ui, r, 11, LINE);
        let mut job =
            text::LayoutJob::simple(t.name.clone(), font(17., "bold"), WHITE, r.width() - 24.);
        job.halign = Align::Center;
        job.wrap.max_rows = 5;
        let title = ui.painter().layout_job(job);
        let p = r.center() - vec2(0., title.size().y / 2.);
        fill(ui, boxat(p.x - 13., p.y - 17., 26., 3.), 2, CYAN);
        ui.painter().galley(p, title, WHITE);
    }
    let clipped = if wide {
        let bottom = r.bottom();
        fade(
            ui,
            boxat(
                r.left(),
                bottom - r.height() * 0.8,
                r.width(),
                r.height() * 0.8,
            ),
            CLEAR,
            Color32::from_rgba_unmultiplied(3, 6, 12, 241),
            false,
        );
        if layout == Layout::Resume {
            let status = continuing::status(t);
            let width = ui
                .painter()
                .layout_no_wrap(status.clone(), font(13., "bold"), CYAN)
                .size()
                .x;
            let badge = boxat(
                r.left() + 11.,
                r.top() + 11.,
                (width + 20.).min(r.width() - 61.),
                26.,
            );
            fill(
                ui,
                badge,
                7,
                Color32::from_rgba_unmultiplied(5, 16, 24, 235),
            );
            lines(
                ui,
                badge.min + vec2(10., 4.),
                &status,
                badge.width() - 20.,
                1,
                13.,
                CYAN,
                "bold",
            );
        }
        let c = pos2(r.left() + 34., bottom - 44.);
        ui.painter()
            .circle_filled(c, 19., if hot { CYAN } else { WHITE });
        if t.kind == "show" {
            glyph(ui, c, TV, 17., INK);
        } else {
            play_icon(ui, c, 15., INK);
        }
        let (name, meta) = wide_title(t);
        let w = r.width() - 76.;
        let mut job = text::LayoutJob::simple(name.into(), font(17., "bold"), WHITE, w);
        job.wrap.max_rows = if r.height() >= 132. { 2 } else { 1 };
        let title = ui.painter().layout_job(job);
        let clipped = title.elided;
        let bottom_y = if meta.is_empty() {
            bottom - 32.
        } else {
            bottom - 46.
        };
        ui.painter().galley(
            pos2(r.left() + 65., bottom_y - title.size().y),
            title,
            WHITE,
        );
        if !meta.is_empty() {
            lines(
                ui,
                pos2(r.left() + 65., bottom - 43.),
                &meta,
                w,
                1,
                13.,
                Color32::LIGHT_GRAY,
                "semibold",
            );
        }
        clipped
    } else {
        // The illustration zooms on focus. Text and rank stay locked to the grid.
        let p = bounds.left_bottom() + vec2(0., 9.);
        let fg = if hot { CYAN } else { WHITE };
        let mut job = text::LayoutJob::default();
        if let Some(n) = rank {
            job.append(
                &format!("#{n}  "),
                0.,
                TextFormat::simple(font(15., "bold"), CYAN),
            );
        }
        job.append(&t.name, 0., TextFormat::simple(font(15., "semibold"), fg));
        job.wrap.max_width = bounds.width();
        job.wrap.max_rows = 2;
        let title = ui.painter().layout_job(job);
        let clipped = title.elided;
        ui.painter().galley(p, title, fg);
        let caption = poster_caption(t);
        let mut job = text::LayoutJob::simple(caption, font(13., "body"), DIM, bounds.width());
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let subtitle = ui.painter().layout_job(job);
        let truncated = subtitle.elided;
        ui.painter().galley(p + vec2(0., 43.), subtitle, DIM);
        if hot {
            fill(ui, r, 11, Color32::from_black_alpha(66));
            ui.painter()
                .circle_filled(r.center(), 21., Color32::from_black_alpha(192));
            glyph(ui, r.center(), INFO, 20., WHITE);
        }
        clipped || truncated
    };
    if clipped && hot && !ui.memory(|m| m.any_popup_open()) {
        let full = if t.kind == "episode" {
            format!("{}\n{}", t.extra, t.name)
        } else {
            format!("{}\n{}", t.name, poster_caption(t))
        };
        if response.has_focus() && !response.hovered() {
            response.show_tooltip_text(full);
        } else {
            response.clone().on_hover_text(full);
        }
    }
    if t.watched && t.progress() == 0. && layout != Layout::Resume {
        let pos = r.right_top() + vec2(-20., 20.);
        ui.painter().circle_filled(pos, 12., CYAN);
        glyph(ui, pos, CHECK, 13., INK)
    }
    if t.progress() > 0. {
        let b = boxat(r.left() + 14., r.bottom() - 13., r.width() - 28., 4.);
        fill(ui, b, 3, Color32::from_white_alpha(102));
        fill(
            ui,
            Rect::from_min_size(b.min, vec2(b.width() * t.progress(), 4.)),
            3,
            CYAN,
        );
    }
    if hot {
        ui.painter().rect_stroke(
            r.expand(1.),
            12,
            Stroke::new(2_f32, CYAN),
            StrokeKind::Outside,
        );
    }
    response.clicked()
}
fn arrow(ui: &Ui, c: Pos2, next: bool, id: &str) -> bool {
    let a = hit(ui, Rect::from_center_size(c, vec2(36., 36.)), (id, next));
    if a.hovered() || a.has_focus() {
        fill(
            ui,
            Rect::from_center_size(c, vec2(32., 32.)),
            7,
            Color32::from_white_alpha(26),
        );
    }
    glyph(
        ui,
        c,
        if next { NEXT } else { PREV },
        15.,
        if a.hovered() { CYAN } else { WHITE },
    );
    a.clicked()
}

// The entire hero sits behind the navigation, leaving the full window for Plex artwork.
enum Choice {
    Play,
    Details,
    Save,
    Surprise,
    Dismiss,
}

fn backdrop(ui: &Ui, b: Rect, img: &TextureHandle, opacity: f32) {
    let crop = (b.aspect_ratio() / img.aspect_ratio()).max(0.01);
    let view = vec2(crop.min(1.), (1. / crop).min(1.));
    let uv = Rect::from_min_size(pos2((1. - view.x) * 0.5, (1. - view.y) * 0.30), view);
    Image::new(img)
        .uv(uv)
        .tint(Color32::WHITE.gamma_multiply(opacity))
        .paint_at(ui, b);
}
fn banner(
    ui: &Ui,
    art: &mut art::Art,
    b: Rect,
    t: &Title,
    pad: f32,
    saved: bool,
    state: &mut home::State,
) -> Option<Choice> {
    let x = b.left() + pad;
    let w = b.width();
    let h = b.height();
    let art_box = boxat(b.left() + w * 0.125, b.top(), w * 0.875, h);
    if let Some(img) = art.get(&t.wide, 1920) {
        let (previous, opacity) = state.transition(&t.wide);
        if opacity < 1. {
            if let Some(old) = art.get(previous, 1920) {
                backdrop(ui, art_box, &old, 1.);
            }
            ui.ctx().request_repaint();
        }
        backdrop(ui, art_box, &img, opacity);
    } else if let Some(img) = art.get(&t.poster, 360) {
        let size = h * 0.65;
        picture(
            ui,
            boxat(
                b.right() - pad - size * 0.72,
                b.top() + h * 0.16,
                size * 0.667,
                size,
            ),
            &img,
            12,
        );
    }
    // Fade only the left third and the edges. Keep the focal area bright.
    fade(
        ui,
        boxat(art_box.left(), b.top(), w * 0.6, h),
        INK,
        CLEAR,
        true,
    );
    fade(
        ui,
        boxat(art_box.left(), b.top(), w * 0.39, h),
        INK,
        CLEAR,
        true,
    );
    if let Some(accent) = art.accent(&t.wide).or_else(|| art.accent(&t.poster)) {
        fade(
            ui,
            boxat(b.left(), b.top(), w * 0.62, h),
            Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 44),
            CLEAR,
            true,
        );
    }
    fade(
        ui,
        boxat(b.left(), b.top() + h * 0.52, w, h * 0.48),
        CLEAR,
        INK,
        false,
    );
    let compact = w < 1120. || h < 490.;
    let copy = (w * 0.435).min(664.);
    let button_h = if compact { 44. } else { 48. };
    let actions_y = b.bottom() - if compact { 107. } else { 122. };
    let desc_y = actions_y - if compact { 60. } else { 73. };
    let info_y = desc_y - if compact { 23. } else { 28. };
    let title_bottom = info_y - if compact { 20. } else { 28. };
    let top = b.top() + HEADER + if compact { 12. } else { 25. };
    let max_height = (title_bottom - top).clamp(43., 186.);
    if let Some(logo) = art.get(&t.clear_logo, 740) {
        let size = logo.size_vec2();
        let k = (copy * 0.77 / size.x).min(max_height / size.y);
        Image::new(&logo).paint_at(
            ui,
            boxat(x, title_bottom - size.y * k, size.x * k, size.y * k),
        );
    } else {
        let mut size = (w * 0.055).clamp(44., 96.).min(max_height * 0.73);
        let galley = loop {
            let mut job =
                text::LayoutJob::simple(t.name.clone(), font(size, "display"), WHITE, copy);
            job.wrap.max_rows = 3;
            let g = ui.painter().layout_job(job);
            if g.size().y <= max_height || size < 25. {
                break g;
            }
            size *= 0.93;
        };
        let pos = pos2(x - 2., title_bottom - galley.size().y);
        ui.painter().galley(pos, galley, WHITE);
    }
    let kind = if t.kind == "show" { "SERIES" } else { "MOVIE" };
    let kind_rect = text(ui, pos2(x, info_y), kind, 13., CYAN, "bold");
    let mx = kind_rect.right() + 15.;
    ui.painter().circle_filled(pos2(mx, info_y + 1.), 1.8, DIM);
    lines(
        ui,
        pos2(mx + 14., info_y - 11.),
        &format!("{}     {}", t.meta, t.genre),
        (copy - 68.).max(200.),
        1,
        15.,
        WHITE,
        "semibold",
    );
    lines(
        ui,
        pos2(x, desc_y),
        if t.summary.is_empty() {
            &t.tagline
        } else {
            &t.summary
        },
        copy.min(583.),
        2,
        if compact { 15. } else { 17. },
        Color32::from_rgb(225, 229, 238),
        "body",
    );
    let primary = boxat(x, actions_y, if compact { 116. } else { 136. }, button_h);
    let play = if t.offset > 0. || (t.kind == "show" && t.last_viewed > 0 && !t.watched) {
        "Resume"
    } else {
        "Play"
    };
    let a = hit(ui, primary, "spotlight play");
    fill(
        ui,
        primary,
        9,
        if a.hovered() || a.has_focus() {
            CYAN
        } else {
            WHITE
        },
    );
    let mid = primary.center();
    let xicon = mid.x - if play == "Play" { 25. } else { 42. };
    play_icon(ui, pos2(xicon, mid.y), 16., INK);
    center(ui, mid + vec2(13., 0.), play, 17., INK, "bold");
    let info = boxat(
        primary.right() + 11.,
        actions_y,
        if compact { 128. } else { 146. },
        button_h,
    );
    let more = hit(ui, info, "spotlight details");
    fill(
        ui,
        info,
        9,
        if more.hovered() || more.has_focus() {
            RAISED
        } else {
            Color32::from_rgba_unmultiplied(35, 44, 55, 218)
        },
    );
    border(ui, info, 9, Color32::from_white_alpha(32));
    glyph(ui, info.center() - vec2(39., 0.), INFO, 17., WHITE);
    center(
        ui,
        info.center() + vec2(14., 0.),
        "More info",
        16.,
        WHITE,
        "semibold",
    );
    let add = boxat(info.right() + 11., actions_y, button_h, button_h);
    let label = if saved {
        "Remove from Plex Watchlist"
    } else {
        "Add to Plex Watchlist"
    };
    let toggle = hit(ui, add, "spotlight watchlist").on_hover_text(label);
    toggle.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    fill(
        ui,
        add,
        9,
        if toggle.hovered() || toggle.has_focus() {
            RAISED
        } else {
            Color32::from_black_alpha(96)
        },
    );
    border(ui, add, 9, Color32::from_white_alpha(76));
    bookmark(
        ui,
        add.center(),
        20.,
        saved,
        if saved { CYAN } else { WHITE },
    );
    let shuffle = boxat(add.right() + 11., actions_y, 149., button_h);
    let surprise =
        hit(ui, shuffle, "surprise me").on_hover_text("Discover a title from your library");
    surprise.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Surprise me"));
    fill(
        ui,
        shuffle,
        9,
        if surprise.has_focus() || surprise.hovered() {
            RAISED
        } else {
            Color32::from_black_alpha(120)
        },
    );
    border(ui, shuffle, 9, Color32::from_white_alpha(76));
    glyph(
        ui,
        shuffle.left_center() + vec2(22., 0.),
        "\u{e8b1}",
        17.,
        CYAN,
    );
    center(
        ui,
        shuffle.center() + vec2(12., 0.),
        "Surprise me",
        15.,
        WHITE,
        "semibold",
    );
    let dismiss = boxat(shuffle.right() + 11., actions_y, button_h, button_h);
    let hide = hit(ui, dismiss, "dismiss featured").on_hover_text("Not interested");
    hide.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Not interested"));
    let hovered = hide.hovered() || hide.has_focus();
    fill(
        ui,
        dismiss,
        9,
        if hovered {
            RAISED
        } else {
            Color32::from_black_alpha(96)
        },
    );
    border(
        ui,
        dismiss,
        9,
        if hovered {
            CYAN
        } else {
            Color32::from_white_alpha(76)
        },
    );
    let c = dismiss.center();
    let stroke = Stroke::new(1.6_f32, WHITE);
    ui.painter().circle_stroke(c, 9., stroke);
    ui.painter()
        .line_segment([c - vec2(5., 0.), c + vec2(5., 0.)], stroke);
    if a.clicked() {
        Some(Choice::Play)
    } else if more.clicked() {
        Some(Choice::Details)
    } else if toggle.clicked() {
        Some(Choice::Save)
    } else if surprise.clicked() {
        Some(Choice::Surprise)
    } else if hide.clicked() {
        Some(Choice::Dismiss)
    } else {
        None
    }
}

fn previews(ui: &Ui, b: Rect, titles: &[&Title], selected: &mut usize, pad: f32) {
    let n = titles.len();
    if n < 2 {
        return;
    }
    let y = b.bottom()
        - if b.width() < 1120. || b.height() < 490. {
            85.
        } else {
            98.
        };
    let right = b.right() - pad;
    let step = 27.;
    for (i, t) in titles.iter().enumerate() {
        let x = right - 110. - step * (n - i) as f32;
        let a = hit(ui, boxat(x, y - 17., step, 34.), ("feature", i)).on_hover_text(&t.name);
        fill(
            ui,
            boxat(x + 2., y - 1.5, step - 4., 3.),
            2,
            if *selected == i {
                CYAN
            } else if a.hovered() {
                WHITE
            } else {
                Color32::from_white_alpha(95)
            },
        );
        if a.clicked() {
            *selected = i;
        }
    }
    for (delta, dir) in [(66., false), (20., true)] {
        let c = pos2(right - delta, y);
        let a = hit(
            ui,
            Rect::from_center_size(c, Vec2::splat(40.)),
            ("feature-step", dir),
        );
        ui.painter().circle_filled(
            c,
            19.,
            if a.hovered() {
                WHITE
            } else {
                Color32::from_black_alpha(126)
            },
        );
        ui.painter()
            .circle_stroke(c, 19., Stroke::new(1_f32, Color32::from_white_alpha(82)));
        glyph(
            ui,
            c,
            if dir { NEXT } else { PREV },
            14.,
            if a.hovered() { INK } else { WHITE },
        );
        if a.clicked() {
            *selected = (*selected + if dir { 1 } else { n - 1 }) % n;
        }
    }
}

#[derive(Copy, Clone, PartialEq)]
enum Layout {
    Resume,
    Wide,
    Poster,
    Ranked,
}

// egui's directional focus can only see cards currently on screen. Intercept
// a horizontal key only at a row edge with another card beyond it.
pub(super) fn page_key(ctx: &Context, raw: &mut RawInput) {
    let Some(id) = ctx.memory(|m| m.focused().filter(|_| !m.any_popup_open())) else {
        return;
    };
    let Some((left, right)) = ctx.data_mut(|d| d.remove_temp::<(bool, bool)>(id.with("edges")))
    else {
        return;
    };
    raw.events.retain(|event| {
        if let Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } = event
            && modifiers.is_none()
            && ((*key == Key::ArrowLeft && left) || (*key == Key::ArrowRight && right))
        {
            ctx.data_mut(|d| d.insert_temp(id.with("step"), *key == Key::ArrowRight));
            return false;
        }
        true
    });
}

struct Shelf<'a> {
    name: &'a str,
    items: &'a [&'a Title],
    mode: Layout,
}
impl Shelf<'_> {
    #[allow(clippy::too_many_arguments)]
    fn draw(
        &self,
        ui: &Ui,
        art: &mut art::Art,
        bounds: Rect,
        start: &mut usize,
        compact: bool,
        spoilers: bool,
        open: &mut Option<(Title, bool)>,
        selection: &mut Option<continuing::Selection>,
    ) -> f32 {
        if self.items.is_empty() {
            return 0.;
        }
        let x = bounds.left();
        let y = bounds.top();
        let width = bounds.width();
        let wide = matches!(self.mode, Layout::Resume | Layout::Wide);
        let ranked = self.mode == Layout::Ranked;
        let target = match self.mode {
            Layout::Resume | Layout::Wide => {
                if compact {
                    254.
                } else {
                    314.
                }
            }
            Layout::Ranked | Layout::Poster => {
                if compact {
                    142.
                } else {
                    181.
                }
            }
        };
        let (n, cw) = if width < target * 1.52 {
            (1, width)
        } else {
            columns(width, target)
        };
        let ch = cw * if wide { 9. / 16. } else { 1.5 };
        let total = ch + if wide { 88. } else { POSTER_CAPTION + 82. };
        if !ui.is_rect_visible(boxat(x, y - 20., width, total)) {
            return total;
        }
        let max = self.items.len().saturating_sub(n);
        *start = (*start).min(max);
        let edge = x + width;
        let name_w = width - if max > 0 { 87. } else { 4. };
        let name = self.name;
        lines(
            ui,
            pos2(x, y - 18.),
            name,
            name_w,
            1,
            if width < 410. { 20. } else { 22. },
            WHITE,
            "bold",
        );
        if max > 0 {
            if *start > 0 && arrow(ui, pos2(edge - 60., y), false, name) {
                *start = start.saturating_sub(n);
            }
            if *start < max && arrow(ui, pos2(edge - 17., y), true, name) {
                *start = (*start + n).min(max);
            }
        }
        let focus = ui.memory(|m| m.focused());
        let id_at = |idx: usize| ui.id().with((name, &self.items[idx].key));
        if let Some(id) = focus {
            let at_left = *start > 0 && id == id_at(*start);
            let at_right = *start < max && id == id_at(*start + n - 1);
            if (at_left || at_right)
                && let Some(right) = ui.data_mut(|d| d.remove_temp::<bool>(id.with("step")))
                && (if right { at_right } else { at_left })
            {
                if right {
                    *start += 1;
                } else {
                    *start -= 1;
                }
                let next = id_at(if right { *start + n - 1 } else { *start });
                ui.memory_mut(|m| m.request_focus(next));
            }
        }
        for (i, t) in self.items.iter().skip(*start).take(n).enumerate() {
            let b = boxat(x + i as f32 * (cw + 18.), y + 30., cw, ch);
            let rank = ranked.then_some(*start + i + 1);
            let masked;
            let display = if editions::protected(t, spoilers) {
                masked = editions::masked(t);
                &masked
            } else {
                *t
            };
            if draw_card(ui, art, b, display, self.mode, rank, (name, &t.key)) {
                ui.data_mut(|d| d.insert_temp(Id::new("return-card"), id_at(*start + i)));
                *open = Some((
                    (*t).clone(),
                    self.mode == Layout::Resume
                        || (self.mode == Layout::Wide
                            && t.kind != "show"
                            && ui.ctx().pointer_latest_pos().is_some_and(|p| {
                                p.distance(b.left_bottom() + vec2(34., -44.)) < 23.
                            })),
                ));
            }
            let id = id_at(*start + i);
            if ui.memory(|m| m.has_focus(id)) {
                let edges = (i == 0 && *start > 0, i + 1 == n && *start < max);
                ui.data_mut(|d| d.insert_temp(id.with("edges"), edges));
                if !ui.memory(|m| m.had_focus_last_frame(id)) {
                    let mut full = b.expand(8.);
                    full.min.y -= HEADER + 40.;
                    full.max.y += if wide { 0. } else { POSTER_CAPTION };
                    ui.scroll_to_rect(full, None);
                }
            }
            if let Some(result) = continuing::menu(ui, b, t, self.mode == Layout::Resume) {
                *selection = Some(result);
            }
        }
        total
    }
}

impl Preview {
    pub fn browse(&mut self, ui: &mut Ui, r: Rect) {
        let pad = (r.width() * 0.045).clamp(36., 110.).round();
        let body = boxat(r.left(), r.top() + HEADER, r.width(), r.height() - HEADER);
        // Capture the route before drawing. A click can change it during this frame.
        let route = Id::new((
            self.tab as u8,
            self.grid_mode,
            self.detail.as_ref().map(|t| t.key.as_str()),
            self.shortcuts.page,
        ));
        let hub = matches!(self.tab, Tab::Movies | Tab::Series);
        let home = (self.tab == Tab::Home || (hub && !self.grid_mode)) && self.detail.is_none();
        let mut scrolled = false;
        if self.detail.is_some() {
            self.details(ui, body, pad)
        } else {
            match self.tab {
                Tab::Home => scrolled = self.home(ui, r, pad),
                Tab::Movies | Tab::Series if !self.grid_mode => scrolled = self.home(ui, r, pad),
                Tab::Saved => self.saved_page(ui, body, pad),
                Tab::Settings => self.settings(ui, body, pad),
                _ => self.grid(ui, body, pad),
            }
        }
        self.home.fade_page(ui, body, route);
        let bg = boxat(r.left(), r.top(), r.width(), HEADER);
        if home && !scrolled {
            // Hold enough contrast under the window controls and navigation
            // even when a Plex backdrop has a white sky.
            let edge = Color32::from_rgba_unmultiplied(4, 8, 15, 154);
            fade(
                ui,
                boxat(bg.left(), bg.top(), bg.width(), 74.),
                Color32::from_rgba_unmultiplied(4, 8, 15, 239),
                edge,
                false,
            );
            fade(
                ui,
                boxat(bg.left(), bg.top() + 74., bg.width(), 40.),
                edge,
                CLEAR,
                false,
            );
        } else {
            fill(ui, bg, 0, INK);
            fill(
                ui,
                boxat(pad, HEADER - 1., r.width() - 2. * pad, 1.),
                0,
                Color32::from_white_alpha(20),
            );
        }
        // Don't let clicks in the fixed bar land on a scrolled card underneath.
        ui.interact(bg, Id::new("navbar"), Sense::click());
        let y = 59.;
        let mut target = None;
        let compact = r.width() < 1140.;
        let brand = if compact { 130. } else { 168. };
        let logo = boxat(pad, y - 20., brand + 46., 40.);
        if !self.detours.is_empty() && self.detail.is_none() {
            if action(ui, boxat(pad, y - 20., 105., 40.), "Back", BACK, false) {
                self.back();
            }
        } else {
            prism(ui, pos2(pad + 16., y), 32.);
            let h = brand * 0.095;
            picture(
                ui,
                boxat(pad + 43., y - h * 0.5, brand * 0.48, h),
                &self.mark,
                0,
            );
            picture(
                ui,
                boxat(pad + 43. + brand * 0.503, y - h * 0.5, brand * 0.497, h),
                &self.word,
                0,
            );
            if hit(ui, logo, "brand").clicked() {
                target = Some(Tab::Home)
            }
        }
        let gap = if compact { 77. } else { 96. };
        let nav_start = logo.right() + if compact { 53. } else { 78. };
        for (i, (tab, s)) in [
            (Tab::Home, "Home"),
            (Tab::Movies, "Movies"),
            (Tab::Series, "Series"),
            (Tab::Saved, "Saved"),
        ]
        .into_iter()
        .enumerate()
        {
            let c = pos2(nav_start + i as f32 * gap, y);
            let b = Rect::from_center_size(c, vec2(gap - 4., 38.));
            let a = hit(ui, b, ("nav", s));
            let active = self.tab == tab;
            if a.hovered() || a.has_focus() {
                fill(ui, b, 7, Color32::from_white_alpha(17));
            }
            center(
                ui,
                c,
                s,
                if compact { 15. } else { 16. },
                if active || a.hovered() {
                    WHITE
                } else {
                    Color32::from_rgb(195, 203, 216)
                },
                if active { "bold" } else { "semibold" },
            );
            if active {
                fill(ui, boxat(c.x - 14., y + 20., 28., 2.5), 2, CYAN);
            }
            if a.clicked() {
                target = Some(tab)
            }
        }
        let right = r.right() - pad;
        if home && hub {
            let movies = self.tab == Tab::Movies;
            let name = if movies { "Movies" } else { "Series" };
            let n = if movies {
                self.lib.movies.len()
            } else {
                self.lib.shows.len()
            };
            let b = boxat(
                right - 164. - if compact { 149. } else { 170. },
                y - 19.,
                if compact { 149. } else { 170. },
                38.,
            );
            let a =
                hit(ui, b, "open-grid").on_hover_text(format!("Browse {n} titles in the A–Z grid"));
            let hover = a.hovered() || a.has_focus();
            fill(
                ui,
                b,
                8,
                if hover {
                    WHITE
                } else {
                    Color32::from_rgba_unmultiplied(10, 20, 30, 190)
                },
            );
            border(ui, b, 8, Color32::from_white_alpha(94));
            let fg = if hover { INK } else { WHITE };
            let c = b.center() - vec2(if compact { 52. } else { 57. }, 0.);
            for dx in [-4., 4.] {
                for dy in [-4., 4.] {
                    fill(
                        ui,
                        Rect::from_center_size(c + vec2(dx, dy), Vec2::splat(6.)),
                        1,
                        if hover { INK } else { CYAN },
                    );
                }
            }
            center(
                ui,
                b.center() + vec2(12., 0.),
                if movies {
                    "View all movies"
                } else {
                    "View all series"
                },
                if compact { 14. } else { 15. },
                fg,
                "semibold",
            );
            if a.clicked() {
                self.grid_mode = true;
                self.genre.clear();
                self.sort = 0;
                ui.data_mut(|d| d.insert_temp(Id::new(("reset-grid", name)), true));
                ui.ctx().request_repaint();
            }
        }
        if tool(
            ui,
            pos2(right - 118., y),
            SEARCH,
            "Search (Ctrl+K)",
            self.tab == Tab::Search,
        ) || ui.input(|i| i.modifiers.ctrl && (i.key_pressed(Key::K) || i.key_pressed(Key::F)))
            || (!ui.ctx().wants_keyboard_input()
                && !ui.memory(|m| m.any_popup_open())
                && ui.input(|i| i.modifiers.is_none() && i.key_pressed(Key::Slash)))
        {
            target = Some(Tab::Search);
        }
        if tool(
            ui,
            pos2(right - 68., y),
            FOLDER,
            "Open file (Ctrl+O)",
            false,
        ) {
            self.pick()
        }
        if tool(
            ui,
            pos2(right - 18., y),
            GEAR,
            "Settings",
            self.tab == Tab::Settings,
        ) {
            target = Some(Tab::Settings)
        }
        if let Some(tab) = target {
            self.visit(tab, ui);
        }
        if self.busy {
            fill(ui, boxat(0., 0., r.width(), 2.), 0, CYAN);
        }
    }

    fn home(&mut self, ui: &mut Ui, r: Rect, pad: f32) -> bool {
        let mut inner = sub(ui, r);
        let mut open = None;
        let mut selection = None;
        let art = self.art.as_mut().unwrap();
        let (cache, kind) = match self.tab {
            Tab::Movies => (&mut self.movies_cache.0, Some(false)),
            Tab::Series => (&mut self.series_cache.0, Some(true)),
            _ => (&mut self.disco, None),
        };
        let day = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            / 86400;
        let server = self.preferred.as_ref().or(self.server.as_ref());
        let opts = &self.prefs.home;
        let mut feed = cache.select(&self.lib, kind, day, &opts.dismissed, server);
        let ongoing: Vec<_> = self
            .lib
            .ongoing
            .iter()
            .filter(|t| continuing::visible(&self.prefs.hidden, self.preferred.as_ref(), t))
            .filter(|t| match self.tab {
                Tab::Series => t.kind == "episode",
                Tab::Movies => t.kind == "movie",
                _ => true,
            })
            .collect();
        if self.tab == Tab::Home {
            if opts.visible("From Your Watchlist") {
                let mut saved = self.saved.local_titles(&self.lib);
                saved.retain(|t| continuing::visible(&opts.dismissed, server, t));
                add_watchlist(&mut feed, saved, &ongoing);
            }
            feed.rows
                .push(("Top Rated".into(), std::mem::take(&mut feed.ranked)));
            opts.arrange(&mut feed.rows);
        }
        let discovery::Discovery {
            featured,
            picks,
            ranked,
            rows,
        } = feed;
        let picks_name = match self.tab {
            Tab::Movies => "Movies for You",
            Tab::Series => "Series for You",
            _ => "Top Picks for You",
        };
        let mut save = None;
        let mut dismiss = None;
        let mut surprise = false;
        let x = r.left() + pad;
        let width = r.width() - pad * 2.;
        let mut area = scroll(("hub", picks_name));
        if ui
            .data_mut(|d| d.remove_temp::<bool>(Id::new("go-home")))
            .unwrap_or_default()
            || ui.input(|i| i.key_pressed(Key::Home))
        {
            area = area.vertical_scroll_offset(0.);
        }
        if let Some(id) = ui.data_mut(|d| {
            let key = Id::new("return-card");
            let id = d.get_temp::<Id>(key);
            d.remove::<Id>(key);
            id
        }) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let output = area.show(&mut inner, |ui| {
            ui.set_min_width(ui.available_width());
            let top = ui.max_rect().top();
            let mut y = top;
            if !featured.is_empty() {
                self.hero %= featured.len();
                let t = featured[self.hero];
                let h = (r.height() * 0.602)
                    .clamp(386., 760.)
                    .min(r.width() * 0.635);
                let b = boxat(r.left(), top, r.width(), h);
                if ui.is_rect_visible(b) {
                    match banner(ui, art, b, t, pad, self.saved.contains(t), &mut self.home) {
                        Some(Choice::Save) => save = Some(t.clone()),
                        Some(Choice::Details) => open = Some((t.clone(), false)),
                        Some(Choice::Play) => open = Some((t.clone(), true)),
                        Some(Choice::Surprise) => surprise = true,
                        Some(Choice::Dismiss) => dismiss = Some(t.clone()),
                        None => {}
                    }
                    previews(ui, b, &featured, &mut self.hero, pad);
                }
                y += h - 9.;
            } else {
                y += HEADER + 46.;
                if ongoing.is_empty() {
                    text(
                        ui,
                        pos2(x, y),
                        match self.tab {
                            _ if server.is_some_and(|s| {
                                continuing::hidden_count(&opts.dismissed, s) > 0
                            }) =>
                            {
                                "No more recommendations. Restore hidden titles in Settings."
                            }
                            Tab::Movies => "No movies found on this server.",
                            Tab::Series => "No series found on this server.",
                            _ => "No movies or series found on this server.",
                        },
                        22.,
                        WHITE,
                        "semibold",
                    );
                    y += 68.;
                }
            }
            let mut render =
                |ui: &Ui, x: f32, y: f32, w: f32, name: &str, titles: &[&Title], mode: Layout| {
                    let shelf = Shelf {
                        name,
                        items: titles,
                        mode,
                    };
                    shelf.draw(
                        ui,
                        art,
                        boxat(x, y, w, 0.),
                        self.rails.entry(name.into()).or_default(),
                        self.prefs.compact,
                        self.prefs.spoilers,
                        &mut open,
                        &mut selection,
                    )
                };
            // These are independent rows even when only one episode is in progress.
            y += render(
                ui,
                x,
                y,
                width,
                "Continue Watching",
                &ongoing,
                Layout::Resume,
            );
            y += render(ui, x, y, width, picks_name, &picks, Layout::Wide);
            let n = ranked.len();
            if n > 0 {
                let title = match self.tab {
                    Tab::Movies => "Top Rated Movies",
                    Tab::Series => "Top Rated Series",
                    _ => "Top Rated",
                };
                y += render(ui, x, y, width, title, &ranked, Layout::Ranked)
            }
            for (name, titles) in &rows {
                let mode = if name == "Top Rated" {
                    Layout::Ranked
                } else {
                    Layout::Poster
                };
                y += render(ui, x, y, width, name, titles, mode);
            }
            ui.set_min_height(y - top);
        });
        if let Some(result) = selection {
            self.handle_selection(result);
        } else if let Some(t) = dismiss {
            self.dismiss_recommendation(&t);
            ui.ctx().request_repaint();
        } else if surprise {
            if let Some(t) = self.home.surprise(&self.lib, self.tab, opts, server) {
                self.open(t);
            }
        } else if let Some(t) = save {
            self.toggle_watchlist(t);
        }
        if let Some((t, play)) = open {
            if play { self.play(t) } else { self.open(t) }
        }
        output.state.offset.y > 8.
    }
}

// Keep the full Watchlist in Saved. The Home row skips anything already
// featured or in progress so it won't repeat the same title on the page.
fn add_watchlist<'a>(
    feed: &mut discovery::Discovery<'a>,
    saved: Vec<&'a Title>,
    ongoing: &[&Title],
) {
    if saved.is_empty() {
        return;
    }
    let active: std::collections::HashSet<_> = ongoing
        .iter()
        .flat_map(|t| [t.key.as_str(), t.show_key.as_str()])
        .chain(feed.featured.iter().map(|t| t.key.as_str()))
        .chain(feed.picks.iter().map(|t| t.key.as_str()))
        .filter(|s| !s.is_empty())
        .collect();
    let mut keys = std::collections::HashSet::new();
    let watchlist: Vec<_> = saved
        .into_iter()
        .filter(|t| !active.contains(t.key.as_str()) && keys.insert(t.key.as_str()))
        .take(24)
        .collect();
    if watchlist.is_empty() {
        return;
    }
    let elsewhere = |t: &&Title| !keys.contains(t.key.as_str());
    feed.ranked.retain(elsewhere);
    for (_, items) in &mut feed.rows {
        items.retain(elsewhere);
    }
    feed.rows.retain(|(_, items)| !items.is_empty());
    feed.rows.insert(
        1.min(feed.rows.len()),
        ("From Your Watchlist".to_owned(), watchlist),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn watchlist_on_home_preserves_order_and_avoids_repeated_titles() {
        let item = |key: &str| Title {
            key: key.into(),
            ..Default::default()
        };
        let a = item("movie");
        let b = item("series");
        let c = item("unrelated");
        let pick = item("pick");
        let d = item("ongoing");
        let ep = Title {
            show_key: d.key.clone(),
            ..item("episode")
        };
        let mut feed = discovery::Shelves {
            featured: vec![&a],
            picks: vec![&pick],
            ranked: vec![&b],
            rows: vec![("New Releases".into(), vec![&c, &b])],
        };
        add_watchlist(&mut feed, vec![&d, &b, &a, &b, &pick], &[&ep]);
        assert_eq!(feed.featured.len(), 1);
        assert_eq!(feed.picks.len(), 1);
        assert!(feed.ranked.is_empty());
        assert_eq!(feed.rows.len(), 2);
        assert_eq!(feed.rows[0].1.len(), 1);
        assert_eq!(feed.rows[1].0, "From Your Watchlist");
        assert_eq!(
            feed.rows[1]
                .1
                .iter()
                .map(|t| t.key.as_str())
                .collect::<Vec<_>>(),
            ["series"]
        );
    }
    #[test]
    fn episode_caption_puts_the_episode_number_before_the_series() {
        let t = Title {
            kind: "episode".into(),
            extra: "Example   ·   S2 E3".into(),
            ..Default::default()
        };
        assert_eq!(poster_caption(&t), "S2 E3  ·  Example");
    }
    #[test]
    fn captions_preserve_roles_and_report_unwatched_episode_counts() {
        let mut series = Title {
            kind: "show".into(),
            year: 2022,
            meta: "2022   ·   2 seasons".into(),
            remaining: Some(1),
            ..Default::default()
        };
        assert_eq!(poster_caption(&series), "2022  ·  1 episode left");
        series.remaining = Some(15);
        assert_eq!(poster_caption(&series), "2022  ·  15 episodes left");
        series.extra = "Guest".into();
        assert_eq!(poster_caption(&series), "Guest");
        series.extra.clear();
        series.watched = true;
        assert_eq!(poster_caption(&series), "2022  ·  2 seasons");
        series.watched = false;
        series.remaining = None;
        assert_eq!(poster_caption(&series), "2022  ·  2 seasons");
    }

    #[test]
    fn next_episode_number_is_displayed_once() {
        let mut episode = Title {
            kind: "episode".into(),
            season: 2,
            episode: 3,
            name: "Episode 3".into(),
            extra: "My show   ·   S2 E3".into(),
            ..Default::default()
        };
        assert_eq!(wide_title(&episode), ("My show", String::new()));
        episode.name = "The Finale".into();
        assert_eq!(wide_title(&episode), ("My show", "The Finale".into()));
        episode.offset = 130.;
        assert_eq!(
            wide_title(&episode),
            ("My show", "S2 E3  ·  The Finale".into())
        );
    }

    #[test]
    fn only_a_key_towards_hidden_cards_pages_a_row() {
        let ctx = Context::default();
        let id = Id::new("last-card");
        ctx.memory_mut(|m| m.request_focus(id));
        ctx.data_mut(|d| d.insert_temp(id.with("edges"), (false, true)));
        let mut raw = RawInput::default();
        for key in [Key::ArrowUp, Key::ArrowLeft, Key::ArrowRight, Key::Enter] {
            raw.events.push(Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
        }
        page_key(&ctx, &mut raw);
        assert_eq!(raw.events.len(), 3);
        assert!(!raw.events.iter().any(|e| matches!(
            e,
            Event::Key {
                key: Key::ArrowRight,
                ..
            }
        )));
        assert_eq!(
            ctx.data_mut(|d| d.remove_temp::<bool>(id.with("step"))),
            Some(true)
        );
    }
}
