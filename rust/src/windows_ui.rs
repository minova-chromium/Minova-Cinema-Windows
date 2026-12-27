//! One HWND per process: the library owns its placement, the playback host owns
//! the system media session. Native callbacks only queue commands for egui.
use super::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ptr::null_mut;
use windows::{
    Foundation::TypedEventHandler,
    Media::{
        MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls as Transport,
        SystemMediaTransportControlsButton as Button,
        SystemMediaTransportControlsButtonPressedEventArgs as Pressed,
    },
    Win32::{
        Foundation::HWND as Window,
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            WinRT::{
                ISystemMediaTransportControlsInterop, RO_INIT_SINGLETHREADED, RoInitialize,
                RoUninitialize,
            },
        },
        UI::{
            Shell::{ITaskbarList3, THB_ICON, THB_TOOLTIP, THBN_CLICKED, THUMBBUTTON, TaskbarList},
            WindowsAndMessaging::HICON as Icon,
        },
    },
};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST,
        MONITORINFOEXW, MonitorFromRect, MonitorFromWindow,
    },
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        Shell::{
            DefSubclassProc, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
            RemoveWindowSubclass, SetWindowSubclass, Shell_NotifyIconW,
        },
        WindowsAndMessaging::*,
    },
};

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
struct Bounds {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    maximized: bool,
    device: [u16; 32],
    origin: [i32; 2],
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Options {
    media: bool,
    tray: bool,
    remember: bool,
    placement: Option<Bounds>,
    discord: bool,
    titles: bool,
    application_id: String,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            media: true,
            tray: false,
            remember: true,
            placement: None,
            discord: false,
            titles: false,
            application_id: String::new(),
        }
    }
}

fn fit(saved: Bounds, work: [i32; 4], dpi: u32) -> Option<Bounds> {
    let [l, t, r, b] = work;
    let width = r.checked_sub(l)?;
    let height = b.checked_sub(t)?;
    if width < 320 || height < 200 || saved.w <= 0 || saved.h <= 0 {
        return None;
    }
    let minimum = |size: i32| size * dpi.clamp(96, 768) as i32 / 96;
    let w = saved.w.clamp(minimum(940).min(width), width);
    let h = saved.h.clamp(minimum(600).min(height), height);
    Some(Bounds {
        x: saved.x.clamp(l, r - w),
        y: saved.y.clamp(t, b - h),
        w,
        h,
        ..saved
    })
}

fn display(monitor: HMONITOR) -> Option<MONITORINFOEXW> {
    let mut info: MONITORINFOEXW = unsafe { std::mem::zeroed() };
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if monitor.is_null() || unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo) } == 0 {
        return None;
    }
    Some(info)
}

struct Lookup {
    device: [u16; 32],
    found: HMONITOR,
}

unsafe extern "system" fn find_monitor(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    data: isize,
) -> i32 {
    // EnumDisplayMonitors invokes this synchronously, with our local Lookup.
    let lookup = unsafe { &mut *(data as *mut Lookup) };
    if display(monitor).is_some_and(|info| info.szDevice == lookup.device) {
        lookup.found = monitor;
        return 0;
    }
    1
}

fn restore(hwnd: HWND, mut p: Bounds) {
    let target = RECT {
        left: p.x,
        top: p.y,
        right: p.x.saturating_add(p.w),
        bottom: p.y.saturating_add(p.h),
    };
    unsafe {
        let mut lookup = Lookup {
            device: p.device,
            found: null_mut(),
        };
        if p.device[0] != 0 {
            EnumDisplayMonitors(
                null_mut(),
                std::ptr::null(),
                Some(find_monitor),
                (&mut lookup as *mut Lookup) as isize,
            );
        }
        let monitor = if lookup.found.is_null() {
            MonitorFromRect(&target, MONITOR_DEFAULTTONEAREST)
        } else {
            lookup.found
        };
        let Some(info) = display(monitor) else {
            return;
        };
        let (mut dpi, mut y) = (96, 96);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut y);
        let a = info.monitorInfo.rcWork;
        if p.device[0] != 0 {
            p.x = p.x.saturating_sub(p.origin[0]).saturating_add(a.left);
            p.y = p.y.saturating_sub(p.origin[1]).saturating_add(a.top);
        }
        if let Some(b) = fit(p, [a.left, a.top, a.right, a.bottom], dpi) {
            SetWindowPos(
                hwnd,
                null_mut(),
                b.x,
                b.y,
                b.w,
                b.h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            if b.maximized {
                ShowWindowAsync(hwnd, SW_MAXIMIZE);
            }
        }
    }
}

