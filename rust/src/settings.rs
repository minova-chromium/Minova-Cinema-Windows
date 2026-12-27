use super::*;

const SURFACE: Color32 = Color32::from_rgb(14, 21, 31);
const RULE: Color32 = Color32::from_rgb(32, 42, 55);

// Keep network diagnostics useful without rendering addresses or tokens.
fn connection_route(base: &str, fallback: bool) -> String {
    let Ok(url) = url::Url::parse(base) else {
        return "Unknown route".into();
    };
    let transport = match url.scheme() {
        "https" => "HTTPS",
        "http" => "HTTP",
        _ => return "Unknown route".into(),
    };
    let route = if fallback {
        "LAN fallback"
    } else {
        match url.host() {
            Some(url::Host::Ipv4(ip)) if ip.is_loopback() => "This PC",
            Some(url::Host::Ipv6(ip)) if ip.is_loopback() => "This PC",
            Some(url::Host::Ipv4(ip)) if ip.is_private() || ip.is_link_local() => "Local network",
            Some(url::Host::Ipv6(ip)) if ip.is_unique_local() || ip.is_unicast_link_local() => {
                "Local network"
            }
            Some(url::Host::Domain("localhost")) => "This PC",
            Some(url::Host::Domain(name)) if name.ends_with(".local") || name.ends_with(".lan") => {
                "Local network"
            }
            Some(url::Host::Domain(name)) if name.ends_with(".plex.direct") => {
                let local = name
                    .split('.')
                    .next()
                    .and_then(|s| s.replace('-', ".").parse::<std::net::Ipv4Addr>().ok())
                    .is_some_and(|ip| ip.is_private());
                if local {
                    "Local network"
                } else {
                    "Plex Direct"
                }
            }
            _ => "Server address",
        }
    };
    format!("{route}   ·   {transport}")
}

fn lan_status(fallback: bool, ready: bool) -> &'static str {
    match (fallback, ready) {
        (true, _) => "Using LAN fallback",
        (false, true) => "LAN fallback ready",
        (false, false) => "LAN fallback unavailable",
    }
}

fn sync_age(last: Option<std::time::SystemTime>, now: std::time::SystemTime) -> String {
    let Some(last) = last else {
        return "No successful sync yet".into();
    };
    let elapsed = now.duration_since(last).unwrap_or_default().as_secs();
    let age = match elapsed {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", elapsed / 60),
        3600..86400 => format!("{} h ago", elapsed / 3600),
        86400..172800 => "1 day ago".into(),
        _ => format!("{} days ago", elapsed / 86400),
    };
    format!("Last successful sync {age}")
}

fn enhancement_hint(mode: Mode, enabled: bool) -> &'static str {
    match mode {
        Mode::Auto => "Adjusts detail to the source and your GPU’s workload.",
        Mode::Original => "Standard scaling without extra sharpening.",
        Mode::Balanced => "Sharpens edges and smooths gradients with light GPU use.",
        Mode::High if !enabled => "High needs a dedicated GPU with 2 GB of VRAM.",
        Mode::Ultra if !enabled => "Ultra needs a dedicated GPU with 6 GB of VRAM.",
        Mode::High => "Uses your GPU to recover fine detail in SD and HD video.",
        Mode::Ultra => "Adds the most detail to SD and HD video. Uses the most GPU power.",
    }
}

const CACHE_LIMIT_MIB: u64 = 512;
fn cache_fraction(bytes: u64) -> f32 {
    (bytes as f32 / (CACHE_LIMIT_MIB * 1024 * 1024) as f32).min(1.)
}

fn disabled_button(ui: &Ui, r: Rect, label: &str) {
    fill(ui, r, 10, PANEL);
    center(ui, r.center(), label, 15., DIM, "semibold");
}

pub(super) fn heading(ui: &Ui, p: Pos2, title: &str) {
    text(ui, p, title, 23., WHITE, "bold");
}

