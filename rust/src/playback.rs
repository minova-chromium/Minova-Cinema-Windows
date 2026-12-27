use super::*;

// Keep keyboard focus in the active set of controls. Letting egui choose
// among all widgets also includes the video canvas and window buttons.
fn step_id() -> Id {
    Id::new("player-nav-step")
}

fn plain(modifiers: Modifiers) -> bool {
    !modifiers.ctrl && !modifiers.command && !modifiers.alt
}

pub(super) fn navigation_input(ctx: &Context, raw: &mut RawInput) {
    let mut amount = 0i32;
    let mut arrow = Vec2::ZERO;
    let focused = ctx.memory(|m| m.focused());
    // egui-winit marks repeated presses only after the raw input hook.
    // Do not let a held key double-activate or dismiss subsequent menus.
    let mut held = ctx.input(|i| i.keys_down.clone());
    raw.events.retain(|event| {
        let Event::Key {
            key,
            pressed,
            modifiers,
            repeat,
            ..
        } = event
        else {
            return true;
        };
        if !pressed {
            held.remove(key);
            return true;
        }
        if !plain(*modifiers) {
            return true;
        }
        let direction = match key {
            Key::Tab if modifiers.shift => -1,
            Key::Tab => 1,
            Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight => {
                if focused.is_none() && amount == 0 {
                    return true;
                }
                arrow = match key {
                    Key::ArrowUp => Vec2::UP,
                    Key::ArrowDown => Vec2::DOWN,
                    Key::ArrowLeft => Vec2::LEFT,
                    _ => Vec2::RIGHT,
                };
                return false;
            }
            _ => return !repeat && held.insert(*key),
        };
        amount += direction;
        false
    });
    ctx.data_mut(|d| d.insert_temp(step_id(), (amount, arrow)));
}

// Prefer controls in the same row or column when the toolbar spans
// multiple rows. Do not wrap an arrow key onto the opposite edge.
fn neighbor(
    ids: &[Id],
    current: Id,
    direction: Vec2,
    position: impl Fn(Id) -> Option<Pos2>,
) -> Option<Id> {
    let start = position(current)?;
    ids.iter()
        .filter_map(|&candidate| {
            let delta = position(candidate)? - start;
            let distance = delta.dot(direction);
            let lateral = delta.dot(direction.rot90()).abs();
            (distance > 3.).then_some((candidate, distance + 2.2 * lateral))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|pair| pair.0)
}

fn focus_target(ids: &[Id], active: Option<Id>, amount: i32, modal: bool) -> Option<Id> {
    if ids.is_empty() {
        return None;
    }
    let index = ids.iter().position(|&id| Some(id) == active);
    if amount == 0 {
        return index.map(|i| ids[i]).or_else(|| modal.then_some(ids[0]));
    }
    let start = index.map_or(if amount > 0 { -1 } else { 0 }, |i| i as i32);
    Some(ids[(start + amount).rem_euclid(ids.len() as i32) as usize])
}

pub(super) fn navigate(ui: &Ui, ids: &[Id], modal: bool) {
    let (step, arrow) = ui
        .data_mut(|d| d.remove_temp::<(i32, Vec2)>(step_id()))
        .unwrap_or_default();
    let previous = ui.memory(|m| m.focused());
    let mut target = focus_target(ids, previous, step, modal);
    if let Some(current) = target
        && arrow != Vec2::ZERO
        && let Some(next) = neighbor(ids, current, arrow, |id| {
            ui.ctx()
                .read_response(id)
                .map(|response| response.rect.center())
        })
    {
        target = Some(next);
    }
    if previous != target {
        if modal && let Some(id) = target {
            ui.data_mut(|d| d.insert_temp(menu_rows(), id));
        }
        ui.memory_mut(|m| {
            if let Some(id) = target {
                m.request_focus(id);
            } else if let Some(id) = previous {
                m.surrender_focus(id);
            }
        });
        ui.ctx().request_repaint();
    }
}

fn menu_rows() -> Id {
    Id::new("player-menu-choices")
}

// Register only enabled choices, including those outside the visible scroll area.
pub(super) fn menu_focus(ui: &Ui, response: &Response) {
    ui.data_mut(|d| {
        d.get_temp_mut_or_default::<Vec<Id>>(menu_rows())
            .push(response.id);
    });
    if response.has_focus() && ui.data(|d| d.get_temp::<Id>(menu_rows()) == Some(response.id)) {
        ui.data_mut(|d| d.remove::<Id>(menu_rows()));
        response.scroll_to_me(None);
    }
}

fn output_name(ui: &Ui, p: &video::Player) -> String {
    let id = p.get("audio-device");
    if id.is_empty() || id == "auto" {
        return "Windows default".into();
    }
    // Enumerate the device list only when the selected endpoint changes.
    let key = ui.id().with("playback-device");
    if let Some((saved, label)) = ui.data(|d| d.get_temp::<(String, String)>(key))
        && saved == id
    {
        return label;
    }
    let count = p
        .get("audio-device-list/count")
        .parse::<usize>()
        .unwrap_or(0);
    for i in 0..count.min(60) {
        if p.get(&format!("audio-device-list/{i}/name")) == id {
            let label = p.get(&format!("audio-device-list/{i}/description"));
            if !label.is_empty() {
                ui.data_mut(|d| d.insert_temp(key, (id, label.clone())));
                return label;
            }
        }
    }
    "Unavailable".into()
}

fn track_label(get: impl Fn(&str) -> String, id: &str) -> String {
    let lang = controls::language_name(&get("lang"));
    let title = get("title");
    let mut labels = Vec::new();
    if !lang.is_empty() {
        labels.push(lang.clone());
    }
    if !title.trim().is_empty() && !title.trim().eq_ignore_ascii_case(&lang) {
        labels.push(title.trim().to_owned());
    }
    if labels.is_empty() {
        labels.push(format!("Track {id}"));
    }
    let lower = title.to_lowercase();
    for (flag, label) in [
        ("forced", "Forced"),
        ("hearing-impaired", "SDH"),
        ("visual-impaired", "Audio description"),
    ] {
        if get(flag) == "yes" && !lower.contains(&label.to_lowercase()) {
            labels.push(label.to_owned());
        }
    }
    let codec = get("codec").to_ascii_uppercase();
    if !codec.is_empty() {
        labels.push(match codec.as_str() {
            "DVD_SUBTITLE" => "DVD".into(),
            "HDMV_PGS_SUBTITLE" => "PGS".into(),
            "SUBRIP" => "SRT".into(),
            _ => codec,
        });
    }
    let channels = get("audio-channels");
    let implied = match channels.as_str() {
        "1" => lower.contains("mono"),
        "2" => lower.contains("stereo"),
        "6" => lower.contains("5.1"),
        "8" => lower.contains("7.1"),
        _ => false,
    };
    if !implied && !channels.is_empty() && channels != "0" {
        labels.push(match channels.as_str() {
            "1" => "Mono".into(),
            "2" => "Stereo".into(),
            _ => format!("{channels} channels"),
        });
    }
    labels.join("  ·  ")
}

fn track_name(p: &video::Player, kind: &str, prop: &str) -> String {
    let id = p.get(prop);
    if id.is_empty() || id == "no" || id == "0" {
        return "Off".into();
    }
    track_label(|key| p.get(&format!("current-tracks/{kind}/{key}")), &id)
}

fn player_header(ui: &Ui, current: &Playback, width: f32) {
    if let Some(t) = current.item.as_ref().filter(|t| t.kind == "episode") {
        let series = t
            .extra
            .rsplit_once("   ·   S")
            .map_or(t.extra.as_str(), |(name, _)| name);
        let tag = format!("S{} E{}", t.season, t.episode);
        let b = text(ui, pos2(83., 50.), &tag, 14., CYAN, "bold");
        if !series.is_empty() {
            lines(
                ui,
                pos2(b.right() + 11., 40.),
                series,
                (width - b.width() - 11.).max(40.),
                1,
                14.,
                WHITE,
                "semibold",
            );
        }
        lines(ui, pos2(83., 59.), &t.name, width, 1, 20., WHITE, "bold");
    } else {
        lines(
            ui,
            pos2(83., 48.),
            &current.title,
            width,
            1,
            22.,
            WHITE,
            "semibold",
        );
    }
}

// Use most of the slider for ordinary listening. A notch marks original gain.
const NORMAL_END: f32 = 0.63;
fn volume_fraction(value: f64) -> f32 {
    let v = value.clamp(0., 250.) as f32;
    if v <= 100. {
        v / 100. * NORMAL_END
    } else {
        NORMAL_END + (v - 100.) / 150. * (1. - NORMAL_END)
    }
}
fn volume_at(fraction: f32) -> f64 {
    let f = fraction.clamp(0., 1.);
    let value = if f <= NORMAL_END {
        f / NORMAL_END * 100.
    } else {
        100. + (f - NORMAL_END) / (1. - NORMAL_END) * 150.
    };
    value.round() as f64
}

fn volume_slider(ui: &Ui, p: &mut video::Player, b: Rect) {
    let y = b.center().y;
    let zero = b.left();
    let normal = zero + b.width() * NORMAL_END;
    let slider = ui
        .interact(
            b.expand2(vec2(1., 13.)),
            Id::new("volume"),
            Sense::click_and_drag(),
        )
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Volume · 100% is original • Boost up to 250%");
    if let Some(pt) = slider.interact_pointer_pos() {
        p.change_volume(if (pt.x - normal).abs() < 2. {
            100.
        } else {
            volume_at((pt.x - zero) / b.width())
        });
    }
    let active = p.volume > 100.;
    let tip = zero + b.width() * volume_fraction(p.volume);
    let boost = Color32::from_rgb(122, 190, 255);
    let boost_label = if active {
        boost
    } else {
        Color32::from_rgb(192, 210, 226)
    };
    fill(ui, b, 3, Color32::from_white_alpha(86));
    fill(
        ui,
        boxat(normal, b.top(), b.right() - normal, b.height()),
        2,
        Color32::from_rgba_unmultiplied(55, 127, 207, 170),
    );
    fill(
        ui,
        boxat(zero, b.top(), tip.min(normal) - zero, b.height()),
        2,
        CYAN,
    );
    if active {
        fill(
            ui,
            boxat(normal, b.top(), tip - normal, b.height()),
            2,
            boost,
        );
    }
    fill(ui, boxat(normal - 1., y - 6., 2., 12.), 1, WHITE);
    center(ui, pos2(normal, y - 16.), "100%", 11., WHITE, "semibold");
    center(
        ui,
        pos2((normal + b.right()) * 0.5, y + 15.),
        "Boost",
        12.,
        boost_label,
        "semibold",
    );
    ui.painter().circle_filled(
        pos2(tip, y),
        if slider.hovered() || slider.dragged() {
            6.
        } else {
            5.
        },
        WHITE,
    );
    let reset = Rect::from_center_size(pos2(b.right() + 35., y), vec2(57., 34.));
    let a = hit(ui, reset, "volume-reset").on_hover_text("Reset volume to 100%");
    a.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Reset volume to 100%"));
    let hot = a.hovered() || a.has_focus();
    if hot || active {
        fill(
            ui,
            reset,
            8,
            if hot {
                RAISED
            } else {
                Color32::from_rgb(18, 42, 63)
            },
        );
    }
    let value = format!("{:.0}%", p.volume);
    center(
        ui,
        reset.center(),
        if hot { "Reset" } else { &value },
        14.,
        if active { boost } else { WHITE },
        "semibold",
    );
    if a.clicked() {
        p.change_volume(100.);
    }
}

fn picture_help(mode: Mode, allowed: bool) -> &'static str {
    match mode {
        Mode::High if !allowed => "Requires a dedicated GPU with 2 GB of VRAM",
        Mode::Ultra if !allowed => "Requires a dedicated GPU with 6 GB of VRAM",
        Mode::Original => "Standard scaling for every resolution",
        Mode::Balanced => "Smooth scaling for video up to 1080p",
        Mode::High => "Recovers detail when enlarged beyond 1.3×",
        Mode::Ultra => "Most detail beyond 1.3×, highest GPU load",
        Mode::Auto => "Adapts to video size and GPU performance",
    }
}