fn capture(hwnd: HWND, previous: Option<Bounds>) -> Option<Bounds> {
    unsafe {
        if IsIconic(hwnd) != 0 || IsWindowVisible(hwnd) == 0 {
            return None;
        }
        let mut r: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut r) == 0 {
            return None;
        }
        let info = display(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST))?;
        let a = info.monitorInfo.rcWork;
        if IsZoomed(hwnd) != 0 {
            let mut placement: WINDOWPLACEMENT = std::mem::zeroed();
            placement.length = size_of::<WINDOWPLACEMENT>() as u32;
            if GetWindowPlacement(hwnd, &mut placement) == 0 {
                return previous;
            }
            // WINDOWPLACEMENT normal bounds use workspace coordinates.
            r = placement.rcNormalPosition;
            let dx = a.left - info.monitorInfo.rcMonitor.left;
            let dy = a.top - info.monitorInfo.rcMonitor.top;
            r.left += dx;
            r.top += dy;
            r.right += dx;
            r.bottom += dy;
        }
        let w = r.right.checked_sub(r.left)?;
        let h = r.bottom.checked_sub(r.top)?;
        (w >= 320 && h >= 200).then_some(Bounds {
            x: r.left,
            y: r.top,
            w,
            h,
            maximized: IsZoomed(hwnd) != 0,
            device: info.szDevice,
            origin: [a.left, a.top],
        })
    }
}

const SUBCLASS: usize = 0x4d43;
const TRAY: u32 = WM_APP + 0x335;
const COMMAND: u32 = WM_APP + 0x336;
const HIDE: u32 = WM_APP + 0x337;
const BACKWARD: usize = 1;
const TOGGLE: usize = 2;
const FORWARD: usize = 3;
const START: usize = 4;
const PAUSE_MEDIA: usize = 5;
const STOP: usize = 6;

// The subclass runs on the window thread only. No raw Rust state pointers are
// retained by Windows or callbacks. UI input remains on the libmpv owner thread.
thread_local! {
    static TO_TRAY:Cell<bool>=const {Cell::new(false)};
    static HIDDEN:Cell<bool>=const {Cell::new(false)};
    static PLAYER:Cell<bool>=const {Cell::new(false)};
    static MEDIA:Cell<bool>=const {Cell::new(false)};
    static SMTC:Cell<bool>=const {Cell::new(false)};
    static EVENTS: RefCell<VecDeque<usize>> = const { RefCell::new(VecDeque::new()) };
    static SHELL_RESTART:Cell<u32>=const {Cell::new(0)};
    static BUTTON_CREATED:Cell<u32>=const {Cell::new(0)};
    static RESET_BUTTONS:Cell<bool>=const {Cell::new(false)};
}

fn enqueue(action: usize) {
    EVENTS.with_borrow_mut(|events| {
        // A stop takes precedence. Bound autorepeating seek keys if playback
        // is briefly busy switching decoder or display.
        if action == STOP {
            events.clear();
        }
        if events.front() != Some(&STOP) && events.len() < 12 {
            events.push_back(action);
        }
    });
}

fn dequeue() -> Option<usize> {
    EVENTS.with_borrow_mut(VecDeque::pop_front)
}

fn utf16<const N: usize>(text: &str) -> [u16; N] {
    let mut buf = [0; N];
    for (dest, ch) in buf.iter_mut().take(N - 1).zip(text.encode_utf16()) {
        *dest = ch;
    }
    buf
}

fn tray_icon(hwnd: HWND, add: bool) -> bool {
    unsafe {
        let mut icon: NOTIFYICONDATAW = std::mem::zeroed();
        icon.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        icon.hWnd = hwnd;
        icon.uID = 1;
        if add {
            icon.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE;
            icon.uCallbackMessage = TRAY;
            icon.hIcon = SendMessageW(hwnd, WM_GETICON, ICON_SMALL2 as usize, 0) as HICON;
            if icon.hIcon.is_null() {
                icon.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
            }
            icon.szTip = utf16("Minova Cinema · Restore window");
        }
        Shell_NotifyIconW(if add { NIM_ADD } else { NIM_DELETE }, &icon) != 0
    }
}