fn label(ui: &Ui, row: Rect, icon: &str, title: &str, caption: &str, reserve: f32) {
    let origin = row.min + vec2(45., 17.);
    glyph(ui, origin + vec2(-32., 13.), icon, 20., DIM);
    text(ui, origin + vec2(0., 11.), title, 17., WHITE, "semibold");
    lines(
        ui,
        origin + vec2(0., 28.),
        caption,
        row.width() - 45. - reserve,
        3,
        14.,
        DIM,
        "body",
    );
    fill(
        ui,
        boxat(row.left(), row.bottom() - 1., row.width(), 1.),
        0,
        RULE,
    );
}

pub(super) fn switch(
    ui: &Ui,
    row: Rect,
    icon: &str,
    title: &str,
    caption: &str,
    value: &mut bool,
) -> bool {
    let a = hit(ui, row, title);
    a.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, *value, title));
    if a.clicked() {
        *value = !*value;
    }
    let hot = a.has_focus() || a.hovered();
    if hot {
        fill(
            ui,
            row.shrink2(vec2(0., 4.)).expand2(vec2(10., 0.)),
            12,
            SURFACE,
        );
    }
    label(ui, row, icon, title, caption, 65.);
    let track = Rect::from_center_size(row.right_center() - vec2(25., 0.), vec2(48., 26.));
    fill(ui, track, 13, if *value { CYAN } else { RAISED });
    if hot {
        border(ui, track.expand(3.), 16, if *value { CYAN } else { DIM });
    }
    let t = ui.ctx().animate_bool(a.id, *value);
    ui.painter().circle_filled(
        track.center() + vec2(t * 22. - 11., 0.),
        9.5,
        if *value { INK } else { WHITE },
    );
    a.clicked()
}

fn subtitle_controls(ui: &Ui, row: Rect, size: &mut u8) -> bool {
    label(ui, row, SUBS, "Subtitle size", "For text subtitles", 158.);
    let stepper = Rect::from_center_size(row.right_center() - vec2(73., 0.), vec2(146., 40.));
    fill(ui, stepper, 20, SURFACE);
    border(ui, stepper, 20, LINE);
    let before = *size;
    for (delta, icon, hint) in [
        (-5, "\u{e738}", "Smaller subtitles"),
        (5, "\u{e710}", "Larger subtitles"),
    ] {
        let c = stepper.center() + vec2(if delta < 0 { -52. } else { 52. }, 0.);
        let next = (i16::from(*size) + delta).clamp(75, 150) as u8;
        if next == *size {
            glyph(ui, c, icon, 14., LINE);
        } else {
            let a = hit(ui, Rect::from_center_size(c, vec2(36., 36.)), hint).on_hover_text(hint);
            if a.has_focus() || a.hovered() {
                ui.painter().circle_filled(c, 16., RAISED);
            }
            glyph(ui, c, icon, 14., WHITE);
            if a.clicked() {
                *size = next;
            }
        }
    }
    center(
        ui,
        stepper.center(),
        &format!("{}%", *size),
        15.,
        WHITE,
        "semibold",
    );
    before != *size
}

// A folded ribbon drawn in Minova's colours, kept outside the setting controls.
fn ribbon(ui: &Ui, r: Rect) {
    let p = r.right_top() + vec2(-12., 15.);
    let paint = ui
        .painter()
        .with_clip_rect(ui.clip_rect().intersect(r.shrink(8.)));
    for i in 0..22 {
        let t = i as f32 / 21.;
        let points = vec![
            p + vec2(-137. + t * 40., 57. - t * 13.),
            p + vec2(-94. + t * 37., 14. + t * 7.),
            p + vec2(-65. + t * 34., 39. + t * 8.),
            p + vec2(-25. + t * 12., 1. + t * 9.),
        ];
        let color = Color32::from_rgba_unmultiplied(
            25,
            (118. + t * 116.) as u8,
            236,
            (40. + t * 112.) as u8,
        );
        paint.add(Shape::line(points, Stroke::new(1.1_f32, color)));
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Page {
    #[default]
    Playback,
    Picture,
    Library,
    Server,
    Storage,
    Desktop,
    Shortcuts,
    Activity,
}

const PAGES: &[(Page, &str, &str)] = &[
    (Page::Playback, PLAY, "Playback"),
    (Page::Picture, SOUND, "Picture & sound"),
    (Page::Library, "\u{e80a}", "Home & library"),
    (Page::Server, LINK, "Plex & profiles"),
    (Page::Storage, FOLDER, "Storage & sync"),
    (Page::Desktop, TV, "Desktop"),
    (Page::Shortcuts, "\u{e765}", "Shortcuts"),
    (Page::Activity, INFO, "Activity"),
];

fn panel(ui: &mut Ui, height: f32) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover())
        .0
}