fn audio_tabs(ui: &mut Ui, panel: Rect, menu: &mut String, p: &video::Player) {
    let inset = panel.left() + 18.;
    for (i, (label, value)) in [
        ("Track", track_name(p, "audio", "aid")),
        ("Output", output_name(ui, p)),
    ]
    .into_iter()
    .enumerate()
    {
        let y = panel.top() + 61. + i as f32 * 23.;
        text(ui, pos2(inset + 3., y), label, 14., DIM, "body");
        lines(
            ui,
            pos2(inset + 68., y - 10.),
            &value,
            panel.width() - 105.,
            1,
            14.,
            WHITE,
            "semibold",
        );
        ui.interact(
            boxat(inset, y - 10., panel.width() - 36., 21.),
            ui.id().with(("current-audio", i)),
            Sense::hover(),
        )
        .on_hover_text(value);
    }
    let strip = boxat(inset, panel.top() + 104., panel.width() - 36., 38.);
    fill(ui, strip, 10, INK);
    for (i, (label, tab)) in [("Language & tracks", "Audio"), ("Output device", "Output")]
        .into_iter()
        .enumerate()
    {
        let b = boxat(
            strip.left() + i as f32 * strip.width() / 2.,
            strip.top(),
            strip.width() / 2.,
            strip.height(),
        )
        .shrink(2.);
        let a = hit(ui, b, ("audio-tab", tab));
        if a.clicked() {
            *menu = tab.to_owned();
        }
        let active = menu == tab;
        if active || a.hovered() || a.has_focus() {
            fill(
                ui,
                b,
                8,
                if active {
                    Color32::from_rgb(10, 55, 64)
                } else {
                    RAISED
                },
            );
        }
        if a.has_focus() {
            border(ui, b, 8, CYAN);
        }
        center(
            ui,
            b.center(),
            label,
            14.,
            if active { CYAN } else { WHITE },
            "semibold",
        );
    }
}