fn unhide(hwnd: HWND) {
    if HIDDEN.replace(false) {
        unsafe {
            KillTimer(hwnd, SUBCLASS);
            tray_icon(hwnd, false);
            ShowWindowAsync(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
    }
}

unsafe extern "system" fn callback(
    hwnd: HWND,
    msg: u32,
    wp: usize,
    lp: isize,
    _: usize,
    _: usize,
) -> isize {
    unsafe {
        match msg {
            WM_SIZE if TO_TRAY.get() && wp == SIZE_MINIMIZED as usize => {
                PostMessageW(hwnd, HIDE, 0, 0);
            }
            HIDE => {
                if TO_TRAY.get() && !HIDDEN.get() && IsIconic(hwnd) != 0 && tray_icon(hwnd, true) {
                    HIDDEN.set(true);
                    ShowWindowAsync(hwnd, SW_HIDE);
                    if PLAYER.get() {
                        SetTimer(hwnd, SUBCLASS, 200, None);
                    }
                }
                return 0;
            }
            // Hidden windows normally receive no paint events. Keep the
            // player's command queue and end-of-file reporting alive.
            WM_TIMER if wp == SUBCLASS && HIDDEN.get() => {
                PostMessageW(hwnd, WM_PAINT, 0, 0);
                return 0;
            }
            TRAY if matches!(lp as u32, WM_LBUTTONUP | WM_RBUTTONUP | WM_LBUTTONDBLCLK) => {
                unhide(hwnd);
                return 0;
            }
            WM_NCDESTROY => {
                if HIDDEN.replace(false) {
                    tray_icon(hwnd, false);
                }
                RemoveWindowSubclass(hwnd, Some(callback), SUBCLASS);
            }
            _ if msg != 0 && msg == SHELL_RESTART.get() => {
                unhide(hwnd);
            }
            _ if msg != 0 && msg == BUTTON_CREATED.get() => {
                RESET_BUTTONS.set(true);
            }
            _ if MEDIA.get() => {
                let action = match msg {
                    WM_COMMAND if (wp >> 16) as u32 == THBN_CLICKED => wp & 0xffff,
                    COMMAND => wp,
                    WM_APPCOMMAND if !SMTC.get() => match (lp >> 16) & 0xfff {
                        11 | 49 => FORWARD,
                        12 | 50 => BACKWARD,
                        13 => STOP,
                        14 => TOGGLE,
                        46 => START,
                        47 => PAUSE_MEDIA,
                        _ => 0,
                    },
                    _ => 0,
                };
                if (BACKWARD..=STOP).contains(&action) {
                    enqueue(action);
                    PostMessageW(hwnd, WM_PAINT, 0, 0);
                    return 1;
                }
            }
            _ => (),
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

struct MediaSession {
    transport: Transport,
    token: i64,
}
impl MediaSession {
    fn new(hwnd: HWND) -> windows::core::Result<Self> {
        let factory = windows::core::factory::<Transport, ISystemMediaTransportControlsInterop>()?;
        let controls: Transport = unsafe { factory.GetForWindow(Window(hwnd))? };
        controls.SetIsPlayEnabled(true)?;
        controls.SetIsPauseEnabled(true)?;
        controls.SetIsStopEnabled(true)?;
        controls.SetIsFastForwardEnabled(true)?;
        controls.SetIsRewindEnabled(true)?;
        controls.SetIsNextEnabled(true)?;
        controls.SetIsPreviousEnabled(true)?;
        let updater = controls.DisplayUpdater()?;
        updater.SetType(MediaPlaybackType::Video)?;
        updater
            .VideoProperties()?
            .SetTitle(&"Minova Cinema".into())?;
        updater.Update()?;
        let target = hwnd as usize;
        let token = controls.ButtonPressed(&TypedEventHandler::<Transport, Pressed>::new(
            move |_, args| {
                let action = match args.ok()?.Button()? {
                    Button::Play => START,
                    Button::Pause => PAUSE_MEDIA,
                    Button::Stop => STOP,
                    Button::Previous | Button::Rewind => BACKWARD,
                    Button::Next | Button::FastForward => FORWARD,
                    _ => return Ok(()),
                };
                unsafe {
                    PostMessageW(target as _, COMMAND, action, 0);
                }
                Ok(())
            },
        ))?;
        let session = Self {
            transport: controls,
            token,
        };
        session.transport.SetIsEnabled(true)?;
        Ok(session)
    }
}
impl Drop for MediaSession {
    fn drop(&mut self) {
        let _ = self.transport.RemoveButtonPressed(self.token);
        let _ = self
            .transport
            .SetPlaybackStatus(MediaPlaybackStatus::Stopped);
        let _ = self.transport.SetIsEnabled(false);
    }
}

fn button(id: usize, name: &str, paused: bool) -> THUMBBUTTON {
    let mut pixels = [0u32; 32 * 32];
    for y in 0i32..32 {
        for x in 0i32..32 {
            let tx = if id == BACKWARD { 31 - x } else { x };
            let dy = (y - 16).abs();
            let solid = if id == TOGGLE {
                if paused {
                    (8..=24).contains(&x) && dy * 3 <= (24 - x) * 2
                } else {
                    ((8..=13).contains(&x) || (19..=24).contains(&x)) && (6..=25).contains(&y)
                }
            } else {
                [4, 16]
                    .iter()
                    .any(|&left| (left..left + 12).contains(&tx) && dy <= left + 12 - tx)
            };
            if solid {
                pixels[(y * 32 + x) as usize] = 0xff19ddde;
            }
        }
    }
    let handle = unsafe {
        CreateIcon(
            null_mut(),
            32,
            32,
            1,
            32,
            [0u8; 128].as_ptr(),
            pixels.as_ptr().cast(),
        )
    };
    THUMBBUTTON {
        dwMask: THB_ICON | THB_TOOLTIP,
        iId: id as u32,
        hIcon: Icon(handle),
        szTip: utf16(name),
        ..Default::default()
    }
}

#[derive(Default)]
struct Taskbar {
    object: Option<ITaskbarList3>,
    paused: Option<bool>,
    retry: Option<Instant>,
}
impl Taskbar {
    fn update(&mut self, hwnd: HWND, paused: bool) {
        if RESET_BUTTONS.replace(false) {
            *self = Default::default();
        }
        if self.paused == Some(paused)
            || self
                .retry
                .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
        {
            return;
        }
        self.retry = Some(Instant::now());
        unsafe {
            if self.object.is_none() {
                let Ok(obj): windows::core::Result<ITaskbarList3> =
                    CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)
                else {
                    return;
                };
                if obj.HrInit().is_err() {
                    return;
                }
                self.object = Some(obj);
            }
            let Some(obj) = &self.object else { return };
            let buttons = [
                button(BACKWARD, "Back 10 seconds", paused),
                button(TOGGLE, if paused { "Play" } else { "Pause" }, paused),
                button(FORWARD, "Forward 10 seconds", paused),
            ];
            let result = if self.paused.is_none() {
                obj.ThumbBarAddButtons(Window(hwnd), &buttons)
            } else {
                obj.ThumbBarUpdateButtons(Window(hwnd), &buttons)
            };
            for b in buttons {
                if !b.hIcon.0.is_null() {
                    DestroyIcon(b.hIcon.0);
                }
            }
            if result.is_ok() {
                self.paused = Some(paused);
                self.retry = None;
            }
        }
    }
}

#[derive(Default)]
pub(super) struct State {
    hwnd: usize,
    com: bool,
    session: Option<MediaSession>,
    taskbar: Taskbar,
    discord: Option<presence::Client>,
    paused: Option<bool>,
    placement: Option<Bounds>,
    changed: Option<Instant>,
    stop: bool,
}

impl State {
    pub(super) fn stop_requested(&mut self) -> bool {
        std::mem::take(&mut self.stop)
    }
    fn init(&mut self, frame: &eframe::Frame, child: bool, options: &Options) {
        let Ok(handle) = frame.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(h) = handle.as_raw() else {
            return;
        };
        let hwnd = h.hwnd.get() as HWND;
        unsafe {
            if SetWindowSubclass(hwnd, Some(callback), SUBCLASS, 0) == 0 {
                return;
            }
            self.hwnd = hwnd as usize;
            PLAYER.set(child);
            MEDIA.set(child && options.media);
            SHELL_RESTART.set(RegisterWindowMessageW(
                utf16::<24>("TaskbarCreated").as_ptr(),
            ));
            BUTTON_CREATED.set(RegisterWindowMessageW(
                utf16::<32>("TaskbarButtonCreated").as_ptr(),
            ));
            if child && options.media {
                self.com = RoInitialize(RO_INIT_SINGLETHREADED).is_ok();
                self.session = MediaSession::new(hwnd).ok();
                SMTC.set(self.session.is_some());
            }
        }
        if !child && options.remember {
            self.placement = options.placement;
            if let Some(bounds) = self.placement {
                restore(hwnd, bounds);
            }
        }
    }
}

impl Drop for State {
    fn drop(&mut self) {
        if self.hwnd == 0 {
            return;
        }
        let hwnd = self.hwnd as HWND;
        unsafe {
            if HIDDEN.replace(false) {
                KillTimer(hwnd, SUBCLASS);
                tray_icon(hwnd, false);
            }
            RemoveWindowSubclass(hwnd, Some(callback), SUBCLASS);
            self.session.take();
            self.taskbar.object.take();
            if self.com {
                RoUninitialize();
            }
        }
    }
}

impl Preview {
    pub(super) fn windows_close(&mut self) {
        if self.qa.is_none()
            && !self.host_session.child
            && self.prefs.windows.remember
            && let Some(bounds) = self.windows.placement
            && self.prefs.windows.placement != Some(bounds)
        {
            // The disposable player may have saved volume or picture changes
            // while its hidden library window was waiting to close.
            if let Some(mut latest) = Preferences::load() {
                latest.windows.placement = Some(bounds);
                latest.write();
            } else {
                self.prefs.windows.placement = Some(bounds);
                self.prefs.write();
            }
        }
        self.windows = Default::default();
    }
    pub(super) fn windows_tick(&mut self, ctx: &Context, frame: &eframe::Frame) {
        if self.qa.is_some() {
            return;
        }
        let s = &mut self.windows;
        let opt = &mut self.prefs.windows;
        let child = self.host_session.child;
        if s.hwnd == 0 {
            s.init(frame, child, opt);
            if s.hwnd == 0 {
                return;
            }
        }
        TO_TRAY.set(opt.tray);
        let hwnd = s.hwnd as HWND;
        if !child {
            if opt.remember
                && !ctx.input(|i| i.viewport().fullscreen.unwrap_or(false))
                && let Some(bounds) = capture(hwnd, s.placement)
                && s.placement != Some(bounds)
            {
                s.placement = Some(bounds);
                s.changed = Some(Instant::now());
            }
            if opt.remember
                && let Some(at) = s.changed
            {
                let left = Duration::from_millis(650).saturating_sub(at.elapsed());
                if left.is_zero() {
                    s.changed = None;
                    opt.placement = s.placement;
                    self.prefs.write();
                } else {
                    ctx.request_repaint_after(left);
                }
            }
            return;
        }
        let (Some(p), Some(request)) = (&mut self.player, &self.current) else {
            return;
        };
        if !p.ready || p.error {
            s.discord.take();
            EVENTS.with_borrow_mut(VecDeque::clear);
            return;
        }
        while let Some(action) = dequeue() {
            match action {
                BACKWARD => p.seek(p.position - 10.),
                FORWARD => p.seek(p.position + 10.),
                STOP => {
                    s.stop = true;
                    return;
                }
                TOGGLE => p.toggle(),
                START if p.paused => p.toggle(),
                PAUSE_MEDIA if !p.paused => p.toggle(),
                _ => (),
            }
        }
        if opt.media {
            s.taskbar.update(hwnd, p.paused);
            if s.paused != Some(p.paused)
                && let Some(session) = &s.session
            {
                let status = if p.paused {
                    MediaPlaybackStatus::Paused
                } else {
                    MediaPlaybackStatus::Playing
                };
                if session.transport.SetPlaybackStatus(status).is_ok() {
                    s.paused = Some(p.paused);
                }
            }
        }
        if opt.discord {
            if s.discord.is_none() {
                s.discord = presence::Client::start(opt.discord, &opt.application_id);
            }
            if let Some(client) = &mut s.discord {
                // Local filenames and personal paths are always private.
                let title = request
                    .item
                    .as_ref()
                    .filter(|_| {
                        opt.titles
                            && !request.trailer
                            && matches!(request.source, Source::DirectPlay | Source::PlexStream)
                    })
                    .map(|t| t.name.as_str());
                client.update(p.paused, title);
            }
        }
    }

    pub(super) fn windows_options(&mut self, ui: &mut Ui) {
        let opt = &mut self.prefs.windows;
        let w = ui.available_width();
        let h = 40. + 4. * 89. + if opt.discord { 176. } else { 0. };
        let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        settings::heading(ui, r.min + vec2(0., 14.), "Windows & privacy");
        let mut y = r.top() + 40.;
        let mut changed = false;
        for (icon, title, description, value) in [
            (
                SMALL,
                "Remember window size and position",
                "Open the library on the same display when it’s available.",
                &mut opt.remember,
            ),
            (
                PAUSE,
                "Windows media controls",
                "Use media keys and taskbar buttons to pause, resume or seek 10 seconds.",
                &mut opt.media,
            ),
            (
                "\u{e921}",
                "Minimize to tray",
                "Click the Minova icon in the notification area to restore the window.",
                &mut opt.tray,
            ),
            (
                LINK,
                "Discord Rich Presence",
                "Let others on Discord see when you’re watching or paused.",
                &mut opt.discord,
            ),
        ] {
            changed |= settings::switch(
                ui,
                boxat(r.left(), y, w, 89.),
                icon,
                title,
                description,
                value,
            );
            y += 89.;
        }
        if !opt.remember {
            opt.placement = None;
            self.windows.placement = None;
            self.windows.changed = None;
        }
        if opt.discord {
            text(
                ui,
                pos2(r.left() + 45., y + 26.),
                "Public Discord application ID",
                16.,
                WHITE,
                "semibold",
            );
            let input = boxat(r.right() - 284., y + 10., 284., 43.);
            let before = opt.application_id.clone();
            field(
                ui,
                input,
                "Numeric application ID",
                &mut opt.application_id,
                false,
                false,
            );
            if before != opt.application_id {
                opt.application_id.retain(|c| c.is_ascii_digit());
                opt.application_id.truncate(20);
                changed = true;
            }
            let valid = presence::valid_id(&opt.application_id);
            let hint = if valid {
                "Status updates start on your next video."
            } else {
                "Inactive until you enter a valid application ID. Never enter a secret."
            };
            text(
                ui,
                pos2(r.left() + 45., y + 70.),
                hint,
                14.,
                if valid { TEAL } else { DIM },
                "body",
            );
            changed |= settings::switch(
                ui,
                boxat(r.left(), y + 87., w, 89.),
                TV,
                "Show titles on Discord",
                "Include the Plex movie or episode title. Local filenames stay private.",
                &mut opt.titles,
            );
        } else {
            opt.titles = false;
        }
        if changed && self.qa.is_none() {
            TO_TRAY.set(opt.tray);
            self.prefs.write();
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn key_repeats_are_bounded_and_stop_takes_priority() {
        for _ in 0..53 {
            enqueue(FORWARD);
        }
        assert_eq!(EVENTS.with_borrow(VecDeque::len), 12);
        enqueue(STOP);
        enqueue(START);
        assert_eq!(dequeue(), Some(STOP));
        assert_eq!(dequeue(), None);
    }
    #[test]
    fn privacy_defaults_and_legacy_settings() {
        let options: Options = serde_json::from_str("{}").unwrap();
        assert!(!options.discord && !options.titles && !options.tray);
        assert!(options.media && options.remember);
    }
    #[test]
    fn restore_negative_monitor_or_recover_to_remaining_display() {
        let old = Bounds {
            x: -1710,
            y: 50,
            w: 1150,
            h: 700,
            maximized: false,
            ..Default::default()
        };
        assert!(fit(old, [-1920, 0, 0, 1040], 96) == Some(old));
        let new = fit(old, [0, 0, 1366, 728], 144).unwrap();
        assert_eq!((new.x, new.y, new.w, new.h), (0, 0, 1366, 728));
        assert!(fit(old, [0, 0, 0, 0], 96).is_none());
    }
    #[test]
    fn bad_or_oversized_saved_bounds_never_escape_work_area() {
        let old = Bounds {
            x: i32::MAX,
            y: i32::MIN,
            w: i32::MAX,
            h: i32::MAX,
            maximized: true,
            ..Default::default()
        };
        let new = fit(old, [20, 35, 1940, 1100], 96).unwrap();
        assert_eq!((new.x, new.y, new.w, new.h), (20, 35, 1920, 1065));
        assert!(new.maximized);
    }
}
