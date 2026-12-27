use crate::controls::Shadow;
use crate::quality::{Gpu, Guard, Mode, Quality};
// libmpv's render API writes into one GPU texture owned by eframe.
// Only the UI thread touches OpenGL. The mpv callback just signals a new frame.
use eframe::{
    Frame, egui,
    glow::{self, HasContext},
};
use libloading::Library;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    ffi::{CStr, CString, c_char, c_void},
    ptr::{null, null_mut},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

type Ptr = *mut c_void;
type Str = *const c_char;
#[repr(C)]
struct Param(i32, Ptr);
#[repr(C)]
struct Init {
    get: unsafe extern "C" fn(Ptr, Str) -> Ptr,
    ctx: Ptr,
}
#[repr(C)]
struct Fbo {
    fbo: i32,
    w: i32,
    h: i32,
    format: i32,
}
#[repr(C)]
struct Event {
    id: i32,
    error: i32,
    reply: u64,
    data: Ptr,
}
// mpv/client.h, client API 2: only read the stable prefix of END_FILE.
#[repr(C)]
struct StartFile {
    playlist_entry_id: i64,
}
#[repr(C)]
struct EndFile {
    reason: i32,
    error: i32,
    playlist_entry_id: i64,
}

#[derive(Default, Debug, PartialEq, Eq)]
enum Load {
    #[default]
    Idle,
    Pending(u64),
    Accepted,
    Playing(i64),
}
impl Load {
    fn reply(&mut self, tag: u64, error: i32) -> bool {
        if *self != Self::Pending(tag) {
            return false;
        }
        *self = if error < 0 {
            Self::Idle
        } else {
            Self::Accepted
        };
        error < 0
    }

    fn start(&mut self, entry: i64) {
        // loadfile commits the replacement playlist and posts its command
        // reply before the playback loop starts its entry. Discard old opens.
        if *self == Self::Accepted {
            *self = Self::Playing(entry);
        }
    }

    fn end(&mut self, end: &EndFile) -> bool {
        if *self != Self::Playing(end.playlist_entry_id) {
            return false;
        }
        *self = if end.reason == 5 {
            // A playlist redirect emits another START_FILE without a loadfile.
            Self::Accepted
        } else {
            Self::Idle
        };
        true
    }

