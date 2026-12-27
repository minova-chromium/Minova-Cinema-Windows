use eframe::glow::{self, HasContext};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use windows::Win32::Graphics::{Direct3D::D3D_FEATURE_LEVEL_11_0, Direct3D12::*, Dxgi::*};
use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow},
    },
    core::Interface,
};

/// Read the Windows desktop color mode on the display containing the player,
/// not merely the capabilities of the adapter used to render the window.
pub(super) fn display_mode(hwnd: isize) -> Option<String> {
    if hwnd == 0 {
        return None;
    }
    unsafe {
        let monitor = MonitorFromWindow(HWND(hwnd as *mut _), MONITOR_DEFAULTTONEAREST);
        if monitor.0.is_null() {
            return None;
        }
        let factory = CreateDXGIFactory1::<IDXGIFactory1>().ok()?;
        for i in 0..32 {
            let Ok(adapter) = factory.EnumAdapters1(i) else {
                break;
            };
            for j in 0..32 {
                let Ok(output) = adapter.EnumOutputs(j) else {
                    break;
                };
                let Ok(desc) = output.cast::<IDXGIOutput6>().and_then(|o| o.GetDesc1()) else {
                    continue;
                };
                if desc.Monitor != monitor || !desc.AttachedToDesktop.as_bool() {
                    continue;
                }
                use Common::*;
                let mode = match desc.ColorSpace {
                    DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020
                    | DXGI_COLOR_SPACE_RGB_STUDIO_G2084_NONE_P2020 => "HDR",
                    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709
                    | DXGI_COLOR_SPACE_RGB_STUDIO_G22_NONE_P709 => "SDR",
                    _ => "Advanced color",
                };
                return Some(format!("{mode} · {} bit", desc.BitsPerColor));
            }
        }
    }
    None
}