fn columns(width: f32) -> (f32, f32) {
    let sidebar = (width * 0.195).clamp(188., 245.);
    let gap = (width * 0.045)
        .clamp(24., 66.)
        .min((width - sidebar - 612. - 24.).max(0.));
    (sidebar, gap)
}

impl Preview {
    fn video_settings(&mut self, ui: &mut Ui, r: Rect) -> bool {
        let x = r.left();
        let top = r.top();
        let w = r.width();
        let row = |offset, height| boxat(x, top + offset, w, height);
        heading(ui, pos2(x, top + 17.), "Playback");
        let mut changed = switch(
            ui,
            row(40., 119.),
            PLAY,
            "Prefer Direct Play",
            "Play the original file. Turning this off may increase server load. Applies to your next video.",
            &mut self.prefs.prefer_direct,
        );
        changed |= switch(
            ui,
            row(261., 91.),
            "\u{e893}",
            "Autoplay next episode",
            "Start the next episode after a 10-second countdown.",
            &mut self.prefs.autoplay,
        );
        changed |= switch(
            ui,
            row(352., 87.),
            FULL,
            "Start in fullscreen",
            "Expand the player when a video starts.",
            &mut self.prefs.fullscreen,
        );
        let quality = row(159., 102.);
        label(
            ui,
            quality,
            TV,
            "Plex stream limit",
            "Plex streams and fallback only. Direct Play stays at full quality.",
            194.,
        );
        let before = self.prefs.stream_limit;
        library::select_menu(
            ui,
            Rect::from_center_size(quality.right_center() - vec2(91., 0.), vec2(182., 42.)),
            "network-limit",
            before.label(),
            |ui| {
                for limit in stream::Limit::ALL {
                    ui.selectable_value(&mut self.prefs.stream_limit, limit, limit.label());
                }
            },
        );
        changed |= before != self.prefs.stream_limit;
        changed |= switch(
            ui,
            row(439., 104.),
            "\u{e7fc}",
            "Prefer the highest quality version",
            "Choose the highest resolution, then bitrate. Turn off to follow Plex order. You can override this for individual titles.",
            &mut self.prefs.editions.best,
        );
        changed
    }

    fn library_settings(&mut self, ui: &Ui, r: Rect) -> bool {
        let row = |offset, height| boxat(r.left(), r.top() + offset, r.width(), height);
        heading(ui, r.min + vec2(0., 18.), "Library");
        let mut changed = switch(
            ui,
            row(42., 94.),
            "\u{ed1a}",
            "Hide episode spoilers",
            "Hide titles, images and descriptions until you’ve watched the episode.",
            &mut self.prefs.spoilers,
        );
        changed |= switch(
            ui,
            row(136., 87.),
            "\u{e80a}",
            "Compact posters",
            "Fit more movies and series on each row.",
            &mut self.prefs.compact,
        );
        changed |= switch(
            ui,
            row(223., 92.),
            "\u{e8d2}",
            "Group grid by letter",
            "Separate movies and series into A–Z sections in grid view.",
            &mut self.prefs.split_letters,
        );
        if let Some(s) = self.preferred.as_ref() {
            let count = continuing::hidden_count(&self.prefs.hidden, s);
            let caption = match count {
                0 => "No hidden titles for this server.".into(),
                1 => "1 hidden title. Plex history is unchanged.".into(),
                _ => format!("{count} hidden titles. Plex history is unchanged."),
            };
            let b = row(315., 98.);
            label(ui, b, "\u{ed1a}", "Continue Watching", &caption, 163.);
            let button = Rect::from_center_size(b.right_center() - vec2(77., 0.), vec2(154., 40.));
            if count == 0 {
                disabled_button(ui, button, "Restore titles");
            } else if action(ui, button, "Restore titles", "", false) {
                continuing::restore(&mut self.prefs.hidden, s);
                changed = true;
            }
        }
        changed
    }