    fn playing(&self) -> bool {
        matches!(self, Self::Playing(_))
    }
}
#[link(name = "opengl32")]
unsafe extern "system" {
    fn wglGetProcAddress(name: Str) -> Ptr;
}
unsafe extern "C" fn proc_address(context: Ptr, name: Str) -> Ptr {
    unsafe {
        let addr = wglGetProcAddress(name);
        if !matches!(addr as isize, -1..=3) {
            return addr;
        }
        let module = &*context.cast::<Library>();
        module
            .get::<Ptr>(CStr::from_ptr(name).to_bytes_with_nul())
            .map(|p| *p)
            .unwrap_or(null_mut())
    }
}
unsafe extern "C" fn redraw(p: Ptr) {
    unsafe { (*p.cast::<AtomicBool>()).store(true, Ordering::Release) }
}
macro_rules! api{
 ($($name:ident($($arg:ty),*) -> $ret:ty),* $(,)?)=>{
 struct Api{$($name:unsafe extern "C" fn($($arg),*)->$ret,)* _dll:Library}
 impl Api{
 fn load()->Option<Self>{
 let exe=std::env::current_exe().ok()?;let here=exe.parent()?.join("libmpv-2.dll");
 let path=if here.is_file(){here}else{exe.parent()?.parent()?.parent()?.join("runtime/libmpv-2.dll")};
 unsafe{
 let dll=Library::new(path).ok()?;
 Some(Self{$($name:*dll.get(concat!("mpv_",stringify!($name),"\0").as_bytes()).ok()?,)* _dll:dll})
 }
 }
 }
 }
}
api!(
 create()->Ptr, initialize(Ptr)->i32, terminate_destroy(Ptr)->(),
 set_option_string(Ptr,Str,Str)->i32, set_property_string(Ptr,Str,Str)->i32,
 request_log_messages(Ptr,Str)->i32,

 get_property_string(Ptr,Str)->*mut c_char, free(Ptr)->(),
 command_async(Ptr,u64,*const Str)->i32, wait_event(Ptr,f64)->*const Event,
 render_context_create(*mut Ptr,Ptr,*mut Param)->i32, render_context_free(Ptr)->(),
 render_context_render(Ptr,*mut Param)->i32, render_context_update(Ptr)->u64,
 render_context_set_update_callback(Ptr,Option<unsafe extern "C" fn(Ptr)>,Ptr)->(),
);
pub struct Player {
    pub quality: Quality,
    pub shadow: Shadow,
    applied_shadow: Shadow,
    pub guard: Guard,
    timer: Option<(glow::Query, glow::Query)>,
    pub probe_error: bool,
    waiting: bool,
    api: Api,
    mpv: Ptr,
    renderer: Ptr,
    _opengl: Box<Library>,
    dirty: Box<AtomicBool>,
    gl: Arc<glow::Context>,
    target: Option<glow::Framebuffer>,
    texture_format: u32,
    texture: Option<glow::Texture>,
    image: Option<egui::TextureId>,
    size: [i32; 2],
    tick: Instant,
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub volume: f64,
    pub(super) hwnd: isize,
    pub(super) tone_mapping: bool,
    load_tag: u64,
    load: Load,
    release_after: Option<u64>,
    pub ready: bool,
    pub restarted: bool,
    pub finished: bool,
    pub error: bool,
    pub failure_reason: Option<&'static str>,
    pub frames: u64,
}
// Use a short description of the documented mpv_error class. Never surface
// raw media errors, which may contain a private path or a signed URL.
fn failure(code: i32) -> &'static str {
    match code {
        -13 => "Couldn’t open the original stream",
        -14 => "Audio output unavailable",
        -15 => "Video output unavailable",
        -16 => "No playable audio or video",
        -17 => "Unrecognized file format",
        -18 => "Unsupported file format",
        _ => "Playback failed",
    }
}
impl Player {
    pub fn new(frame: &mut Frame, probe: bool) -> Option<Self> {
        let gl = frame.gl()?.clone();
        let api = Api::load()?;
        unsafe {
            let mut opengl = Box::new(
                Library::new(
                    std::path::PathBuf::from(std::env::var_os("SystemRoot")?)
                        .join("System32/opengl32.dll"),
                )
                .ok()?,
            );
            let mpv = (api.create)();
            if mpv.is_null() {
                return None;
            }
            for (k, v) in [
                ("config", "no"),
                ("terminal", "no"),
                ("vo", "libmpv"),
                ("hwdec", "auto-safe"),
                ("idle", "yes"),
                ("input-default-bindings", "no"),
                ("osc", "no"),
                ("volume-max", "250"),
                ("audio-client-name", "Minova Cinema"),
                ("video-sync", "audio"),
                ("video-timing-offset", "0"),
                ("ytdl", "no"),
                ("load-scripts", "no"),
                ("network-timeout", "12"),
            ] {
                (api.set_option_string)(
                    mpv,
                    CString::new(k).unwrap().as_ptr(),
                    CString::new(v).unwrap().as_ptr(),
                );
            }
            if (api.initialize)(mpv) < 0 {
                (api.terminate_destroy)(mpv);
                return None;
            }
            if probe || cfg!(feature = "qa") {
                (api.request_log_messages)(mpv, c"warn".as_ptr());
            }
            let mut renderer = null_mut();
            let mut init = Init {
                get: proc_address,
                ctx: (&mut *opengl as *mut Library).cast(),
            };
            let mut params = [
                Param(1, c"opengl".as_ptr().cast_mut().cast()),
                Param(2, (&raw mut init).cast()),
                Param(0, null_mut()),
            ];
            if (api.render_context_create)(&mut renderer, mpv, params.as_mut_ptr()) < 0 {
                (api.terminate_destroy)(mpv);
                return None;
            }
            let mut dirty = Box::new(AtomicBool::new(true));
            (api.render_context_set_update_callback)(
                renderer,
                Some(redraw),
                (&raw mut *dirty).cast(),
            );
            let mut player = Self {
                hwnd: match frame.window_handle().map(|h| h.as_raw()) {
                    Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
                    _ => 0,
                },
                // egui presents an SDR texture even on an HDR desktop. Leave
                // the default target transfer on auto (SDR passes through).
                tone_mapping: false,
                quality: Quality::new(Gpu::detect(&gl)),
                shadow: Shadow::Off,
                applied_shadow: Shadow::Off,
                guard: Guard::new(probe),
                timer: if gl.supported_extensions().contains("GL_ARB_timer_query") {
                    gl.create_query().ok().zip(gl.create_query().ok())
                } else {
                    None
                },
                waiting: false,
                probe_error: false,
                api,
                mpv,
                renderer,
                _opengl: opengl,
                dirty,
                gl: gl.clone(),
                target: None,
                // mpv writes display-encoded samples with FRAMEBUFFER_SRGB disabled.
                // Match egui_glow's sampler so its gamma conversion round-trips those values.
                texture_format: if gl.supported_extensions().iter().any(|e| e.contains("sRGB")) {
                    glow::SRGB8_ALPHA8
                } else {
                    glow::RGBA8
                },
                texture: None,
                image: None,
                size: [0, 0],
                tick: Instant::now(),
                position: 0.,
                duration: 0.,
                paused: false,
                volume: 75.,
                load_tag: 0,
                load: Load::Idle,
                release_after: None,
                ready: false,
                restarted: false,
                finished: false,
                error: false,
                failure_reason: None,
                frames: 0,
            };
            player.tone_mapping = player.set("tone-mapping", "bt.2390");
            player.target = Some(gl.create_framebuffer().ok()?);
            let texture = gl.create_texture().ok()?;
            player.texture = Some(texture);
            player.image = Some(frame.register_native_glow_texture(texture));
            Some(player)
        }
    }
    pub fn set(&self, k: &str, v: &str) -> bool {
        let (Ok(k), Ok(v)) = (CString::new(k), CString::new(v)) else {
            return false;
        };
        unsafe { (self.api.set_property_string)(self.mpv, k.as_ptr(), v.as_ptr()) >= 0 }
    }
    pub fn get(&self, k: &str) -> String {
        unsafe {
            let p = (self.api.get_property_string)(self.mpv, CString::new(k).unwrap().as_ptr());
            if p.is_null() {
                return String::new();
            }
            let s = CStr::from_ptr(p).to_string_lossy().to_string();
            (self.api.free)(p.cast());
            s
        }
    }
    pub fn command(&self, parts: &[&str]) {
        self.dispatch(0, parts);
    }
    fn dispatch(&self, tag: u64, parts: &[&str]) -> bool {
        let Ok(buf) = parts
            .iter()
            .map(|s| CString::new(*s))
            .collect::<Result<Vec<_>, _>>()
        else {
            return false;
        };
        let args: Vec<_> = buf.iter().map(|s| s.as_ptr()).chain([null()]).collect();
        let code = unsafe { (self.api.command_async)(self.mpv, tag, args.as_ptr()) };
        if code < 0 && cfg!(feature = "qa") {
            eprintln!("QA mpv dispatch tag={tag} error={code}");
        }
        code >= 0
    }
    pub fn start(&mut self, path: &str, auth: Option<(&str, &str)>, offset: f64, volume: f64) {
        // Drain queued events from the previous load. Late replies and END_FILE
        // events are filtered separately by command tag and playlist entry ID.
        self.load = Load::Idle;
        unsafe { while (*(self.api.wait_event)(self.mpv, 0.)).id != 0 {} }
        self.restarted = false;
        self.finished = false;
        self.error = false;
        self.failure_reason = None;
        self.ready = false;
        self.position = offset;
        self.duration = 0.;
        self.paused = false;
        self.volume = volume;
        self.frames = 0;
        self.quality.width = 0;
        self.quality.height = 0;
        self.quality.drops = 0;
        self.quality.applied = None;
        self.shadow = Shadow::Off;
        self.apply_quality(Mode::Original);
        // Clear any explicit track selected for another show before loading.
        // QA can disable audio before starting its silent decoder checks.
        if !cfg!(feature = "qa") || self.get("aid") != "no" {
            self.set("aid", "auto");
        }
        self.set("sid", "auto");
        self.set("volume", &volume.to_string());
        // Let the first decoded image reach the window before starting the media clock.
        self.set("pause", "yes");
        self.release_after = None;
        let headers = auth
            .map(|(token, id)| format!(
                "X-Plex-Token: {token},X-Plex-Client-Identifier: {id},X-Plex-Product: Minova Cinema"
            ))
            .unwrap_or_default();
        // Clearing inherited authentication is required before opening a trailer.
        if !self.set("http-header-fields", &headers) {
            self.error = true;
            if cfg!(feature = "qa") {
                eprintln!("QA mpv header change failed");
            }
            return;
        }
        // A server-created playlist can take longer to open than an original part.
        let timeout = if auth.is_some() && path.contains("/transcode/universal/start.m3u8?") {
            30
        } else {
            12
        };
        // Tag zero is reserved for ordinary playback controls.
        self.load_tag = self.load_tag.wrapping_add(1).max(1);
        if self.dispatch(
            self.load_tag,
            &[
                "loadfile",
                path,
                "replace",
                "-1",
                &format!("start={offset:.3},network-timeout={timeout}"),
            ],
        ) {
            self.load = Load::Pending(self.load_tag);
            self.release_after = Some(0);
        } else {
            self.error = true;
        }
    }
    pub fn stop(&mut self) {
        self.load = Load::Idle;
        self.restarted = false;
        self.shadow = Shadow::Off;
        self.apply_quality(Mode::Original);
        let stopped = self.dispatch(0, &["stop"]);
        let cleared = self.set("http-header-fields", "");
        self.ready = false;
        self.release_after = None;
        self.finished = false;
        self.error = !stopped || !cleared;
    }
    pub fn toggle(&mut self) {
        if self.release_after.is_some() {
            return;
        }
        if self.dispatch(0, &["cycle", "pause"]) {
            self.paused = !self.paused;
        }
    }
    pub fn seek(&mut self, t: f64) {
        self.quality.reset();
        let pos = t.max(0.).min(self.duration);
        if self.dispatch(0, &["seek", &pos.to_string(), "absolute+exact"]) {
            self.position = pos;
        }
    }
    pub fn resync(&mut self) {
        self.try_resync();
    }