fn menu_choice(ui: &mut Ui, icon: &str, label: &str, note: &str) -> bool {
    let (b, a) = ui.allocate_exact_size(vec2(ui.available_width().min(347.), 51.), Sense::click());
    menu_focus(ui, &a);
    if a.hovered() || a.has_focus() {
        fill(ui, b, 9, RAISED);
    }
    glyph(ui, b.left_center() + vec2(21., 0.), icon, 17., CYAN);
    text(
        ui,
        b.left_center() + vec2(48., -9.),
        label,
        15.,
        WHITE,
        "semibold",
    );
    text(ui, b.left_center() + vec2(48., 11.), note, 13., DIM, "body");
    a.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

pub(super) fn info_row(ui: &mut Ui, label: &str, value: &str) {
    let value = if value.is_empty() { "—" } else { value };
    let width = ui.available_width().min(343.);
    let mut job = text::LayoutJob::simple(
        value.to_owned(),
        font(14., "semibold"),
        WHITE,
        (width - 118.).max(60.),
    );
    job.wrap.max_rows = 2;
    let galley = ui.painter().layout_job(job);
    let (row, response) =
        ui.allocate_exact_size(vec2(width, galley.size().y + 10.), Sense::hover());
    if galley.elided {
        response.on_hover_text(value);
    }
    text(ui, row.min + vec2(0., 14.), label, 14., DIM, "body");
    ui.painter().galley(row.min + vec2(118., 5.), galley, WHITE);
}

fn playback_info(
    ui: &mut Ui,
    p: &video::Player,
    current: &Playback,
    markers: &markers::Markers,
    state: &tuning::State,
) {
    let source_rate = ["container-fps", "estimated-vf-fps"]
        .into_iter()
        .filter_map(|key| p.get(key).parse::<f64>().ok())
        .find(|f| f.is_finite() && *f > 0.)
        .map(|fps| format!("{fps:.3} fps"))
        .unwrap_or_default();
    let source = if p.frames == 0 {
        "Opening…"
    } else {
        current.delivery_label()
    };
    info_row(ui, "Playback", source);
    if let Some(version) = current.item.as_ref().and_then(editions::current) {
        info_row(ui, "Version", &version.label());
    }
    if current.source == Source::PlexStream {
        info_row(ui, "Reason", &current.reason);
        info_row(ui, "Stream limit", current.diagnostics.limit.label());
        if let Some(action) = current.diagnostics.video_action() {
            info_row(ui, "Plex video", action);
        }
        if let Some(action) = current.diagnostics.audio_action() {
            info_row(ui, "Plex audio", action);
        }
    } else if !current.reason.is_empty() {
        info_row(ui, "Delivery", &current.reason);
    }
    if let Some(t) = &current.item
        && t.original_width > 0
        && t.original_height > 0
    {
        info_row(
            ui,
            "Original file",
            &format!("{} × {}", t.original_width, t.original_height),
        );
    }
    info_row(
        ui,
        "Playing at",
        &format!("{} × {}", p.get("width"), p.get("height")),
    );
    let gamma = p.get("video-params/gamma");
    let signal = stream::video_signal(
        &gamma,
        &p.get("video-params/colormatrix"),
        &p.get("current-tracks/video/dolby-vision-profile"),
    );
    info_row(ui, "Video signal", signal);
    info_row(ui, "Frame rate", &source_rate);
    if current.item.is_some() {
        info_row(ui, "Seek previews", markers.preview_status());
    }
    ui.separator();
    info_row(ui, "Output", &output_name(ui, p));
    info_row(ui, "Audio track", &track_name(p, "audio", "aid"));
    info_row(ui, "Channels", &p.get("audio-params/hr-channels"));
    info_row(ui, "Subtitles", &track_name(p, "sub", "sid"));
    let offset = p
        .get("avsync")
        .parse::<f64>()
        .map(|n| format!("{n:+.1} ms", n = n * 1000.))
        .unwrap_or_default();
    info_row(ui, "A/V offset", &offset);
    state.info(ui);
    ui.separator();
    info_row(ui, "Enhancement", p.quality.active.name());
    info_row(ui, "Shadow detail", p.shadow.label());
    let tech = ui.collapsing("Technical details", |ui| {
        info_row(ui, "GPU", &p.quality.gpu.name);
        info_row(ui, "Frame time", &format!("{:.2} ms", p.quality.render_ms));
        info_row(ui, "Dropped frames", &p.quality.drops.to_string());
        info_row(ui, "Video", &p.get("video-codec"));
        info_row(ui, "Video decoder", &p.get("hwdec-current"));
        info_row(ui, "Transfer", &gamma);
        info_row(ui, "Audio codec", &p.get("audio-codec-name"));
        info_row(ui, "Scaling", &p.get("scale"));
        info_row(ui, "Renderer", &p.get("current-vo"));
    });
    menu_focus(ui, &tech.header_response);
}

pub(super) fn option(ui: &mut Ui, label: &str, selected: bool) -> bool {
    let w = ui.available_width().min(343.);
    let mut job = text::LayoutJob::simple(
        label.to_owned(),
        font(15., "semibold"),
        if selected { CYAN } else { WHITE },
        w - 48.,
    );
    job.wrap.max_rows = 2;
    let galley = ui.painter().layout_job(job);
    let (b, a) = ui.allocate_exact_size(vec2(w, (galley.size().y + 15.).max(40.)), Sense::click());
    menu_focus(ui, &a);
    if a.hovered() || a.has_focus() || selected {
        fill(
            ui,
            b,
            8,
            if selected {
                Color32::from_rgb(10, 55, 64)
            } else {
                RAISED
            },
        );
    }
    if selected {
        glyph(ui, b.left_center() + vec2(17., 0.), CHECK, 14., CYAN);
    }
    if a.has_focus() {
        border(ui, b, 8, CYAN);
    }
    ui.painter().galley(
        b.left_center() + vec2(36., -galley.size().y * 0.5),
        galley,
        WHITE,
    );
    a.on_hover_text(label)
        .on_hover_cursor(CursorIcon::PointingHand)
        .clicked()
}

fn track_menu(
    ui: &mut Ui,
    menu: &str,
    p: &video::Player,
    controls: &mut controls::Controls,
    data: &mut controls::PreferencesData,
) -> bool {
    if menu == "Output" {
        let active = p.get("audio-device");
        if option(ui, "Windows default", active.is_empty() || active == "auto") {
            return controls.select(p, data, "audio-device", "auto", None);
        }
        let count = p
            .get("audio-device-list/count")
            .parse::<usize>()
            .unwrap_or_default()
            .min(60);
        for i in 0..count {
            let base = format!("audio-device-list/{i}");
            let id = p.get(&format!("{base}/name"));
            if id.starts_with("wasapi/") {
                let name = p.get(&format!("{base}/description"));
                let label = if name.is_empty() {
                    format!("Output {i}")
                } else {
                    name
                };
                if option(ui, &label, active == id) {
                    return controls.select(p, data, "audio-device", &id, None);
                }
            }
        }
        return false;
    }
    let audio = menu == "Audio";
    let (kind, prop) = if audio {
        ("audio", "aid")
    } else {
        ("sub", "sid")
    };
    let active = p.get(prop);
    if !audio && option(ui, "Off", matches!(active.as_str(), "no" | "0" | "")) {
        return controls.select(p, data, "sid", "no", None);
    }
    let count = p
        .get("track-list/count")
        .parse::<usize>()
        .unwrap_or_default()
        .min(150);
    let mut tracks = Vec::new();
    for i in 0..count {
        let get = |key: &str| p.get(&format!("track-list/{i}/{key}"));
        if get("type") != kind {
            continue;
        }
        let id = get("id");
        tracks.push((i, track_label(get, &id), id));
    }
    for (i, label, id) in &tracks {
        let distinct = if tracks.iter().any(|(j, other, _)| j != i && label == other) {
            format!("{label}  ·  Track {id}")
        } else {
            label.clone()
        };
        if option(ui, &distinct, active == *id) {
            return controls.select(p, data, prop, id, Some(*i));
        }
    }
    if tracks.is_empty() {
        ui.add_space(12.);
        ui.label(
            RichText::new(if audio {
                "No audio tracks available for this video."
            } else {
                "No subtitles available for this video."
            })
            .color(DIM)
            .font(font(14., "body")),
        );
    }
    false
}

impl Preview {
    pub fn save_position(&mut self) {
        if self.qa.is_some() || self.current.as_ref().is_none_or(|c| c.trailer) {
            return;
        }
        if let Some(p) = &self.player {
            self.prefs.volume = Some(p.volume);
            self.tuning.remember(&mut self.prefs.tuning, p);
            if let Some(current) = &self.current
                && current.source == Source::Local
            {
                let key = current.path.clone();
                if p.finished || p.duration > 0. && p.position > p.duration - 3. {
                    self.prefs.resume.insert(key, 0.);
                } else if p.position > 0. {
                    self.prefs.resume.insert(key, p.position);
                }
            }
            self.prefs.write();
            self.last_saved = Instant::now();
        }
    }
    pub fn stop_reporting(&mut self) {
        if let (Some(h), Some(p)) = (&mut self.history, &self.player)
            && let Some(item) = h.position(p, true)
        {
            for t in self
                .lib
                .movies
                .iter_mut()
                .chain(&mut self.episodes)
                .chain(&mut self.detail)
            {
                if t.key == item.key {
                    t.offset = item.offset;
                    t.watched = item.watched
                }
            }
            self.reset_discovery();
            self.lib.ongoing.retain(|t| t.key != item.key);
            if item.offset > 0. {
                self.lib.ongoing.insert(0, item)
            }
        }
    }
    pub(super) fn end_stream(&mut self, closing: bool) {
        let Some(current) = &self.current else { return };
        if current.source == Source::PlexStream
            && let Some(server) = self.server.clone()
            && let Some(path) = stream::stop_path(&current.path)
        {
            let stop = move || {
                let _ = server.notify(&path);
            };
            if closing {
                stop()
            } else {
                self.host_session.cleanups.push(std::thread::spawn(stop));
            }
        }
    }
    pub(super) fn leave_player(&mut self, ui: &Ui) {
        navigate(ui, &[], false);
        self.popout.restore(ui.ctx());
        self.send_progress();
        self.save_position();
        self.stop_reporting();
        self.end_stream(false);
        self.current = None;
        self.markers = Default::default();
        self.controls = Default::default();
        self.menu.clear();
        ui.ctx().request_repaint();
        if let Some(p) = &mut self.player {
            p.stop()
        }
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Fullscreen(false));
    }
    pub fn playback(&mut self, ui: &mut Ui, r: Rect) {
        let ctx = ui.ctx().clone();
        let w = r.width();
        let h = r.height();
        let current = self.current.as_ref().unwrap();
        let source = current.source;
        let p = self.player.as_mut().unwrap();
        // Keep the source badge and controls visible for three seconds after
        // the first frame, even when Plex took a while preparing a stream.
        fill(ui, r, 0, Color32::BLACK);
        if let Some(id) = p.draw(&ctx, r) {
            ui.painter()
                .image(id, r, boxat(0., 0., 1., 1.), Color32::WHITE);
        }
        self.controls.update(&self.prefs.controls, p);
        self.tuning
            .update(&mut self.prefs.tuning, &mut self.controls, p, &ctx);
        if self.cinema.sleep.tick(&ctx) {
            self.leave_player(ui);
            return;
        }
        if let Some(note) = self.markers.update(&ctx, p, self.prefs.cinema) {
            self.controls.notify(note);
        }
        let episode = cinema::can_browse(current).filter(|_| self.server.is_some());
        let mut switch_episode = None;
        let chapters = self.markers.count();
        if self.menu != "Chapters" {
            self.cinema.chapter_open = false;
        }
        let key = |key| ctx.input(|i| plain(i.modifiers) && i.key_pressed(key));
        let full = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        if p.restarted || !p.ready {
            self.last_pointer = Instant::now();
        }
        if p.finished && !p.error {
            if !current.trailer
                && p.position >= p.duration - 3.
                && p.duration > 0.
                && p.position >= p.duration * 0.9
                && let Some(ep) = current.item.clone()
            {
                self.host_session.ended = matches!(ep.kind.as_str(), "episode" | "movie");
            }
            self.leave_player(ui);
            return;
        }
        let mut exit = false;
        let playable = p.ready && !p.error;
        let can_handoff = current.item.is_some() && !current.trailer && source != Source::Local;
        let mut handoff = can_handoff && playable && key(Key::H);
        let back =
            key(Key::Backspace) || ctx.input(|i| i.pointer.button_pressed(PointerButton::Extra1));
        if !self.popout.active() && (key(Key::Escape) || back) {
            if !self.menu.is_empty() {
                self.menu.clear()
            } else if full && !back {
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false))
            } else {
                exit = true
            }
        }
        // A focused button handles Enter/Space itself. Do not also pause or seek.
        let direct = playable && self.menu.is_empty() && !ctx.wants_keyboard_input();
        if direct && (key(Key::Space) || key(Key::Enter)) {
            p.toggle()
        }
        if direct && key(Key::ArrowRight) {
            p.seek(p.position + 10.)
        }
        if direct && key(Key::ArrowLeft) {
            p.seek(p.position - 10.)
        }
        if direct && key(Key::ArrowUp) {
            p.change_volume(p.volume + 5.)
        }
        if direct && key(Key::ArrowDown) {
            p.change_volume(p.volume - 5.)
        }
        let comparing = ctx.input(|i| i.focused && plain(i.modifiers) && i.key_down(Key::C));
        p.quality.compare = comparing;
        if playable {
            for (key_code, name) in [
                (Key::A, "Audio"),
                (Key::T, "Subtitles"),
                (Key::E, "Episodes"),
                (Key::K, "Chapters"),
                (Key::V, "Picture"),
                (Key::I, "Playback info"),
                (Key::S, "Shadow detail"),
            ] {
                if key(key_code) {
                    if key_code == Key::E && episode.is_none() {
                        self.controls
                            .notify("Episodes are available for Plex series");
                        continue;
                    }
                    if self.popout.active() {
                        self.popout.restore(&ctx);
                        self.menu = name.into();
                        self.last_pointer = Instant::now();
                        return;
                    }
                    self.menu = if self.menu == name || (name == "Audio" && self.menu == "Output") {
                        String::new()
                    } else {
                        name.into()
                    };
                }
            }
        }
        if key(Key::M) {
            p.command(&["cycle", "mute"])
        }
        if key(Key::R) && playable {
            p.resync();
            self.controls.notify("Resyncing audio and video");
        }
        let navigating = ctx.data(|d| {
            d.get_temp::<(i32, Vec2)>(step_id())
                .is_some_and(|(amount, arrow)| amount != 0 || arrow != Vec2::ZERO)
        });
        if navigating
            || ctx.input(|i| {
                i.pointer.delta() != Vec2::ZERO
                    || i.pointer.any_pressed()
                    || !i.keys_down.is_empty()
            })
        {
            self.last_pointer = Instant::now()
        }
        let close_rect = boxat(r.right() - 46., r.top(), 46., 36.);
        let controls_visible = self.last_pointer.elapsed().as_millis() < 3000
            || p.paused
            || p.error
            || !p.ready
            || !self.menu.is_empty();
        if !controls_visible {
            navigate(ui, &[], false);
        }
        if p.error && self.actions.exhausted() && self.popout.active() {
            self.popout.restore(&ctx);
            return;
        }
        if self.popout.active() {
            if key(Key::F) || key(Key::F11) {
                self.popout.restore(&ctx);
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
                return;
            }
            let leave = self.popout.draw(
                ui,
                r,
                p,
                controls_visible,
                current,
                self.prefs.shortcuts.label(Key::P),
                &self.markers,
            );
            self.controls.toast(ui, r);
            if !current.trailer
                && let Some(h) = &mut self.history
            {
                h.position(p, false);
            }
            if leave {
                self.leave_player(ui)
            } else if handoff {
                self.handoff()
            } else if self.last_saved.elapsed().as_secs() > 10 {
                self.save_position()
            }
            return;
        }
        if key(Key::P) && p.ready && !p.error {
            self.menu.clear();
            self.popout.enter(&ctx);
            return;
        }
        let area = ui.interact(
            boxat(
                0.,
                if controls_visible { 90. } else { 38. },
                w,
                if controls_visible { h - 214. } else { h - 38. },
            ),
            Id::new("canvas"),
            Sense::click(),
        );
        if area.clicked() {
            if self.menu.is_empty() {
                p.toggle()
            } else {
                self.menu.clear()
            }
        }
        if key(Key::F) || key(Key::F11) || area.double_clicked() {
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!full))
        }
        if !p.ready || p.error {
            prism(ui, r.center() - vec2(0., 40.), 66.);
            center(
                ui,
                r.center() + vec2(0., 22.),
                if p.error {
                    self.actions.failure_text(current)
                } else if source == Source::PlexStream {
                    "Preparing Plex stream…"
                } else {
                    "Opening video…"
                },
                19.,
                WHITE,
                "semibold",
            );
            if p.error && self.actions.exhausted() {
                let b = |x| Rect::from_center_size(r.center() + vec2(x, 88.), vec2(140., 44.));
                navigate(
                    ui,
                    &[
                        ui.id().with(("Retry", RELOAD)),
                        ui.id().with(("Go back", BACK)),
                    ],
                    true,
                );
                if action(ui, b(-78.), "Retry", RELOAD, true) {
                    self.actions.request_retry();
                    ctx.request_repaint();
                }
                if action(ui, b(78.), "Go back", BACK, false) {
                    exit = true;
                }
            } else {
                navigate(ui, &[ui.id().with("Back to library")], false);
            }
        }
        if controls_visible {
            fade(
                ui,
                boxat(0., 0., w, 170.),
                Color32::from_black_alpha(224),
                CLEAR,
                false,
            );
            fade(
                ui,
                boxat(0., h - 226., w, 226.),
                CLEAR,
                Color32::from_black_alpha(242),
                false,
            );
            if full {
                let a =
                    hit(ui, close_rect, "fullscreen-close").on_hover_text("Close Minova Cinema");
                if a.hovered() || a.has_focus() {
                    fill(ui, close_rect, 0, Color32::from_rgb(192, 35, 55));
                }
                glyph(ui, close_rect.center(), CLOSE, 13., WHITE);
                if a.clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
            if tool(ui, pos2(42., 62.), BACK, "Back to library", false) {
                exit = true
            }
            player_header(ui, current, w - 571.);
            if p.ready && !p.error && p.frames > 0 {
                let b = boxat(w - 474., 47., 143., 32.);
                fill(ui, b, 16, Color32::from_rgba_unmultiplied(3, 14, 24, 220));
                let accent = if source == Source::DirectPlay {
                    TEAL
                } else {
                    WHITE
                };
                ui.painter()
                    .circle_filled(b.left_center() + vec2(17., 0.), 3.5, accent);
                center(
                    ui,
                    b.center() + vec2(7., 0.),
                    current.delivery_label(),
                    14.,
                    accent,
                    "semibold",
                );
                let badge = hit(ui, b, "source").on_hover_text(current.delivery_hint());
                if badge.has_focus() {
                    border(ui, b, 16, CYAN);
                }
                if badge.clicked() {
                    self.menu = if self.menu == "Playback info" {
                        String::new()
                    } else {
                        "Playback info".into()
                    };
                }
            }
            let popout_label = format!("Pop out ({})", self.prefs.shortcuts.label(Key::P));
            if p.ready
                && !p.error
                && tool(ui, pos2(w - 285., 61.), "\u{e8a7}", &popout_label, false)
            {
                self.menu.clear();
                self.popout.enter(&ctx);
                return;
            }
            if !p.ready || p.error {
                if !full {
                    window(ui, r, true)
                }
                if exit {
                    self.leave_player(ui);
                }
                return;
            }
            let status = if p.quality.compare {
                "Original while held".to_string()
            } else if p.guard.checking()
                && p.quality.selected != Mode::Balanced
                && p.quality.selected != Mode::Original
            {
                "Checking GPU…".into()
            } else {
                format!("{}   ·   {}p", p.quality.active.name(), p.quality.height)
            };
            let quality_button = boxat(w - 252., 42., 218., 38.);
            let qa = hit(ui, quality_button, "Picture").on_hover_text(format!(
                "Picture quality ({})   ·   Hold {} for original",
                self.prefs.shortcuts.label(Key::V),
                self.prefs.shortcuts.label(Key::C)
            ));
            fill(
                ui,
                quality_button,
                19,
                if qa.hovered() {
                    RAISED
                } else {
                    Color32::from_black_alpha(185)
                },
            );
            border(
                ui,
                quality_button,
                19,
                if self.menu == "Picture" || qa.has_focus() {
                    CYAN
                } else {
                    Color32::from_white_alpha(55)
                },
            );
            center(
                ui,
                quality_button.center() - vec2(8., 0.),
                &status,
                14.,
                CYAN,
                "semibold",
            );
            glyph(
                ui,
                quality_button.right_center() - vec2(19., 0.),
                "\u{e70d}",
                11.,
                WHITE,
            );
            if qa.clicked() {
                self.menu = if self.menu == "Picture" {
                    String::new()
                } else {
                    "Picture".into()
                }
            }
            let y = h - 52.;
            let bar = boxat(38., h - 94., w - 76., 5.);
            let seek = ui
                .interact(
                    bar.expand2(vec2(0., 9.)),
                    Id::new("timeline"),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            fill(ui, bar, 3, Color32::from_white_alpha(75));
            let progress = (p.position / p.duration.max(0.01)).clamp(0., 1.) as f32;
            let end = bar.left() + bar.width() * progress;
            fill(
                ui,
                boxat(bar.left(), bar.top(), bar.width() * progress, 5.),
                3,
                CYAN,
            );
            self.markers.timeline(ui, bar, p.duration);
            ui.painter().circle_filled(
                pos2(end, bar.center().y),
                if seek.hovered() || seek.dragged() {
                    8.
                } else {
                    5.
                },
                CYAN,
            );
            if (seek.hovered() || seek.dragged() || seek.drag_stopped())
                && let Some(pt) = ctx.pointer_latest_pos()
            {
                let t = ((pt.x - bar.left()) / bar.width()).clamp(0., 1.) as f64 * p.duration;
                let chapter = self.markers.chapter_at(t);
                let bw = if chapter.is_some() { 245. } else { 90. };
                let b = Rect::from_center_size(
                    pos2(
                        pt.x.clamp(bw / 2. + 12., w - bw / 2. - 12.),
                        bar.top() - 34.,
                    ),
                    vec2(bw, 34.),
                );
                fill(ui, b, 7, PANEL);
                if let Some(name) = chapter {
                    text(
                        ui,
                        b.left_center() + vec2(12., 0.),
                        &clock(t),
                        14.,
                        CYAN,
                        "semibold",
                    );
                    lines(
                        ui,
                        b.min + vec2(83., 8.),
                        name,
                        bw - 94.,
                        1,
                        14.,
                        WHITE,
                        "semibold",
                    );
                } else {
                    center(ui, b.center(), &clock(t), 15., WHITE, "semibold");
                }
                self.markers.preview(ui, b.center_top(), t);
                if seek.clicked() || seek.drag_stopped() {
                    p.seek(t)
                }
            }
            ui.painter().circle_filled(pos2(58., y), 23., WHITE);
            let toggle = hit(
                ui,
                Rect::from_center_size(pos2(58., y), vec2(44., 44.)),
                "Play or pause",
            );
            if toggle.hovered() || toggle.has_focus() {
                ui.painter().circle_filled(pos2(58., y), 23., CYAN);
            }
            glyph(
                ui,
                pos2(58., y),
                if p.paused { PLAY } else { PAUSE },
                19.,
                INK,
            );
            if toggle.clicked() {
                p.toggle()
            }
            if controls::seek_button(ui, pos2(108., y), false, false) {
                p.seek(p.position - 10.);
            }
            if controls::seek_button(ui, pos2(156., y), true, false) {
                p.seek(p.position + 10.);
            }
            text(
                ui,
                pos2(193., y),
                &format!("{}  /  {}", clock(p.position), clock(p.duration)),
                16.,
                WHITE,
                "semibold",
            );
            let gap = if w < 1050. { 44. } else { 50. };
            let last = w - 46.;
            let first = last - (if episode.is_some() { 4. } else { 3. }) * gap;
            let vol = boxat(first - 252., y - 2., 158., 4.);
            let muted = p.get("mute") == "yes";
            let mute_label = format!(
                "{} ({})",
                if muted { "Unmute" } else { "Mute" },
                self.prefs.shortcuts.label(Key::M)
            );
            let fullscreen_label = format!("Fullscreen ({})", self.prefs.shortcuts.label(Key::F));
            if tool(
                ui,
                pos2(vol.left() - 34., y),
                if muted { MUTE } else { SOUND },
                &mute_label,
                false,
            ) {
                p.command(&["cycle", "mute"]);
            }
            volume_slider(ui, p, vol);
            for (n, (icon, label)) in [
                (TV, "Episodes"),
                (SUBS, "Subtitles"),
                ("\u{e7f6}", "Audio"),
                ("\u{e712}", "More"),
            ]
            .into_iter()
            .filter(|(_, name)| *name != "Episodes" || episode.is_some())
            .enumerate()
            {
                let open = self.menu == label || (label == "Audio" && self.menu == "Output");
                let child = label == "More"
                    && matches!(
                        self.menu.as_str(),
                        "Playback info" | "Shadow detail" | "Chapters" | "Sleep timer"
                    );
                if tool(
                    ui,
                    pos2(first + n as f32 * gap, y),
                    icon,
                    label,
                    open || child,
                ) {
                    if open {
                        self.menu.clear()
                    } else {
                        self.menu = label.into()
                    }
                }
            }
            if tool(
                ui,
                pos2(last, y),
                if full { SMALL } else { FULL },
                &fullscreen_label,
                false,
            ) {
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!full))
            }
            if !self.menu.is_empty() {
                let audio = matches!(self.menu.as_str(), "Audio" | "Output");
                let tracks = audio || self.menu == "Subtitles";
                let ph = match self.menu.as_str() {
                    "Picture" => 391.,
                    "Shadow detail" => 310.,
                    "More" => {
                        290. + if chapters > 0 { 54. } else { 0. }
                            + if can_handoff { 54. } else { 0. }
                    }
                    "Playback info" | "Episodes" | "Chapters" => 540.,
                    "Sleep timer" => 425.,
                    "Subtitles" | "Output" => 520.,
                    "Audio" => 448.,
                    _ => 365.,
                };
                let ph = f32::min(ph, (h - 224.).max(250.));
                let browser = matches!(self.menu.as_str(), "Episodes" | "Chapters");
                let width = if browser {
                    (w * 0.4).clamp(420., 550.)
                } else {
                    388.
                };
                let panel = boxat(w - width - 32., h - ph - 129., width, ph);
                if browser
                    && self.art.is_none()
                    && let Some(s) = self.server.clone()
                {
                    self.art = Some(art::Art::new(s, ctx.clone(), self.prefs.cache_art));
                }
                ui.interact(panel, Id::new("panel-shield"), Sense::click());
                fill(ui, panel, 16, Color32::from_rgb(12, 21, 31));
                border(ui, panel, 16, LINE);
                text(
                    ui,
                    panel.min + vec2(22., 30.),
                    if audio { "Audio" } else { &self.menu },
                    19.,
                    WHITE,
                    "bold",
                );
                if tool(
                    ui,
                    panel.right_top() + vec2(-27., 29.),
                    CLOSE,
                    "Close menu",
                    false,
                ) {
                    self.menu.clear()
                } else {
                    if audio {
                        audio_tabs(ui, panel, &mut self.menu, p);
                    }
                    if tracks {
                        let note = if self.menu == "Output" {
                            "Saved on this PC."
                        } else {
                            self.controls.scope_note()
                        };
                        text(
                            ui,
                            panel.left_bottom() + vec2(22., -20.),
                            note,
                            14.,
                            DIM,
                            "body",
                        );
                    }
                    let mut content = panel.shrink2(vec2(16., 12.));
                    content.min.y = panel.top() + if audio { 151. } else { 56. };
                    let mut season = None;
                    if self.menu == "Episodes"
                        && let (Some(t), Some(server)) = (episode, self.server.as_ref())
                    {
                        season = Some(self.cinema.season_bar(ui, panel, t, server));
                        content.min.y = panel.top() + 98.;
                    }
                    if tracks {
                        content.max.y = panel.bottom() - 38.;
                    }
                    let mut menu = ui.new_child(UiBuilder::new().max_rect(content));
                    let mut destination = None;
                    ScrollArea::vertical()
                        .id_salt(("playback-menu", &self.menu, season))
                        .auto_shrink([false, false])
                        .show(&mut menu, |ui| {
                            if self.menu == "Picture" {
                                for mode in Mode::ALL {
                                    let (row, response) =
                                        ui.allocate_exact_size(vec2(347., 46.), Sense::click());
                                    let allowed = p.quality.gpu.supports(mode);
                                    if allowed {
                                        menu_focus(ui, &response);
                                    }
                                    let active = self.prefs.quality == mode;
                                    if active || response.hovered() || response.has_focus() {
                                        fill(
                                            ui,
                                            row,
                                            9,
                                            if active {
                                                Color32::from_rgb(10, 55, 64)
                                            } else {
                                                RAISED
                                            },
                                        )
                                    }
                                    if active {
                                        glyph(
                                            ui,
                                            row.left_center() + vec2(17., 0.),
                                            CHECK,
                                            15.,
                                            CYAN,
                                        )
                                    }
                                    text(
                                        ui,
                                        row.min + vec2(36., 13.),
                                        mode.name(),
                                        15.,
                                        if active {
                                            CYAN
                                        } else if allowed {
                                            WHITE
                                        } else {
                                            DIM
                                        },
                                        "semibold",
                                    );
                                    text(
                                        ui,
                                        row.min + vec2(36., 32.),
                                        picture_help(mode, allowed),
                                        13.,
                                        DIM,
                                        "body",
                                    );
                                    if allowed
                                        && response
                                            .on_hover_cursor(CursorIcon::PointingHand)
                                            .clicked()
                                    {
                                        self.prefs.quality = mode;
                                        p.quality.select(mode);
                                        if self.qa.is_none() {
                                            self.prefs.write()
                                        }
                                    }
                                }
                                let (row, a) = ui
                                    .allocate_exact_size(vec2(347., 38.), Sense::click_and_drag());
                                p.quality.compare |= a.is_pointer_button_down_on();
                                fill(ui, row, 10, if p.quality.compare { CYAN } else { PANEL });
                                center(
                                    ui,
                                    row.center(),
                                    &format!(
                                        "Hold to view original    ·    {}",
                                        self.prefs.shortcuts.label(Key::C)
                                    ),
                                    14.,
                                    if p.quality.compare { INK } else { WHITE },
                                    "semibold",
                                );
                                let (r, _) =
                                    ui.allocate_exact_size(vec2(347., 30.), Sense::hover());
                                center(ui, r.center(), p.quality.reason(), 14., CYAN, "semibold");
                            } else if self.menu == "Shadow detail" {
                                if self.controls.shadow_menu(ui, p, &mut self.prefs.controls)
                                    && self.qa.is_none()
                                {
                                    self.prefs.write()
                                }
                            } else if self.menu == "Playback info" {
                                playback_info(ui, p, current, &self.markers, &self.tuning);
                            } else if self.menu == "Episodes" {
                                if let Some(t) = episode
                                    && let Some(selected) = self.cinema.browser(
                                        ui,
                                        t,
                                        &mut self.art,
                                        self.prefs.spoilers,
                                    )
                                {
                                    if selected.key != t.key {
                                        switch_episode = Some(selected);
                                    }
                                    destination = Some("");
                                }
                            } else if self.menu == "Chapters" {
                                if self.markers.menu(
                                    ui,
                                    p,
                                    &mut self.art,
                                    !self.cinema.chapter_open,
                                ) {
                                    destination = Some("");
                                }
                                self.cinema.chapter_open = chapters > 0;
                            } else if self.menu == "Sleep timer" {
                                if self.cinema.sleep.menu(ui) {
                                    self.controls.notify(
                                        if self.cinema.sleep == cinema::Sleep::Off {
                                            "Sleep timer off"
                                        } else {
                                            "Sleep timer set"
                                        },
                                    );
                                    destination = Some("");
                                }
                            } else if self.menu == "More" {
                                if chapters > 0
                                    && menu_choice(
                                        ui,
                                        "\u{e8fd}",
                                        "Chapters",
                                        &format!(
                                            "{chapters} chapters   ·   Jump to a scene  ({})",
                                            self.prefs.shortcuts.label(Key::K)
                                        ),
                                    )
                                {
                                    destination = Some("Chapters");
                                }
                                if menu_choice(
                                    ui,
                                    "\u{e823}",
                                    "Sleep timer",
                                    &self.cinema.sleep.label(),
                                ) {
                                    destination = Some("Sleep timer");
                                }
                                if menu_choice(
                                    ui,
                                    "\u{e706}",
                                    "Shadow detail",
                                    &format!(
                                        "{}  ·  Brighten dark scenes  ({})",
                                        p.shadow.label(),
                                        self.prefs.shortcuts.label(Key::S)
                                    ),
                                ) {
                                    destination = Some("Shadow detail");
                                }
                                if menu_choice(
                                    ui,
                                    INFO,
                                    "Playback info",
                                    &format!(
                                        "Stream, video and audio details  ({})",
                                        self.prefs.shortcuts.label(Key::I)
                                    ),
                                ) {
                                    destination = Some("Playback info");
                                }
                                if menu_choice(
                                    ui,
                                    RELOAD,
                                    "Resync audio and video",
                                    &format!(
                                        "Realign playback at this position  ({})",
                                        self.prefs.shortcuts.label(Key::R)
                                    ),
                                ) {
                                    p.resync();
                                    self.controls.notify("Resyncing audio and video");
                                    destination = Some("");
                                }
                                if can_handoff
                                    && menu_choice(
                                        ui,
                                        "\u{e8ab}",
                                        "Continue elsewhere",
                                        &format!(
                                            "Save to Plex and close the player  ({})",
                                            self.prefs.shortcuts.label(Key::H)
                                        ),
                                    )
                                {
                                    handoff = true;
                                    destination = Some("");
                                }
                            } else if tracks {
                                let selected = track_menu(
                                    ui,
                                    &self.menu,
                                    p,
                                    &mut self.controls,
                                    &mut self.prefs.controls,
                                );
                                let tuned =
                                    self.tuning.menu(ui, &self.menu, p, &mut self.prefs.tuning);
                                if selected {
                                    self.tuning.update(
                                        &mut self.prefs.tuning,
                                        &mut self.controls,
                                        p,
                                        &ctx,
                                    );
                                }
                                if (selected || tuned) && self.qa.is_none() {
                                    self.prefs.write();
                                }
                                if selected {
                                    destination = Some("");
                                }
                            }
                        });
                    if let Some(target) = destination {
                        self.menu = target.to_owned();
                    }
                }
            }
            let rows = ui.data_mut(|d| d.remove_temp::<Vec<Id>>(menu_rows()));
            let id = ui.id();
            if self.menu.is_empty() {
                let mut buttons = vec![
                    id.with("Play or pause"),
                    id.with(("seek-ten", false)),
                    id.with(("seek-ten", true)),
                    id.with(mute_label.as_str()),
                    id.with("volume-reset"),
                    id.with("Subtitles"),
                    id.with("Audio"),
                    id.with("More"),
                    id.with(fullscreen_label.as_str()),
                    id.with("Back to library"),
                ];
                if episode.is_some() {
                    buttons.insert(5, id.with("Episodes"));
                }
                if p.frames > 0 {
                    buttons.push(id.with("source"));
                }
                buttons.extend([id.with(popout_label.as_str()), id.with("Picture")]);
                for label in ["Skip Intro", "Skip Credits"] {
                    let skip = id.with((label, NEXT));
                    if ctx.read_response(skip).is_some() {
                        buttons.push(skip);
                    }
                }
                navigate(ui, &buttons, false);
            } else {
                let mut choices = rows.unwrap_or_default();
                if matches!(self.menu.as_str(), "Audio" | "Output") {
                    choices.extend([
                        id.with(("audio-tab", "Audio")),
                        id.with(("audio-tab", "Output")),
                    ]);
                }
                choices.push(id.with("Close menu"));
                navigate(ui, &choices, true);
            }
        } else if full {
            ctx.set_cursor_icon(CursorIcon::None)
        }
        if !full {
            window(ui, r, true)
        }
        if !exit && !p.error && p.ready {
            self.markers
                .skip(ui, r, p, controls_visible, !self.menu.is_empty());
        }
        self.controls.toast(ui, r);
        if !exit
            && !p.error
            && !current.trailer
            && let Some(h) = &mut self.history
        {
            h.position(p, false);
        }
        if let Some(target) = switch_episode {
            if self.cinema.sleep == cinema::Sleep::End {
                self.cinema.sleep = cinema::Sleep::Off;
            }
            self.host_session.episode = Some(target);
            self.leave_player(ui);
        } else if handoff {
            self.handoff()
        } else if exit {
            self.leave_player(ui)
        } else if self.last_saved.elapsed().as_secs() > 10 {
            self.save_position()
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_stays_in_the_visible_player_or_dialog() {
        let ids = [Id::new("play"), Id::new("seek"), Id::new("audio")];
        assert_eq!(focus_target(&ids, None, 0, false), None);
        assert_eq!(focus_target(&ids, None, 1, false), Some(ids[0]));
        assert_eq!(focus_target(&ids, None, -1, false), Some(ids[2]));
        assert_eq!(focus_target(&ids, Some(ids[2]), 1, false), Some(ids[0]));
        assert_eq!(focus_target(&ids, Some(ids[0]), -1, false), Some(ids[2]));
        let menu = [Id::new("off"), Id::new("english")];
        assert_eq!(focus_target(&menu, Some(ids[2]), 0, true), Some(menu[0]));
        assert_eq!(focus_target(&ids, Some(menu[0]), 0, false), None);
        assert_eq!(focus_target(&[], Some(ids[0]), 1, true), None);
    }

    #[test]
    fn arrows_follow_control_positions_and_never_wrap() {
        let ids = [Id::new("play"), Id::new("seek"), Id::new("back")];
        let centers = [pos2(45., 700.), pos2(128., 700.), pos2(42., 28.)];
        let position = |id| ids.iter().position(|&i| i == id).map(|i| centers[i]);
        assert_eq!(neighbor(&ids, ids[0], Vec2::UP, position), Some(ids[2]));
        assert_eq!(neighbor(&ids, ids[0], Vec2::RIGHT, position), Some(ids[1]));
        assert_eq!(neighbor(&ids, ids[1], Vec2::RIGHT, position), None);
        assert_eq!(neighbor(&ids, ids[2], Vec2::DOWN, position), Some(ids[0]));
    }

    #[test]
    fn arrow_events_seek_only_when_no_player_control_has_focus() {
        let ctx = Context::default();
        let key = |key, repeat| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers: Modifiers::NONE,
        };
        let mut raw = RawInput::default();
        raw.events.push(key(Key::ArrowRight, false));
        navigation_input(&ctx, &mut raw);
        assert_eq!(raw.events.len(), 1);
        ctx.memory_mut(|m| m.request_focus(Id::new("audio")));
        navigation_input(&ctx, &mut raw);
        assert!(raw.events.is_empty());
        assert_eq!(
            ctx.data(|d| d.get_temp::<(i32, Vec2)>(step_id())),
            Some((0, Vec2::RIGHT))
        );
        raw.events.extend([
            key(Key::Enter, false),
            key(Key::H, true),
            key(Key::Enter, false),
        ]);
        navigation_input(&ctx, &mut raw);
        assert_eq!(raw.events, vec![key(Key::Enter, false)]);
    }

    #[test]
    fn original_level_and_boost_round_trip() {
        for v in 0..=250 {
            assert_eq!(volume_at(volume_fraction(v as f64)), v as f64);
        }
        assert_eq!(volume_at(-1.), 0.);
        assert_eq!(volume_at(1.4), 250.);
        assert_eq!(volume_fraction(100.), NORMAL_END);
        assert!(volume_fraction(75.) > 0.45);
    }
    #[test]
    fn track_names_do_not_duplicate_languages_or_hide_accessibility() {
        let sub = track_label(
            |key| {
                match key {
                    "lang" => "dut",
                    "title" => "Dutch",
                    "codec" => "dvd_subtitle",
                    "forced" => "yes",
                    _ => "",
                }
                .into()
            },
            "3",
        );
        assert_eq!(sub, "Dutch  ·  Forced  ·  DVD");
        let audio = track_label(
            |key| {
                match key {
                    "lang" => "eng",
                    "title" => "Commentary",
                    "codec" => "aac",
                    "audio-channels" => "2",
                    _ => "",
                }
                .into()
            },
            "7",
        );
        assert_eq!(audio, "English  ·  Commentary  ·  AAC  ·  Stereo");
        assert_eq!(track_label(|_| String::new(), "232"), "Track 232");
        assert_eq!(
            track_label(
                |key| match key {
                    "lang" => "dut",
                    "title" => "Stereo",
                    "codec" => "ac3",
                    "audio-channels" => "2",
                    _ => "",
                }
                .into(),
                "1"
            ),
            "Dutch  ·  Stereo  ·  AC3"
        );
    }
}