    fn enhancement_settings(&mut self, ui: &Ui, r: Rect) -> bool {
        fill(ui, r, 19, Color32::from_rgb(11, 28, 39));
        border(ui, r, 19, Color32::from_rgb(23, 58, 69));
        ribbon(ui, r);
        let b = r.shrink(22.);
        let p = b.min;
        let width = b.width();
        heading(ui, p + vec2(0., 13.), "Picture");
        text(
            ui,
            p + vec2(0., 58.),
            "Video enhancement",
            16.,
            WHITE,
            "semibold",
        );
        let group = boxat(p.x, p.y + 79., width, 46.);
        fill(ui, group, 23, INK);
        let modes = Mode::ALL;
        let cell = (width - 10.) / modes.len() as f32;
        let mut hint = enhancement_hint(self.prefs.quality, self.gpu.supports(self.prefs.quality));
        let mut changed = false;
        for (i, mode) in modes.into_iter().enumerate() {
            let item = boxat(
                group.left() + 5. + i as f32 * cell,
                group.top() + 5.,
                cell,
                36.,
            );
            let color = if !self.gpu.supports(mode) {
                let reason = enhancement_hint(mode, false);
                if ui
                    .interact(item, ui.id().with(("locked", i)), Sense::hover())
                    .on_hover_text(reason)
                    .hovered()
                {
                    hint = reason;
                }
                Color32::from_rgb(105, 121, 142)
            } else {
                let a = hit(ui, item, ("enhancement", i));
                if a.clicked() {
                    self.prefs.quality = mode;
                    changed = true;
                }
                let hot = a.hovered() || a.has_focus();
                if hot {
                    hint = enhancement_hint(mode, true);
                }
                if mode == self.prefs.quality {
                    fill(ui, item, 18, CYAN);
                    INK
                } else if hot {
                    fill(ui, item, 18, RAISED);
                    WHITE
                } else {
                    DIM
                }
            };
            center(
                ui,
                item.center(),
                mode.name(),
                if cell < 76. { 13. } else { 15. },
                color,
                "semibold",
            );
        }
        lines(ui, p + vec2(0., 138.), hint, width, 3, 14., DIM, "body");
        fill(
            ui,
            boxat(p.x, p.y + 196., width, 1.),
            0,
            Color32::from_white_alpha(26),
        );
        let note = if self.gpu.dedicated_mb > 0 {
            format!(
                "{:.1} GB dedicated VRAM",
                self.gpu.dedicated_mb as f32 / 1024.
            )
        } else {
            "Dedicated VRAM unavailable".to_owned()
        };
        glyph(ui, p + vec2(10., 230.), TV, 17., CYAN);
        lines(
            ui,
            p + vec2(28., 207.),
            &self.gpu.name,
            width - 28.,
            2,
            14.,
            WHITE,
            "semibold",
        );
        text(ui, p + vec2(28., 258.), &note, 14., DIM, "body");
        changed
    }