    pub(super) fn try_resync(&mut self) -> bool {
        self.quality.reset();
        self.dispatch(0, &["seek", "0", "relative+exact"])
    }

    pub fn set_shadow(&mut self, mode: Shadow) -> bool {
        if mode != Shadow::Off && mode.shader().is_none() {
            return false;
        }
        self.shadow = mode;
        true
    }
    pub fn change_volume(&mut self, n: f64) {
        self.volume = n.clamp(0., 250.);
        self.set("volume", &self.volume.to_string());
    }
    pub fn sample_pixels(&self) -> Vec<u8> {
        let gl = &self.gl;
        let mut data = vec![0; 4 * 512 * 384];
        unsafe {
            let old = gl.get_parameter_framebuffer(glow::FRAMEBUFFER_BINDING);
            gl.bind_framebuffer(glow::FRAMEBUFFER, self.target);
            gl.read_pixels(
                0,
                0,
                512,
                384,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut data)),
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, old);
        }
        data
    }
    fn apply_quality(&mut self, mut mode: Mode) {
        if mode.neural() {
            match self.guard.permit(mode) {
                Some(true) => {}
                None => mode = Mode::Balanced,
                Some(false) => {
                    mode = Mode::Balanced;
                    self.quality.shader_failed = true
                }
            }
        }
        let shadow = if self.quality.compare {
            Shadow::Off
        } else {
            self.shadow
        };
        if self.quality.applied == Some(mode) && self.applied_shadow == shadow {
            return;
        }
        let neural = mode.shader();
        let lift = shadow.shader();
        // Set the complete shader list in one operation. Holding Compare
        // bypasses both filters, including for a native-resolution source.
        let paths = std::env::join_paths(neural.iter().chain(lift.iter()));
        let applied = paths
            .as_ref()
            .is_ok_and(|value| self.set("glsl-shaders", &value.to_string_lossy()));
        if mode.neural() && (neural.is_none() || !applied) {
            self.quality.shader_failed = true;
            mode = Mode::Balanced;
        }
        if !applied {
            self.set("glsl-shaders", "");
        }
        self.applied_shadow = shadow;
        if !mode.neural() {
            self.guard.clear();
        }
        let enabled = mode != Mode::Original;
        let filter = if enabled {
            "ewa_lanczossharp"
        } else {
            "bilinear"
        };
        let toggle = if enabled { "yes" } else { "no" };
        for (k, v) in [
            ("correct-downscaling", toggle),
            ("scale", filter),
            ("cscale", filter),
            (
                "dscale",
                if mode.neural() {
                    filter
                } else if enabled {
                    "mitchell"
                } else {
                    "bilinear"
                },
            ),
            ("sigmoid-upscaling", toggle),
            ("deband", toggle),
        ] {
            self.set(k, v);
        }
        self.quality.applied = Some(mode);
        self.quality.active = mode;
        self.quality.reset();
    }
    fn tune(&mut self, size: [i32; 2]) {
        if !self.ready {
            return;
        }
        if self.guard.recovering && self.frames > 12 {
            self.guard.recovering = false;
            let _ = std::fs::remove_file(crate::plex::dir().join("enhancement-running"));
        }
        if self.quality.height == 0
            || self.size != size
            || self.quality.last_poll.elapsed() >= Duration::from_millis(650)
        {
            self.quality.last_poll = Instant::now();
            let width = self.get("width").parse::<u32>().unwrap_or(0);
            let height = self.get("height").parse::<u32>().unwrap_or(0);
            let aspect = self
                .get("video-params/aspect")
                .parse::<f64>()
                .unwrap_or(width as f64 / height.max(1) as f64);
            let sh = (size[1] as f64).min(size[0] as f64 / aspect);
            let sw = sh * aspect;
            self.quality.width = width;
            self.quality.height = height;
            let fmt = self.get("video-params/pixelformat");
            self.quality.fits = sw > width as f64 * 1.3
                && sh > height as f64 * 1.3
                && (fmt.contains("yuv") || matches!(fmt.as_str(), "nv12" | "p010" | "p010le"));
            self.quality.drops = ["frame-drop-count", "decoder-frame-drop-count"]
                .iter()
                .filter_map(|s| self.get(s).parse::<u64>().ok())
                .sum();
            if self.paused || self.get("paused-for-cache") == "yes" || self.get("seeking") == "yes"
            {
                self.quality.reset()
            } else {
                let fps = self.get("container-fps").parse().unwrap_or(30.);
                self.quality.observe(Instant::now(), fps)
            }
        }
        self.apply_quality(self.quality.target());
    }
    fn events(&mut self) {
        self.restarted = false;
        unsafe {
            loop {
                let e = &*(self.api.wait_event)(self.mpv, 0.);
                match e.id {
                    0 => break,
                    2 if cfg!(feature = "qa") && !self.guard.probe && !e.data.is_null() => {
                        // Never include paths, query strings or header values in QA output.
                        let msg = CStr::from_ptr(*e.data.cast::<Str>().add(2))
                            .to_string_lossy()
                            .to_ascii_lowercase();
                        if let Some((_, rest)) = msg.split_once("http error ")
                            && let Some(code) = rest
                                .get(..3)
                                .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
                        {
                            eprintln!("QA playback warning: HTTP {code}");
                            continue;
                        }
                        for category in [
                            "http error 4",
                            "http error 5",
                            "server returned",
                            "timed out",
                            "timeout",
                            "invalid data",
                            "failed to open",
                            "unsupported codec",
                            "connection reset",
                            "error when loading",
                            "failed to reload",
                            "could not seek",
                            "could not find codec parameters",
                            "failed to resolve",
                        ] {
                            if msg.contains(category) {
                                eprintln!("QA playback warning: {category}");
                                break;
                            }
                        }
                    }
                    2 if self.guard.probe && !e.data.is_null() => {
                        let v = CStr::from_ptr(*e.data.cast::<Str>().add(2)).to_string_lossy();
                        if v.contains("compile log")
                            || v.contains("link log")
                            || v.contains("unsupported value")
                            || v.contains("OpenGL error")
                            || v.contains("Failed to load")
                        {
                            self.probe_error = true;
                        }
                    }
                    5 => {
                        if e.error < 0 && cfg!(feature = "qa") {
                            eprintln!("QA mpv reply tag={} error={}", e.reply, e.error);
                        }
                        if self.load.reply(e.reply, e.error) {
                            self.failure_reason = Some(failure(e.error));
                            self.error = true;
                        }
                    }
                    6 if !e.data.is_null() => {
                        self.load
                            .start((*e.data.cast::<StartFile>()).playlist_entry_id);
                    }
                    7 if !e.data.is_null() => {
                        let end = &*e.data.cast::<EndFile>();
                        if cfg!(feature = "qa") {
                            eprintln!(
                                "QA mpv end entry={} reason={} error={}",
                                end.playlist_entry_id, end.reason, end.error
                            );
                        }
                        if !self.load.end(end) {
                            continue;
                        }
                        self.restarted = false;
                        match end.reason {
                            // Preserve the last position and ready flag so that
                            // playback history can record a genuine completion.
                            0 if self.ready && !self.error => self.finished = true,
                            5 => self.ready = false,
                            _ => {
                                self.failure_reason = Some(failure(end.error));
                                self.error = true;
                            }
                        }
                    }
                    8 if self.load.playing() && !self.error => {
                        self.ready = true;
                        self.quality.height = 0;
                        self.tick = Instant::now() - Duration::from_secs(1);
                    }
                    // MPV_EVENT_PLAYBACK_RESTART signals actual playback after
                    // opening or seeking, which may take a while for HLS.
                    21 if self.load.playing() && self.ready && !self.error => self.restarted = true,
                    // A dropped START_FILE or END_FILE invalidates our entry tracking.
                    24 if self.load != Load::Idle => {
                        self.load = Load::Idle;
                        self.error = true;
                    }
                    _ => {}
                }
            }
        }
        if self.ready && !self.error && !self.finished && self.tick.elapsed().as_millis() >= 110 {
            self.tick = Instant::now();
            if let Ok(p) = self.get("time-pos").parse() {
                self.position = p
            }
            if let Ok(d) = self.get("duration").parse() {
                self.duration = d
            }
            self.paused = self.release_after.is_none() && self.get("pause") == "yes";
        }
    }
    pub fn draw(&mut self, ctx: &egui::Context, rect: egui::Rect) -> Option<egui::TextureId> {
        self.events();
        if self.ready
            && !self.error
            && !self.finished
            && self
                .release_after
                .is_some_and(|n| n > 0 && self.frames >= n)
        {
            self.release_after = None;
            self.set("pause", "no");
            self.paused = false;
        }
        let dim = (rect.size() * ctx.pixels_per_point()).round();
        let size = [dim.x.max(1.) as i32, dim.y.max(1.) as i32];
        self.tune(size);
        let gl = &self.gl;
        ctx.request_repaint_after(Duration::from_millis(if self.paused || self.error {
            150
        } else {
            12
        }));
        unsafe {
            let update = self.dirty.swap(false, Ordering::Acquire)
                && (self.api.render_context_update)(self.renderer) & 1 != 0;
            if update || size != self.size || (self.ready && self.release_after == Some(0)) {
                let old = gl.get_parameter_framebuffer(glow::FRAMEBUFFER_BINDING);
                gl.bind_framebuffer(glow::FRAMEBUFFER, self.target);
                if self.size != size {
                    self.size = size;
                    gl.bind_texture(glow::TEXTURE_2D, self.texture);
                    gl.tex_image_2d(
                        glow::TEXTURE_2D,
                        0,
                        self.texture_format as i32,
                        size[0],
                        size[1],
                        0,
                        glow::RGBA,
                        glow::UNSIGNED_BYTE,
                        glow::PixelUnpackData::Slice(None),
                    );
                    for p in [glow::TEXTURE_MIN_FILTER, glow::TEXTURE_MAG_FILTER] {
                        gl.tex_parameter_i32(glow::TEXTURE_2D, p, glow::LINEAR as i32);
                    }
                    gl.framebuffer_texture_2d(
                        glow::FRAMEBUFFER,
                        glow::COLOR_ATTACHMENT0,
                        glow::TEXTURE_2D,
                        self.texture,
                        0,
                    );
                    gl.bind_texture(glow::TEXTURE_2D, None);
                }
                gl.disable(glow::SCISSOR_TEST);
                gl.disable(glow::BLEND);
                gl.disable(glow::FRAMEBUFFER_SRGB);
                let mut target = Fbo {
                    fbo: self.target?.0.get() as i32,
                    w: size[0],
                    h: size[1],
                    format: self.texture_format as i32,
                };
                // Prevent deliberate presentation waits from counting as GPU workload.
                let mut block = 0i32;
                let mut params = [
                    Param(3, (&raw mut target).cast()),
                    Param(12, (&raw mut block).cast()),
                    Param(0, null_mut()),
                ];
                if let Some((a, b)) = self.timer
                    && self.waiting
                    && (!gl
                        .supported_extensions()
                        .contains("GL_ARB_query_buffer_object")
                        || gl.get_parameter_i32(glow::QUERY_BUFFER_BINDING) == 0)
                    && gl.get_query_parameter_u32(b, glow::QUERY_RESULT_AVAILABLE) != 0
                {
                    let ns = |q| {
                        let mut n = 0u64;
                        gl.get_query_parameter_u64_with_offset(
                            q,
                            glow::QUERY_RESULT,
                            (&raw mut n) as usize,
                        );
                        n
                    };
                    let ms = ns(b).saturating_sub(ns(a)) as f64 / 1e6;
                    self.waiting = false;
                    if ms < 250. {
                        let prev = self.quality.render_ms;
                        self.quality.render_ms = if prev > 0. {
                            prev * 0.88 + ms * 0.12
                        } else {
                            ms
                        };
                    }
                }
                let measure = self.timer.filter(|_| !self.waiting);
                if let Some((a, _)) = measure {
                    gl.query_counter(a, glow::TIMESTAMP)
                }
                let ok = (self.api.render_context_render)(self.renderer, params.as_mut_ptr()) >= 0;
                if let Some((_, b)) = measure {
                    gl.query_counter(b, glow::TIMESTAMP);
                    self.waiting = true;
                }
                gl.bind_framebuffer(glow::FRAMEBUFFER, old);
                gl.viewport(0, 0, size[0], size[1]);
                if ok {
                    self.frames += 1;
                    if self.ready && self.release_after == Some(0) {
                        self.release_after = Some(self.frames);
                        ctx.request_repaint()
                    }
                } else if !self.finished {
                    self.load = Load::Idle;
                    self.error = true;
                }
            }
        }
        self.image.filter(|_| self.ready && self.frames > 0)
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        unsafe {
            (self.api.render_context_set_update_callback)(self.renderer, None, null_mut());
            (self.api.render_context_free)(self.renderer);
            if let Some(target) = self.target.take() {
                self.gl.delete_framebuffer(target)
            }
            (self.api.terminate_destroy)(self.mpv);
            if let Some((a, b)) = self.timer {
                self.gl.delete_query(a);
                self.gl.delete_query(b)
            }
            self.guard.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end(playlist_entry_id: i64, reason: i32) -> EndFile {
        EndFile {
            reason,
            error: 0,
            playlist_entry_id,
        }
    }

    #[test]
    fn recovery_ignores_stale_events_and_control_errors() {
        let mut load = Load::Pending(2);
        assert!(!load.reply(1, -12));
        assert!(!load.reply(0, -12));
        load.start(11);
        assert!(!load.end(&end(11, 4)));
        assert!(!load.reply(2, 0));
        load.start(12);
        assert!(!load.end(&end(11, 0)));
        assert!(load.playing());
        assert!(load.end(&end(12, 0)));
        assert!(!load.end(&end(12, 4)));
        load.start(11);
        assert_eq!(load, Load::Idle);
    }

    #[test]
    fn failed_load_cannot_be_revived() {
        let mut load = Load::Pending(7);
        assert!(load.reply(7, -12));
        assert!(!load.reply(7, 0));
        load.start(23);
        assert!(!load.playing());
    }

    #[test]
    fn playlist_redirect_tracks_the_replacement_entry() {
        let mut load = Load::Playing(3);
        assert!(load.end(&end(3, 5)));
        load.start(4);
        assert!(!load.end(&end(3, 2)));
        assert!(load.end(&end(4, 4)));
        assert_eq!(load, Load::Idle);
    }
}