#[derive(Default, Serialize, Deserialize, PartialEq, Eq, Clone, Copy, Debug)]
pub enum Mode {
    Original,
    #[default]
    Balanced,
    High,
    Ultra,
    Auto,
}
impl Mode {
    pub const ALL: [Self; 5] = [
        Self::Auto,
        Self::Original,
        Self::Balanced,
        Self::High,
        Self::Ultra,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Original => "Original",
            Self::Balanced => "Balanced",
            Self::High => "High",
            Self::Ultra => "Ultra",
            Self::Auto => "Auto",
        }
    }
    pub fn neural(self) -> bool {
        matches!(self, Self::High | Self::Ultra)
    }
    pub fn shader(self) -> Option<std::path::PathBuf> {
        let file = match self {
            Self::High => "ArtCNN_C4F16.glsl",
            Self::Ultra => "ArtCNN_C4F32.glsl",
            _ => return None,
        };
        let exe = std::env::current_exe().ok()?;
        let here = exe.parent()?.join("shaders").join(file);
        if here.is_file() {
            return Some(here);
        }
        let dev = exe
            .parent()?
            .parent()?
            .parent()?
            .join("assets/shaders")
            .join(file);
        dev.is_file().then_some(dev)
    }
}
pub struct Gpu {
    pub name: String,
    pub dedicated_mb: usize,
}
impl Gpu {
    pub fn detect(gl: &glow::Context) -> Self {
        let renderer = unsafe { gl.get_parameter_string(glow::RENDERER) };
        let mut gpu = Self {
            name: renderer.clone(),
            dedicated_mb: 0,
        };
        // Only admit the adapter used by this GL context, never an idle second card.
        unsafe {
            let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
                return gpu;
            };
            for i in 0..32 {
                let Ok(adapter) = factory.EnumAdapters1(i) else {
                    break;
                };
                let Ok(desc) = adapter.GetDesc1() else {
                    continue;
                };
                let name = String::from_utf16_lossy(&desc.Description);
                let name = name.trim_end_matches('\0');
                if name.is_empty()
                    || !renderer.to_lowercase().contains(&name.to_lowercase())
                    || desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0
                {
                    continue;
                }
                let mut device: Option<ID3D12Device> = None;
                if D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut device).is_err() {
                    continue;
                }
                let Some(device) = device else { continue };
                let mut arch = D3D12_FEATURE_DATA_ARCHITECTURE::default();
                if device
                    .CheckFeatureSupport(
                        D3D12_FEATURE_ARCHITECTURE,
                        (&raw mut arch).cast(),
                        std::mem::size_of_val(&arch) as u32,
                    )
                    .is_ok()
                    && !arch.UMA.as_bool()
                {
                    gpu.name = name.into();
                    gpu.dedicated_mb = desc.DedicatedVideoMemory / (1024 * 1024);
                }
                break;
            }
        }
        gpu
    }
    pub fn supports(&self, mode: Mode) -> bool {
        match mode {
            Mode::High => self.dedicated_mb >= 2048,
            Mode::Ultra => self.dedicated_mb >= 6144,
            _ => true,
        }
    }
}
pub struct Quality {
    pub gpu: Gpu,
    pub selected: Mode,
    pub active: Mode,
    pub compare: bool,
    pub width: u32,
    pub height: u32,
    pub fits: bool,
    pub fallback: bool,
    pub drops: u64,
    pub render_ms: f64,
    pub shader_failed: bool,
    pub applied: Option<Mode>,
    pub last_poll: Instant,
    since: Instant,
    base: u64,
    bad: u8,
    good: u8,
    promoted: bool,
}
impl Quality {
    pub fn new(gpu: Gpu) -> Self {
        Self {
            gpu,
            selected: Mode::Balanced,
            active: Mode::Original,
            compare: false,
            width: 0,
            height: 0,
            fits: false,
            fallback: false,
            drops: 0,
            render_ms: 0.,
            shader_failed: false,
            applied: None,
            last_poll: Instant::now(),
            since: Instant::now(),
            base: 0,
            bad: 0,
            good: 0,
            promoted: false,
        }
    }
    pub fn select(&mut self, mode: Mode) {
        self.selected = mode;
        self.fallback = false;
        self.shader_failed = false;
        self.promoted = false;
        self.compare = false;
        self.applied = None;
        self.reset();
    }
    pub fn reset(&mut self) {
        self.bad = 0;
        self.good = 0;
        self.since = Instant::now();
        self.base = self.drops;
        self.render_ms = 0.;
    }
    pub fn target(&self) -> Mode {
        if self.compare
            || self.selected == Mode::Original
            || self.height == 0
            || self.width >= 3840
            || self.height > 1080
        {
            return Mode::Original;
        }
        if self.fallback || !self.fits || self.shader_failed {
            return Mode::Balanced;
        }
        let mode = if self.selected == Mode::Auto {
            if self.gpu.supports(Mode::Ultra) && (self.height <= 576 || self.promoted) {
                Mode::Ultra
            } else if self.gpu.supports(Mode::High) {
                Mode::High
            } else {
                Mode::Balanced
            }
        } else {
            self.selected
        };
        if self.gpu.supports(mode) {
            mode
        } else {
            Mode::Balanced
        }
    }
    pub fn observe(&mut self, now: Instant, fps: f64) {
        let elapsed = now.duration_since(self.since).as_secs_f64();
        if elapsed < 2. || !self.active.neural() || self.compare {
            return;
        }
        let missed = self.drops.saturating_sub(self.base);
        self.base = self.drops;
        self.since = now;
        let fps = if (10.0..=240.).contains(&fps) {
            fps
        } else {
            30.
        };
        let budget = 1000. / fps;
        if missed >= 3 || self.render_ms > budget * 0.88 {
            self.bad += 1;
            self.good = 0;
            if self.bad >= 2 {
                self.fallback = true;
            }
        } else {
            self.bad = 0;
            if missed == 0 && self.render_ms > 0. && self.render_ms < budget * 0.22 {
                self.good = self.good.saturating_add(1)
            } else {
                self.good = 0
            }
            if self.good >= 3
                && self.active == Mode::High
                && self.selected == Mode::Auto
                && self.gpu.supports(Mode::Ultra)
            {
                self.promoted = true;
            }
        }
    }
    pub fn reason(&self) -> &'static str {
        if self.compare {
            "Comparing original"
        } else if self.height > 1080 || self.width >= 3840 {
            "Native detail preserved"
        } else if self.shader_failed {
            "Shader unavailable"
        } else if self.fallback {
            "Reduced to keep playback smooth"
        } else if !self.fits && (self.selected.neural() || self.selected == Mode::Auto) {
            "Enlarge the window for ArtCNN"
        } else if self.active == Mode::High {
            "ArtCNN 16"
        } else if self.active == Mode::Ultra {
            "ArtCNN 32"
        } else if self.active == Mode::Balanced {
            "Lanczos + debanding"
        } else {
            "Standard scaling"
        }
    }
}
use crate::video::Player;
use eframe::egui;
use std::{process::Command, sync::mpsc};
pub struct Guard {
    pub probe: bool,
    pub verified: [Option<bool>; 2],
    pending: Option<(Mode, mpsc::Receiver<bool>)>,
    marked: bool,
    pub recovering: bool,
}
fn marker() -> std::path::PathBuf {
    crate::plex::dir().join("enhancement-running")
}
impl Guard {
    pub fn new(probe: bool) -> Self {
        let recovering = !probe && marker().exists();
        Self {
            probe,
            verified: [None; 2],
            pending: None,
            marked: false,
            recovering,
        }
    }
    pub fn checking(&self) -> bool {
        self.pending.is_some()
    }
    pub fn clear(&mut self) {
        if self.marked {
            let _ = std::fs::remove_file(marker());
            self.marked = false
        }
    }
    pub fn permit(&mut self, mode: Mode) -> Option<bool> {
        if self.probe {
            return Some(true);
        }
        if self.recovering {
            return Some(false);
        }
        if let Some((target, rx)) = &self.pending {
            let ok = match rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(_) => false,
            };
            self.verified[(*target == Mode::Ultra) as usize] = Some(ok);
            self.pending = None;
        }
        if let Some(ok) = self.verified[(mode == Mode::Ultra) as usize] {
            if ok && !self.marked {
                self.marked = std::fs::write(marker(), mode.name()).is_ok()
            }
            return Some(ok && self.marked);
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some((mode, rx));
        std::thread::spawn(move || {
            let result = (|| -> std::io::Result<bool> {
                let mut child = Command::new(std::env::current_exe()?)
                    .arg(format!("--gpu-probe={}", mode.name()))
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .spawn()?;
                let start = Instant::now();
                loop {
                    if let Some(status) = child.try_wait()? {
                        return Ok(status.code() == Some(42));
                    }
                    if start.elapsed() > Duration::from_secs(22) {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Ok(false);
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            })();
            let _ = tx.send(result.unwrap_or(false));
        });
        None
    }
}
/// Probe uses a generated YUV test source in an isolated GL context. No profile,
/// Plex session, user media or audio output is touched by the test.
pub fn run_probe(mode: Mode) -> eframe::Result {
    struct Probe {
        baseline: Vec<u8>,
        mode: Mode,
        player: Option<Player>,
        success: std::sync::Arc<std::sync::atomic::AtomicBool>,
    }
    impl eframe::App for Probe {
        fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
            if self.player.is_none() {
                let Some(mut p) = Player::new(frame, true) else {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                };
                p.quality.select(Mode::Balanced);
                p.set("aid", "no");
                p.start("av://lavfi:testsrc2=size=960x540:rate=30:duration=8,loop=loop=-1:size=1:start=0",None,0.,0.);
                self.player = Some(p);
            }
            let p = self.player.as_mut().unwrap();
            p.draw(
                ctx,
                egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600., 900.) / ctx.pixels_per_point(),
                ),
            );
            if p.frames >= 6 && self.baseline.is_empty() {
                self.baseline = p.sample_pixels();
                p.quality.select(self.mode);
            }
            if p.error || p.finished || p.frames >= 45 {
                let changed = self
                    .baseline
                    .iter()
                    .zip(p.sample_pixels())
                    .filter(|(a, b)| a.abs_diff(*b) > 4)
                    .count();
                #[cfg(feature = "qa")]
                eprintln!("changed {changed}, error {}", p.probe_error);
                let verified = p.frames >= 24
                    && !p.error
                    && p.quality.active == self.mode
                    && changed > 400
                    && !p.probe_error;
                self.success
                    .store(verified, std::sync::atomic::Ordering::Release);
                #[cfg(feature = "qa")]
                eprintln!(
                    "Probe {:?} GPU {:?} mb {} ready={} error={} frames={} active={:?} pass={} time={} drops={} shaders={}",
                    self.mode,
                    p.quality.gpu.name,
                    p.quality.gpu.dedicated_mb,
                    p.ready,
                    p.error,
                    p.frames,
                    p.quality.active,
                    verified,
                    p.quality.render_ms,
                    p.quality.drops,
                    p.get("glsl-shaders")
                );
                ctx.send_viewport_cmd(egui::ViewportCommand::Close)
            }
        }
        fn on_exit(&mut self, _: Option<&glow::Context>) {
            self.player.take();
        }
    }
    let ok = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let success = ok.clone();
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([64., 64.])
        .with_position([-30000., -30000.])
        .with_taskbar(false)
        .with_active(false)
        .with_decorations(false);
    let result = eframe::run_native(
        "Minova Shader Check",
        eframe::NativeOptions {
            viewport,
            persist_window: false,
            renderer: eframe::Renderer::Glow,
            ..Default::default()
        },
        Box::new(move |_| {
            Ok(Box::new(Probe {
                baseline: vec![],
                mode,
                player: None,
                success,
            }))
        }),
    );
    if result.is_ok() && ok.load(std::sync::atomic::Ordering::Acquire) {
        std::process::exit(42)
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup(mb: usize) -> Quality {
        let mut q = Quality::new(Gpu {
            name: "test".into(),
            dedicated_mb: mb,
        });
        q.height = 576;
        q.width = 720;
        q.fits = true;
        q.select(Mode::Auto);
        q
    }
    #[test]
    fn limits() {
        let mut q = setup(0);
        assert_eq!(q.target(), Mode::Balanced);
        q.select(Mode::Ultra);
        assert_eq!(q.target(), Mode::Balanced);
        let mut q = setup(4096);
        assert_eq!(q.target(), Mode::High);
        q.height = 2160;
        assert_eq!(q.target(), Mode::Original);
    }
    #[test]
    fn temporary_comparison() {
        let mut q = setup(8192);
        assert_eq!(q.target(), Mode::Ultra);
        q.compare = true;
        assert_eq!(q.target(), Mode::Original);
        q.compare = false;
        q.fits = false;
        assert_eq!(q.target(), Mode::Balanced);
    }
    #[test]
    fn load_protection() {
        let mut q = setup(8192);
        q.active = Mode::Ultra;
        for _ in 0..2 {
            q.drops += 5;
            q.observe(q.since + Duration::from_secs(3), 25.)
        }
        assert_eq!(q.target(), Mode::Balanced);
        assert_eq!(q.selected, Mode::Auto);
        q.select(Mode::Auto);
        assert_eq!(q.target(), Mode::Ultra)
    }
    #[test]
    fn auto_promotion() {
        let mut q = setup(8192);
        q.height = 720;
        q.active = q.target();
        assert_eq!(q.active, Mode::High);
        q.render_ms = 1.2;
        for _ in 0..3 {
            q.observe(q.since + Duration::from_secs(3), 30.)
        }
        assert_eq!(q.target(), Mode::Ultra)
    }
}