    fn artwork_settings(&mut self, ui: &Ui, r: Rect) -> bool {
        fill(ui, r, 19, SURFACE);
        border(ui, r, 19, RULE);
        let b = r.shrink2(vec2(22., 0.));
        let changed = switch(
            ui,
            boxat(b.left(), b.top(), b.width(), 118.),
            FOLDER,
            "Save artwork locally",
            "Save posters as you browse. Playback still needs your Plex server.",
            &mut self.prefs.cache_art,
        );
        let Some(art) = self.art.as_mut() else {
            return changed;
        };
        if changed && self.qa.is_none() {
            art.set_cache(self.prefs.cache_art);
        }
        let stats = art.stats();
        let (count, bytes) = stats.unwrap_or_default();
        let usage = if stats.is_some() {
            format!(
                "{:.1} of {CACHE_LIMIT_MIB} MiB used",
                bytes as f64 / 1048576.
            )
        } else {
            "Checking storage…".into()
        };
        let images = if count == 1 {
            "1 image".to_owned()
        } else {
            format!("{count} images")
        };
        let y = r.bottom() - 39.;
        let meter = boxat(b.left(), y - 38., b.width(), 6.);
        fill(ui, meter, 3, RAISED);
        let fraction = cache_fraction(bytes);
        if fraction > 0. {
            fill(
                ui,
                boxat(
                    meter.left(),
                    meter.top(),
                    (fraction * meter.width()).max(2.),
                    meter.height(),
                ),
                3,
                TEAL,
            );
        }
        text(ui, pos2(b.left(), y - 10.), &usage, 14., WHITE, "semibold");
        if stats.is_some() {
            text(ui, pos2(b.left(), y + 10.), &images, 14., DIM, "body");
        }
        let clear = boxat(b.right() - 112., y - 20., 112., 40.);
        if count == 0 {
            disabled_button(ui, clear, "Clear cache");
        } else if action(ui, clear, "Clear cache", "", false) && self.qa.is_none() {
            art.clear_cache(ui.ctx());
        }
        changed
    }

    fn edit_server(&mut self, ui: &mut Ui, r: Rect) {
        let Some(saved) = self.preferred.as_ref().or(self.server.as_ref()) else {
            return;
        };
        let p = r.min;
        let width = r.width();
        heading(ui, p + vec2(0., 13.), "Edit connection");
        let primary = boxat(p.x, p.y + 238., (width - 12.) / 2., 44.);
        let cancel = boxat(
            primary.right() + 12.,
            primary.top(),
            primary.width(),
            primary.height(),
        );
        if self.busy {
            text(
                ui,
                p + vec2(0., 102.),
                "Connecting to Plex…",
                16.,
                CYAN,
                "semibold",
            );
            disabled_button(ui, primary, "Connecting…");
        } else {
            text(
                ui,
                p + vec2(0., 55.),
                "Plex server address",
                14.,
                DIM,
                "semibold",
            );
            let next = field(
                ui,
                boxat(p.x, p.y + 71., width, 43.),
                "http://server:32400",
                &mut self.host,
                false,
                false,
            );
            let reuse = plex::can_reuse(&self.host, saved);
            let label = if reuse {
                "Plex token · optional"
            } else {
                "Plex token · required"
            };
            text(ui, p + vec2(0., 137.), label, 14., DIM, "semibold");
            let enter = field(
                ui,
                boxat(p.x, p.y + 153., width, 43.),
                "X-Plex-Token",
                &mut self.token,
                true,
                next,
            );
            let hint = if reuse {
                "Leave blank to use your saved token."
            } else {
                "A new address requires a token."
            };
            text(ui, p + vec2(0., 214.), hint, 14., DIM, "body");
            if action(ui, primary, "Connect", LINK, true) || enter {
                match plex::manual_server(&self.host, &self.token, Some(saved)) {
                    Ok(server) => {
                        self.token.clear();
                        self.connect(vec![server]);
                    }
                    Err(e) => self.notice = e.into(),
                }
            }
        }
        if action(ui, cancel, "Cancel", "", false) {
            self.cancel_job();
            self.manual = false;
            self.token.clear();
            self.host.clear();
        }
    }

    fn server_settings(&mut self, ui: &mut Ui, r: Rect) {
        let Some(server) = self.server.as_ref() else {
            return;
        };
        fill(ui, r, 19, SURFACE);
        border(ui, r, 19, RULE);
        let b = r.shrink(22.);
        let p = b.min;
        let width = b.width();
        if self.manual {
            self.edit_server(ui, b);
            return;
        }
        heading(ui, p + vec2(0., 13.), "Plex server");
        let confirm_id = ui.id().with("forget-plex");
        let now = ui.input(|i| i.time);
        let deadline = ui.data(|d| d.get_temp::<f64>(confirm_id).unwrap_or_default());
        let confirming = deadline > now;
        let (status, color) = if self.busy {
            ("Syncing", CYAN)
        } else if self.sync_failed {
            ("Sync failed", Color32::from_rgb(255, 143, 132))
        } else if self.last_sync.is_some() {
            ("Synced", TEAL)
        } else {
            ("Unverified", DIM)
        };
        let dot = b.right_top() + vec2(-83., 14.);
        ui.painter().circle_filled(dot, 4., color);
        text(ui, dot + vec2(11., 0.), status, 14., color, "semibold");
        lines(
            ui,
            p + vec2(0., 42.),
            &server.name,
            width,
            1,
            17.,
            WHITE,
            "semibold",
        );
        text(
            ui,
            p + vec2(0., 82.),
            &format!(
                "{} movies   ·   {} series",
                self.lib.movies.len(),
                self.lib.shows.len()
            ),
            15.,
            DIM,
            "body",
        );
        let route = connection_route(&server.base, self.lan);
        glyph(ui, p + vec2(8., 117.), LINK, 15., CYAN);
        text(ui, p + vec2(28., 117.), &route, 14., WHITE, "semibold");
        let age = sync_age(self.last_sync, std::time::SystemTime::now());
        let hint = if confirming {
            "Disconnect this PC and remove its saved Plex sign-in?"
        } else {
            &age
        };
        if self.last_sync.is_some() {
            ui.ctx().request_repaint_after(Duration::from_secs(15));
        }
        lines(
            ui,
            p + vec2(0., 138.),
            hint,
            width,
            2,
            14.,
            if confirming { WHITE } else { DIM },
            "body",
        );
        let preferred = self.preferred.as_ref().unwrap_or(server);
        // Reading the saved LAN identity touches disk. Cache the status between repaints.
        let ready_id = ui.id().with("lan-ready");
        let target = ui.id().with((&preferred.base, self.last_sync));
        let cached = ui.data(|d| d.get_temp::<(Id, f64, bool)>(ready_id));
        let ready = if let Some((_, _, ready)) =
            cached.filter(|(id, expiry, _)| *id == target && now < *expiry)
        {
            ready
        } else {
            let ready = offline::lan_ready(preferred);
            ui.data_mut(|d| d.insert_temp(ready_id, (target, now + 10., ready)));
            ready
        };
        let readiness = lan_status(self.lan, ready);
        text(ui, p + vec2(0., 262.), readiness, 14., DIM, "body");
        let edit = boxat(b.right() - 112., p.y + 244., 112., 36.);
        if !self.busy && !confirming && action(ui, edit, "Edit server", "", false) {
            self.manual = true;
            self.notice.clear();
            self.host = plex::editable_address(preferred);
            self.token.clear();
            ui.scroll_to_rect(r, Some(Align::Center));
        }
        let width = (width - 12.) / 2.;
        let left = boxat(p.x, p.y + 188., width, 44.);
        let right = boxat(left.right() + 12., left.top(), width, 44.);
        if confirming {
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f64(deadline - now));
            if action(ui, left, "Cancel", "", false) {
                ui.data_mut(|d| d.remove::<f64>(confirm_id));
            }
            if action(ui, right, "Disconnect", "", true) {
                ui.data_mut(|d| d.remove::<f64>(confirm_id));
                self.cancel_job();
                if self.qa.is_none() {
                    self.forget_profile();
                }
                self.saved = Default::default();
                self.people = Default::default();
                self.movies_cache = Default::default();
                self.series_cache = Default::default();
                self.actions = Default::default();
                self.grid_mode = false;
                self.history = None;
                self.last_sync = None;
                self.sync_failed = false;
                self.lan = false;
                self.server = None;
                self.preferred = None;
                self.trail.clear();
                self.detours.clear();
                self.lib = Library::default();
                self.art = None;
                self.episodes.clear();
                self.detail = None;
                self.tab = Tab::Home;
                self.query.clear();
                self.episode_search = Default::default();
                self.rails.clear();
            }
        } else {
            if self.busy {
                disabled_button(ui, left, "Syncing…");
            } else if action(
                ui,
                left,
                if self.sync_failed {
                    "Retry sync"
                } else {
                    "Sync now"
                },
                RELOAD,
                true,
            ) {
                self.connect(vec![preferred.clone()]);
            }
            if action(ui, right, "Disconnect", "", false) {
                ui.data_mut(|d| d.insert_temp(confirm_id, now + 12.));
            }
        }
    }

    fn settings_body(&mut self, ui: &mut Ui, page: Page) -> bool {
        let mut changed = false;
        match page {
            Page::Playback => {
                let r = panel(ui, 543.);
                changed |= self.video_settings(ui, r);
                ui.add_space(20.);
                self.cinema_options(ui);
            }
            Page::Picture => {
                let r = panel(ui, 307.);
                changed |= self.enhancement_settings(ui, r);
                ui.add_space(18.);
                let size = panel(ui, 87.);
                changed |= subtitle_controls(ui, size, &mut self.prefs.subtitle_size);
                ui.add_space(18.);
                self.tuning_options(ui);
            }
            Page::Library => {
                let r = panel(ui, 413.);
                changed |= self.library_settings(ui, r);
                ui.add_space(22.);
                self.home_options(ui);
            }
            Page::Server => {
                let r = panel(ui, 327.);
                self.server_settings(ui, r);
                if self.server.is_some() {
                    ui.add_space(22.);
                    self.profile_options(ui);
                }
            }
            Page::Storage => {
                let r = panel(ui, 217.);
                changed |= self.artwork_settings(ui, r);
                ui.add_space(22.);
                self.cache_options(ui);
            }
            Page::Desktop => {
                changed |= self.update_settings(ui);
                ui.add_space(22.);
                self.windows_options(ui);
            }
            Page::Shortcuts => self.shortcut_options(ui),
            Page::Activity => {
                self.activity_options(ui);
            }
        }
        changed
    }

    pub fn settings(&mut self, ui: &mut Ui, r: Rect, pad: f32) {
        let width = (r.width() - 2. * pad).clamp(850., 1460.).min(r.width());
        let x = r.center().x - width / 2.;
        let top = r.top();
        let (sidebar, gap) = columns(width);
        let y = top + 86.;
        let height = (r.bottom() - y - 12.).max(100.);
        text(ui, pos2(x, top + 36.), "Settings", 35., WHITE, "bold");
        glyph(ui, pos2(x + 176., top + 39.), CHECK, 14., TEAL);
        text(
            ui,
            pos2(x + 193., top + 38.),
            "Saved automatically",
            14.,
            DIM,
            "body",
        );
        let fullscreen = ui.input(|i| i.viewport().fullscreen.unwrap_or(false));
        let button = boxat(x + width - 176., top + 14., 176., 42.);
        if action(
            ui,
            button,
            if fullscreen {
                "Exit fullscreen"
            } else {
                "Go fullscreen"
            },
            if fullscreen { SMALL } else { FULL },
            false,
        ) {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::Fullscreen(!fullscreen));
        }
        fill(ui, boxat(x, top + 70., width, 1.), 0, RULE);
        let side = boxat(x, y, sidebar, height);
        let mut nav = ui.new_child(UiBuilder::new().max_rect(side));
        nav.set_clip_rect(side.intersect(ui.clip_rect()));
        ScrollArea::vertical()
            .id_salt("settings-nav")
            .auto_shrink([false, false])
            .show(&mut nav, |nav| {
                nav.spacing_mut().item_spacing.y = 5.;
                for &(page, icon, title) in PAGES {
                    let b = panel(nav, 43.).shrink2(vec2(1., 0.));
                    let a = hit(nav, b, ("settings-page", page));
                    let selected = self.shortcuts.page == page;
                    a.widget_info(|| {
                        WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, title)
                    });
                    let hot = a.has_focus() || a.hovered();
                    if selected || hot {
                        fill(
                            nav,
                            b,
                            10,
                            if selected {
                                Color32::from_rgb(8, 50, 59)
                            } else {
                                SURFACE
                            },
                        );
                    }
                    if a.has_focus() {
                        border(nav, b, 10, CYAN);
                    }
                    glyph(
                        nav,
                        b.left_center() + vec2(23., 0.),
                        icon,
                        17.,
                        if selected { CYAN } else { DIM },
                    );
                    text(
                        nav,
                        b.left_center() + vec2(45., 0.),
                        title,
                        15.,
                        if hot || selected { WHITE } else { DIM },
                        "semibold",
                    );
                    if a.clicked() && !selected {
                        if self.manual {
                            self.cancel_job();
                            self.clear_editor();
                        }
                        self.shortcuts.cancel_capture();
                        self.shortcuts.page = page;
                        nav.ctx().request_repaint();
                    }
                }
            });
        let page = self.shortcuts.page;
        let viewport = boxat(side.right() + gap, y, width - sidebar - gap, height);
        let mut inner = ui.new_child(UiBuilder::new().max_rect(viewport));
        inner.set_clip_rect(viewport.intersect(ui.clip_rect()));
        ScrollArea::vertical()
            .id_salt(("settings-content", page))
            .auto_shrink([false, false])
            .show(&mut inner, |scroll| {
                scroll.set_min_width(scroll.available_width());
                let left = scroll.max_rect().left() + 11.;
                let w = viewport.width() - 24.;
                let body = boxat(left, scroll.max_rect().top(), w, viewport.height());
                let mut section = scroll.new_child(UiBuilder::new().id_salt(page).max_rect(body));
                section.add_space(3.);
                let changed = self.settings_body(&mut section, page);
                if changed && self.qa.is_none() {
                    self.prefs.write();
                    ui.ctx().request_repaint();
                }
                scroll.set_min_height(section.min_rect().height() + 42.);
            });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_fit_compact_windows() {
        for width in [850., 855., 980., 1160., 1460.] {
            let (sidebar, gap) = columns(width);
            assert!(width - sidebar - gap - 24. >= 612.);
        }
        let pages = PAGES
            .iter()
            .map(|(page, _, _)| *page)
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(pages.len(), PAGES.len());
    }

    #[test]
    fn live_fallback_takes_priority_over_saved_readiness() {
        assert_eq!(lan_status(true, false), "Using LAN fallback");
        assert_eq!(lan_status(true, true), "Using LAN fallback");
        assert_eq!(lan_status(false, true), "LAN fallback ready");
        assert_eq!(lan_status(false, false), "LAN fallback unavailable");
    }
    #[test]
    fn route_shows_transport_not_address_or_credentials() {
        for (base, fallback, want) in [
            ("http://192.168.3.4:32400", true, "LAN fallback   ·   HTTP"),
            (
                "http://192.168.3.4:32400",
                false,
                "Local network   ·   HTTP",
            ),
            (
                "https://192-168-3-4.name.plex.direct:32400",
                false,
                "Local network   ·   HTTPS",
            ),
            (
                "https://8-8-8-8.name.plex.direct",
                false,
                "Plex Direct   ·   HTTPS",
            ),
            (
                "https://name:secret@example.com/?key=sensitive",
                false,
                "Server address   ·   HTTPS",
            ),
            ("http://[::1]:32400", false, "This PC   ·   HTTP"),
            ("bad data", false, "Unknown route"),
        ] {
            assert_eq!(connection_route(base, fallback), want);
        }
    }

    #[test]
    fn sync_age_handles_first_sync_and_clock_changes() {
        let start = std::time::SystemTime::UNIX_EPOCH;
        assert_eq!(sync_age(None, start), "No successful sync yet");
        assert_eq!(
            sync_age(Some(start + Duration::from_secs(1)), start),
            "Last successful sync just now"
        );
        for (secs, expected) in [
            (59, "just now"),
            (60, "1 min ago"),
            (3600, "1 h ago"),
            (86400, "1 day ago"),
            (172800, "2 days ago"),
        ] {
            assert!(sync_age(Some(start), start + Duration::from_secs(secs)).ends_with(expected));
        }
    }

    #[test]
    fn cache_meter_clamps_to_512_mib() {
        assert_eq!(cache_fraction(0), 0.);
        assert_eq!(cache_fraction(256 * 1024 * 1024), 0.5);
        assert_eq!(cache_fraction(512 * 1024 * 1024), 1.);
        assert_eq!(cache_fraction(u64::MAX), 1.);
    }
}
