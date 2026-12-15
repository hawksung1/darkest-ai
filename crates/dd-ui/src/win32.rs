//! Win32 overlay window (Windows only; type-checked elsewhere with feature
//! `win32-typecheck`). A layered, click-through, topmost, non-activating
//! popup window that shows a premultiplied BGRA bitmap through
//! `UpdateLayeredWindow` and follows the game's client area.
//!
//! Guarantees by construction (design `docs/design/dd-hud.md` section 2):
//! - never takes focus: `WS_EX_NOACTIVATE`, shown with `SW_SHOWNOACTIVATE`,
//!   moved with `SWP_NOACTIVATE`, `WM_MOUSEACTIVATE` -> `MA_NOACTIVATE`;
//! - never takes input: `WS_EX_LAYERED | WS_EX_TRANSPARENT` (the system
//!   sends mouse input to the window below), `WM_NCHITTEST` -> `HTTRANSPARENT`;
//! - no input injection, hooks, hotkeys or cursor changes in this module
//!   (the safety hook and stop hotkeys live in [`safety`], which sends no
//!   input either; the diagnostic window-message poster lives in [`bgpost`]
//!   and is reachable only through a hardware-confirmed permit);
//! - not in the taskbar or Alt+Tab (`WS_EX_TOOLWINDOW`);
//! - hidden while the followed game is not in the foreground, invisible,
//!   cloaked or minimized (review M-6), and re-raised to topmost when the
//!   game comes back to the front;
//! - excluded from screen capture **only when asked** (setting
//!   [`OverlayOptions::exclude_from_capture`], off by default) and only on
//!   Windows 10 2004+ (build 19041), where `WDA_EXCLUDEFROMCAPTURE` exists;
//!   the result is read back with `GetWindowDisplayAffinity` (review M-5).
//!
//! Unverified on real hardware (no Windows build in the sandbox): runs only
//! in CI `windows-latest` (compile) and on the user's PC (behaviour).

pub mod bgpost;
pub mod safety;

use std::ffi::c_void;
use std::fmt;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
use windows_sys::Win32::Foundation::{
    GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, BitBlt,
    ClientToScreen, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    GetDC, GetMonitorInfoW, HBITMAP, HDC, HGDIOBJ, MONITOR_DEFAULTTONEAREST,
    MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, MonitorFromWindow, ReleaseDC, SRCCOPY,
    ScreenToClient, SelectObject,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows_sys::Win32::UI::HiDpi::{
    AreDpiAwarenessContextsEqual, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor,
    GetDpiForWindow, GetThreadDpiAwarenessContext, MDT_EFFECTIVE_DPI,
    SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnumWindows, FindWindowW,
    GWL_STYLE, GetClientRect, GetCursorPos, GetForegroundWindow, GetWindowDisplayAffinity,
    GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, HTTRANSPARENT, HWND_TOPMOST, IsIconic,
    IsWindow, IsWindowVisible, MA_NOACTIVATE, MSG, PM_REMOVE, PeekMessageW, RegisterClassExW,
    SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowDisplayAffinity,
    SetWindowPos, ShowWindow, TranslateMessage, ULW_ALPHA, UpdateLayeredWindow,
    WDA_EXCLUDEFROMCAPTURE, WM_MOUSEACTIVATE, WM_NCHITTEST, WM_QUIT, WNDCLASSEXW, WS_CAPTION,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    WindowFromPoint,
};

use crate::display::{
    DisplayMode, HideReason, ScreenRect, WindowState, capture_exclusion_supported, classify,
    overlay_visibility,
};

/// A failed Win32 call: function name and `GetLastError` code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Win32Error {
    pub call: &'static str,
    pub code: u32,
}

impl fmt::Display for Win32Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} failed (error {})", self.call, self.code)
    }
}

impl std::error::Error for Win32Error {}

fn last_error(call: &'static str) -> Win32Error {
    // SAFETY: GetLastError has no preconditions.
    let code = unsafe { GetLastError() };
    Win32Error { call, code }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn rect(r: RECT) -> ScreenRect {
    ScreenRect::new(r.left, r.top, r.right, r.bottom)
}

/// Makes this process per-monitor DPI aware (v2) so every rect is in
/// physical pixels. Call once, before creating windows. Returns `false`
/// if it was already set (e.g. by a manifest) or is unsupported.
pub fn enable_per_monitor_dpi_awareness() -> bool {
    // SAFETY: plain call with a predefined pseudo-handle.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) != 0 }
}

/// `true` if this thread runs per-monitor DPI aware (v2), so every rect
/// is in physical pixels.
pub fn per_monitor_dpi_aware() -> bool {
    // SAFETY: plain queries; the context handles are pseudo-handles.
    unsafe {
        AreDpiAwarenessContextsEqual(
            GetThreadDpiAwarenessContext(),
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        ) != 0
    }
}

/// The Windows build number (e.g. 19041 = 10 2004, 22000 = 11), read with
/// `RtlGetVersion` (not subject to the manifest-based version lie of
/// `GetVersionExW`). `None` if the call fails.
pub fn os_build_number() -> Option<u32> {
    // SAFETY: the struct is zeroed with its size field set, as required.
    unsafe {
        let mut v: OSVERSIONINFOW = std::mem::zeroed();
        v.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOW>() as u32;
        (RtlGetVersion(&mut v) >= 0).then_some(v.dwBuildNumber)
    }
}

/// Process id owning `h` (0 if unknown).
fn window_pid(h: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: valid out-param; a dead handle just yields 0.
    unsafe { GetWindowThreadProcessId(h, &mut pid) };
    pid
}

/// A top-level window of another program, by handle value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameWindow(pub isize);

impl GameWindow {
    fn hwnd(self) -> HWND {
        self.0 as HWND
    }

    /// Finds a top-level window by exact title (read-only lookup). DD1's
    /// window title is unverified (experiment E5a); the demo takes it as an
    /// argument.
    pub fn find_by_title(title: &str) -> Option<GameWindow> {
        let t = wide(title);
        // SAFETY: `t` is a NUL-terminated UTF-16 string that outlives the call.
        let h = unsafe { FindWindowW(null(), t.as_ptr()) };
        (!h.is_null()).then_some(GameWindow(h as isize))
    }

    /// The visible top-level window of the one running process whose image
    /// path is DD1's executable inside `game_dir` (the detected install).
    /// A window that merely has the game's title is never followed (review
    /// 2026-12-12 M-2). `None` if no such process, more than one, or no
    /// visible window.
    pub fn find_dd1(game_dir: &str) -> Option<GameWindow> {
        struct Acc {
            game_dir: String,
            found: Vec<(HWND, u32)>,
        }
        unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> windows_sys::core::BOOL {
            // SAFETY: `lp` is the `&mut Acc` passed below, alive for the
            // whole EnumWindows call.
            let acc = unsafe { &mut *(lp as *mut Acc) };
            // SAFETY: read-only queries on a window handle the system gave us.
            unsafe {
                if IsWindowVisible(h) == 0 {
                    return 1;
                }
                let mut pid = 0u32;
                GetWindowThreadProcessId(h, &mut pid);
                if let Some(img) = process_image(pid)
                    && dd_save::steam::is_dd1_image(&img, &acc.game_dir)
                {
                    acc.found.push((h, pid));
                }
            }
            1
        }
        let mut acc = Acc {
            game_dir: game_dir.to_owned(),
            found: Vec::new(),
        };
        // SAFETY: the callback only reads; `acc` outlives the call.
        unsafe {
            EnumWindows(Some(each), &mut acc as *mut Acc as LPARAM);
        }
        let mut pids: Vec<u32> = acc.found.iter().map(|(_, p)| *p).collect();
        pids.dedup();
        if pids.len() != 1 {
            return None;
        }
        // The largest visible window of that process (the game window, not
        // a splash or tool window).
        acc.found
            .iter()
            .filter_map(|&(h, _)| {
                let g = GameWindow(h as isize).geometry()?;
                Some((g.client.width() as i64 * g.client.height() as i64, h))
            })
            .max_by_key(|(area, _)| *area)
            .map(|(_, h)| GameWindow(h as isize))
    }

    /// Image path of the window's process (for re-checks).
    pub fn process_image(self) -> Option<String> {
        let mut pid = 0u32;
        // SAFETY: read-only query.
        unsafe { GetWindowThreadProcessId(self.hwnd(), &mut pid) };
        process_image(pid)
    }

    /// The window class name (read-only; e.g. `SDL_app` for an SDL window).
    /// `None` when it cannot be read.
    pub fn class_name(self) -> Option<String> {
        use windows_sys::Win32::UI::WindowsAndMessaging::GetClassNameW;
        let mut buf = [0u16; 256];
        // SAFETY: the buffer is valid for 256 u16s; the call only reads.
        let n = unsafe { GetClassNameW(self.hwnd(), buf.as_mut_ptr(), buf.len() as i32) };
        (n > 0).then(|| String::from_utf16_lossy(&buf[..n as usize]))
    }

    /// The window's process identity: its id and creation time (unix ms),
    /// so a restarted game or a reused id is never taken for the same
    /// process. `None` when it cannot be read.
    pub fn process_identity(self) -> Option<(u32, u64)> {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::{
            GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        let mut pid = 0u32;
        // SAFETY: read-only queries; the handle is closed below.
        unsafe {
            GetWindowThreadProcessId(self.hwnd(), &mut pid);
            if pid == 0 {
                return None;
            }
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return None;
            }
            let z = FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            };
            let (mut c, mut e, mut k, mut u) = (z, z, z, z);
            let ok = GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u);
            windows_sys::Win32::Foundation::CloseHandle(h);
            if ok == 0 {
                return None;
            }
            let ft = (u64::from(c.dwHighDateTime) << 32) | u64::from(c.dwLowDateTime);
            // 100 ns ticks since 1601 -> unix ms.
            (ft / 10_000)
                .checked_sub(11_644_473_600_000)
                .map(|ms| (pid, ms))
        }
    }

    /// Current geometry, or `None` if the window is gone.
    pub fn geometry(self) -> Option<WindowGeometry> {
        let h = self.hwnd();
        // SAFETY: every call below only reads window state; out-params are
        // valid stack locations of the right type and size.
        unsafe {
            if IsWindow(h) == 0 {
                return None;
            }
            let minimized = IsIconic(h) != 0;
            let mut cr: RECT = std::mem::zeroed();
            if GetClientRect(h, &mut cr) == 0 {
                return None;
            }
            let mut tl = POINT {
                x: cr.left,
                y: cr.top,
            };
            let mut br = POINT {
                x: cr.right,
                y: cr.bottom,
            };
            ClientToScreen(h, &mut tl);
            ClientToScreen(h, &mut br);
            let client = ScreenRect::new(tl.x, tl.y, br.x, br.y);
            // Visible frame without the invisible resize borders (DWM).
            let mut fr: RECT = std::mem::zeroed();
            let frame = if DwmGetWindowAttribute(
                h,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                (&mut fr as *mut RECT).cast::<c_void>(),
                std::mem::size_of::<RECT>() as u32,
            ) >= 0
            {
                rect(fr)
            } else {
                let mut wr: RECT = std::mem::zeroed();
                GetWindowRect(h, &mut wr);
                rect(wr)
            };
            let style = GetWindowLongW(h, GWL_STYLE) as u32;
            let has_caption = style & WS_CAPTION == WS_CAPTION;
            let mon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
            let mut mi: MONITORINFO = std::mem::zeroed();
            mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            let monitor = if GetMonitorInfoW(mon, &mut mi) != 0 {
                rect(mi.rcMonitor)
            } else {
                ScreenRect::default()
            };
            // The monitor's effective DPI: GetDpiForWindow of a
            // DPI-unaware game would always say 96 (review m-1).
            let (mut dx, mut dy) = (0u32, 0u32);
            let dpi = if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) >= 0 && dx > 0 {
                dx
            } else {
                GetDpiForWindow(h)
            };
            let visible = IsWindowVisible(h) != 0;
            let mut cloaked: u32 = 0;
            let cloaked = DwmGetWindowAttribute(
                h,
                DWMWA_CLOAKED as u32,
                (&mut cloaked as *mut u32).cast::<c_void>(),
                std::mem::size_of::<u32>() as u32,
            ) >= 0
                && cloaked != 0;
            let pid = window_pid(h);
            let fg = GetForegroundWindow();
            let foreground_is_game = !fg.is_null() && pid != 0 && window_pid(fg) == pid;
            Some(WindowGeometry {
                client,
                frame,
                monitor,
                dpi,
                has_caption,
                minimized,
                mode: classify(client, monitor, has_caption),
                state: WindowState {
                    minimized,
                    visible,
                    cloaked,
                    foreground_is_game,
                },
            })
        }
    }
}

/// Where the real mouse cursor is relative to the game window (read-only;
/// the cursor is never moved).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorFacts {
    /// Screen position.
    pub screen: (i32, i32),
    /// Position in the window's client coordinates.
    pub client: (i32, i32),
    /// Inside the client rectangle.
    pub in_client: bool,
    /// The window under the cursor belongs to the game's process.
    pub over_game_process: bool,
}

impl CursorFacts {
    /// Over the game by either test.
    pub fn over_game(&self) -> bool {
        self.in_client || self.over_game_process
    }
}

impl GameWindow {
    /// The real cursor relative to this window; `None` when it cannot be
    /// read (callers treat that as "over the game", fail closed).
    pub fn cursor_facts(self) -> Option<CursorFacts> {
        let h = self.hwnd();
        // SAFETY: read-only queries with valid out-params.
        unsafe {
            if IsWindow(h) == 0 {
                return None;
            }
            let mut p: POINT = std::mem::zeroed();
            if GetCursorPos(&mut p) == 0 {
                return None;
            }
            let mut c = p;
            if ScreenToClient(h, &mut c) == 0 {
                return None;
            }
            let mut cr: RECT = std::mem::zeroed();
            if GetClientRect(h, &mut cr) == 0 {
                return None;
            }
            let in_client = c.x >= cr.left && c.x < cr.right && c.y >= cr.top && c.y < cr.bottom;
            let under = WindowFromPoint(p);
            let pid = window_pid(h);
            let over_game_process = !under.is_null() && pid != 0 && window_pid(under) == pid;
            Some(CursorFacts {
                screen: (p.x, p.y),
                client: (c.x, c.y),
                in_client,
                over_game_process,
            })
        }
    }
}

/// Whether the system reports a foreground window at all (it reports none
/// for a moment while windows switch); callers refuse when it does not.
pub fn foreground_window_present() -> bool {
    // SAFETY: read-only query.
    unsafe { !GetForegroundWindow().is_null() }
}

/// Name of the session-local mutex that marks a running F10 listener.
const F10_LISTENER_MUTEX: &str = "Local\\dd-advisor-f10-listener";

/// Held by a process that listens for the user's F10 (dd-advisor's overlay
/// and `dd-bgprobe`), so that two listeners never run at once: one F10 press
/// must not mean two things.
#[derive(Debug)]
pub struct ListenerMark(HANDLE);

impl ListenerMark {
    /// Creates the mark. `None` when another process already holds it or it
    /// cannot be created (callers then run without an F10 listener: fail
    /// closed). Creating and testing for an existing mark is one call, so two
    /// processes starting together cannot both get it.
    pub fn create() -> Option<ListenerMark> {
        use windows_sys::Win32::System::Threading::CreateMutexW;
        const ERROR_ALREADY_EXISTS: u32 = 183;
        let n = wide(F10_LISTENER_MUTEX);
        // SAFETY: NUL-terminated name; the handle is closed in Drop or below.
        unsafe {
            let h = CreateMutexW(null(), 0, n.as_ptr());
            if h.is_null() {
                return None;
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                windows_sys::Win32::Foundation::CloseHandle(h);
                return None;
            }
            Some(ListenerMark(h))
        }
    }
}

impl Drop for ListenerMark {
    fn drop(&mut self) {
        // SAFETY: closes the handle created in `create`.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

/// Geometry of the followed window, all in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowGeometry {
    pub client: ScreenRect,
    pub frame: ScreenRect,
    pub monitor: ScreenRect,
    /// Effective DPI of the window's monitor; 96 = 100 %.
    pub dpi: u32,
    pub has_caption: bool,
    pub minimized: bool,
    pub mode: DisplayMode,
    /// Visibility facts for [`overlay_visibility`].
    pub state: WindowState,
}

/// The primary monitor's rect and effective DPI; `None` if Windows does
/// not say (no guessed default, CLAUDE.md rule 3).
pub fn primary_monitor() -> Option<(ScreenRect, u32)> {
    // SAFETY: read-only queries with valid out-params.
    unsafe {
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(mon, &mut mi) == 0 {
            return None;
        }
        let (mut dx, mut dy) = (0u32, 0u32);
        let dpi = if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) >= 0 && dx > 0 {
            dx
        } else {
            96
        };
        Some((rect(mi.rcMonitor), dpi))
    }
}

/// The primary monitor's rect (`None` if unknown).
pub fn primary_monitor_rect() -> Option<ScreenRect> {
    primary_monitor().map(|(r, _)| r)
}

/// Lowers the calling thread to below-normal priority, so background work
/// (the advisor's precompute) never competes with the game or the overlay.
/// Returns false if Windows refused.
pub fn lower_current_thread_priority() -> bool {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
    };
    // SAFETY: pseudo-handle of the calling thread; no memory is passed.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) != 0 }
}

/// The Windows UI language id (LANGID) of the current user, for choosing
/// the catalog locale. `None` if Windows reports none.
pub fn system_ui_language_id() -> Option<u16> {
    use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
    // SAFETY: no arguments, no memory is passed.
    let id = unsafe { GetUserDefaultUILanguage() };
    (id != 0).then_some(id)
}

/// Reads a system font with Hangul (Malgun Gothic) for the Korean
/// catalog, if present. Read-only; never shipped.
pub fn system_hangul_font() -> Option<Vec<u8>> {
    let windir = std::env::var_os("WINDIR")?;
    std::fs::read(
        std::path::Path::new(&windir)
            .join("Fonts")
            .join("malgun.ttf"),
    )
    .ok()
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        // SAFETY: forwarding the unchanged arguments of this window procedure.
        _ => unsafe { DefWindowProcW(h, msg, w, l) },
    }
}

const CLASS_NAME: &str = "DdAdvisorHudOverlay";

/// Overlay settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverlayOptions {
    /// Hide the overlay from screen captures (`WDA_EXCLUDEFROMCAPTURE`).
    /// **Off by default**: on it, the user's own screenshots, recordings
    /// and streams do not show the HUD (so a verification screenshot looks
    /// like "no overlay"), and topmost + transparent + capture-hidden is
    /// the signature of cheat overlays that anti-cheat heuristics look for
    /// in other games. Our own recognition should capture the game
    /// *window*, which excludes other windows anyway. Requested only on
    /// build 19041+.
    pub exclude_from_capture: bool,
    /// Hide while the followed game is not the foreground window.
    pub hide_when_game_not_foreground: bool,
}

impl Default for OverlayOptions {
    fn default() -> Self {
        OverlayOptions {
            exclude_from_capture: false,
            hide_when_game_not_foreground: true,
        }
    }
}

/// What happened to the capture-exclusion setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureExclusion {
    /// Not requested (default): the HUD appears in screenshots.
    Off,
    /// Requested, but the OS build is older than 19041 or unknown, so it
    /// was not set (it would black out captures instead).
    Unsupported { build: Option<u32> },
    /// Set and read back as `WDA_EXCLUDEFROMCAPTURE`.
    On,
    /// Set, but the read-back affinity was this value (or the call failed).
    Failed { affinity: Option<u32> },
}

/// The overlay window plus its 32-bit DIB.
#[derive(Debug)]
pub struct Overlay {
    hwnd: HWND,
    mem_dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    size: (i32, i32),
    shown: bool,
    capture: CaptureExclusion,
}

impl Overlay {
    /// Creates the (hidden) overlay window.
    pub fn new(opts: &OverlayOptions) -> Result<Self, Win32Error> {
        let class = wide(CLASS_NAME);
        let title = wide("DD-Advisor HUD");
        // SAFETY: the class struct and strings outlive the calls; the window
        // procedure has the required signature. Registering twice fails with
        // ERROR_CLASS_ALREADY_EXISTS, which is fine (CreateWindowExW then
        // reports any real problem).
        unsafe {
            let inst = GetModuleHandleW(null());
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(wndproc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: inst,
                hIcon: null_mut(),
                hCursor: null_mut(),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: class.as_ptr(),
                hIconSm: null_mut(),
            };
            RegisterClassExW(&wc);
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOPMOST
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOOLWINDOW,
                class.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                inst,
                null(),
            );
            if hwnd.is_null() {
                return Err(last_error("CreateWindowExW"));
            }
            let capture = if !opts.exclude_from_capture {
                CaptureExclusion::Off
            } else {
                let build = os_build_number();
                if !capture_exclusion_supported(build) {
                    CaptureExclusion::Unsupported { build }
                } else {
                    SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
                    let mut aff = 0u32;
                    if GetWindowDisplayAffinity(hwnd, &mut aff) == 0 {
                        CaptureExclusion::Failed { affinity: None }
                    } else if aff == WDA_EXCLUDEFROMCAPTURE {
                        CaptureExclusion::On
                    } else {
                        CaptureExclusion::Failed {
                            affinity: Some(aff),
                        }
                    }
                }
            };
            let mem_dc = CreateCompatibleDC(null_mut());
            if mem_dc.is_null() {
                DestroyWindow(hwnd);
                return Err(last_error("CreateCompatibleDC"));
            }
            Ok(Overlay {
                hwnd,
                mem_dc,
                bitmap: null_mut(),
                old: null_mut(),
                bits: null_mut(),
                size: (0, 0),
                shown: false,
                capture,
            })
        }
    }

    fn ensure_dib(&mut self, w: i32, h: i32) -> Result<(), Win32Error> {
        if self.size == (w, h) && !self.bitmap.is_null() {
            return Ok(());
        }
        // SAFETY: the DC is ours; the old bitmap is deselected before it is
        // deleted; `bits` is set by CreateDIBSection to a buffer of
        // w*h*4 bytes owned by the new bitmap.
        unsafe {
            if !self.bitmap.is_null() {
                SelectObject(self.mem_dc, self.old);
                DeleteObject(self.bitmap);
                self.bitmap = null_mut();
            }
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down rows, like the pixmap
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut bits: *mut c_void = null_mut();
            let bmp = CreateDIBSection(self.mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bmp.is_null() || bits.is_null() {
                let e = last_error("CreateDIBSection");
                if !bmp.is_null() {
                    DeleteObject(bmp);
                }
                self.size = (0, 0);
                return Err(e);
            }
            self.old = SelectObject(self.mem_dc, bmp);
            self.bitmap = bmp;
            self.bits = bits.cast::<u8>();
            self.size = (w, h);
        }
        Ok(())
    }

    /// Shows `bgra` (premultiplied BGRA, `at.width() * at.height() * 4`
    /// bytes, top-down) at `at` in screen pixels, topmost, without
    /// activating anything.
    pub fn present(&mut self, bgra: &[u8], at: ScreenRect) -> Result<(), Win32Error> {
        let (w, h) = (at.width(), at.height());
        if w <= 0 || h <= 0 || bgra.len() != w as usize * h as usize * 4 {
            return Err(Win32Error {
                call: "present (bad size)",
                code: 0,
            });
        }
        self.ensure_dib(w, h)?;
        // SAFETY: `bits` points to w*h*4 writable bytes (ensure_dib) and does
        // not overlap `bgra`; all handles are ours and alive.
        unsafe {
            std::ptr::copy_nonoverlapping(bgra.as_ptr(), self.bits, bgra.len());
            let screen = GetDC(null_mut());
            let dst = POINT {
                x: at.left,
                y: at.top,
            };
            let size = SIZE { cx: w, cy: h };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let ok = UpdateLayeredWindow(
                self.hwnd,
                screen,
                &dst,
                &size,
                self.mem_dc,
                &src,
                0,
                &blend,
                ULW_ALPHA,
            );
            ReleaseDC(null_mut(), screen);
            if ok == 0 {
                return Err(last_error("UpdateLayeredWindow"));
            }
            SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                at.left,
                at.top,
                w,
                h,
                SWP_NOACTIVATE,
            );
            if !self.shown {
                ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                self.shown = true;
            }
        }
        Ok(())
    }

    /// What happened to [`OverlayOptions::exclude_from_capture`].
    pub fn capture_exclusion(&self) -> CaptureExclusion {
        self.capture
    }

    /// Re-asserts topmost without moving, sizing or activating (a
    /// fullscreen game may have made itself topmost meanwhile).
    pub fn raise(&self) {
        if self.shown {
            // SAFETY: our own window handle.
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }

    pub fn hide(&mut self) {
        if self.shown {
            // SAFETY: our own window handle.
            unsafe { ShowWindow(self.hwnd, SW_HIDE) };
            self.shown = false;
        }
    }

    /// Handles pending messages of this thread. Returns `false` on `WM_QUIT`.
    pub fn pump(&self) -> bool {
        // SAFETY: standard message loop with a valid MSG out-param.
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                if msg.message == WM_QUIT {
                    return false;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        true
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        // SAFETY: releases only what `new`/`ensure_dib` created.
        unsafe {
            if !self.bitmap.is_null() {
                SelectObject(self.mem_dc, self.old);
                DeleteObject(self.bitmap);
            }
            DeleteDC(self.mem_dc);
            DestroyWindow(self.hwnd);
        }
    }
}

/// Full image path of process `pid` (`PROCESS_QUERY_LIMITED_INFORMATION`
/// only).
fn process_image(pid: u32) -> Option<String> {
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    // SAFETY: the handle is closed below; the buffer holds `len` u16s.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len);
        windows_sys::Win32::Foundation::CloseHandle(h);
        (ok != 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Captures the client area of `w` itself with `PrintWindow(PW_CLIENTONLY |
/// PW_RENDERFULLCONTENT)`: the window's own content, not what covers it on
/// screen (toasts, other windows, our overlay). BGRA rows top to bottom.
/// Not passive: the system asks the target window to render into our
/// bitmap, so this can block while the target is busy or hung; call it off
/// the UI thread with a timeout (dd-app's `CaptureWorker`).
/// Returns an error when the call fails or the frame is uniformly black
/// (some renderers do not support it); the caller then falls back to
/// [`capture_screen_rect`] only if nothing covers the window
/// ([`window_is_unobstructed`]).
pub fn capture_window_client(
    w: GameWindow,
    width: i32,
    height: i32,
) -> Result<Vec<u8>, Win32Error> {
    use windows_sys::Win32::Storage::Xps::{PW_CLIENTONLY, PrintWindow};
    use windows_sys::Win32::UI::WindowsAndMessaging::PW_RENDERFULLCONTENT;
    if width <= 0 || height <= 0 || width > 16384 || height > 16384 {
        return Err(Win32Error {
            call: "capture_window_client(size)",
            code: 0,
        });
    }
    // SAFETY: as in `capture_screen_rect`; PrintWindow only draws into our
    // memory DC.
    unsafe {
        let screen = GetDC(null_mut());
        if screen.is_null() {
            return Err(last_error("GetDC"));
        }
        let mem = CreateCompatibleDC(screen);
        ReleaseDC(null_mut(), screen);
        if mem.is_null() {
            return Err(last_error("CreateCompatibleDC"));
        }
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let mut bits: *mut c_void = null_mut();
        let bmp = CreateDIBSection(mem, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bmp.is_null() || bits.is_null() {
            let e = last_error("CreateDIBSection");
            if !bmp.is_null() {
                DeleteObject(bmp);
            }
            DeleteDC(mem);
            return Err(e);
        }
        let old = SelectObject(mem, bmp);
        let ok = PrintWindow(w.hwnd(), mem, PW_CLIENTONLY | PW_RENDERFULLCONTENT);
        let n = (width as usize) * (height as usize) * 4;
        let result = if ok == 0 {
            Err(last_error("PrintWindow"))
        } else {
            let px = std::slice::from_raw_parts(bits.cast::<u8>(), n).to_vec();
            if px
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[0] == 0 && p[1] == 0 && p[2] == 0)
            {
                Err(Win32Error {
                    call: "PrintWindow(black frame)",
                    code: 0,
                })
            } else {
                Ok(px)
            }
        };
        SelectObject(mem, old);
        DeleteObject(bmp);
        DeleteDC(mem);
        result
    }
}

/// Whether no visible top-level window of another process is above `w` in
/// z-order and overlaps `client` (our own windows, like the overlay, are
/// ignored). Fallback gate for [`capture_screen_rect`].
pub fn window_is_unobstructed(w: GameWindow, client: ScreenRect) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GW_HWNDPREV, GetWindow};
    let me = std::process::id();
    // SAFETY: read-only window queries.
    unsafe {
        let mut h = GetWindow(w.hwnd(), GW_HWNDPREV);
        let mut guard = 0;
        while !h.is_null() && guard < 4096 {
            guard += 1;
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, &mut pid);
            if pid != me && IsWindowVisible(h) != 0 && IsIconic(h) == 0 {
                let mut r: RECT = std::mem::zeroed();
                if GetWindowRect(h, &mut r) != 0
                    && r.left < client.right
                    && r.right > client.left
                    && r.top < client.bottom
                    && r.bottom > client.top
                {
                    return false;
                }
            }
            h = GetWindow(h, GW_HWNDPREV);
        }
    }
    true
}

/// Copies the screen pixels of `r` (read-only; a plain `BitBlt` from the
/// screen DC, nothing is sent to any window). Returns BGRA rows top to
/// bottom, `width * height * 4` bytes. What is on screen is what is read:
/// callers check that the game is in front first. Layered windows on top
/// (our own overlay) may be included; the screen reader's probes avoid the
/// HUD's drawing positions (design 5.3).
pub fn capture_screen_rect(r: ScreenRect) -> Result<Vec<u8>, Win32Error> {
    let (w, h) = (r.width(), r.height());
    if w <= 0 || h <= 0 || w > 16384 || h > 16384 {
        return Err(Win32Error {
            call: "capture_screen_rect(size)",
            code: 0,
        });
    }
    // SAFETY: every handle is created and released here; the DIB's bits
    // buffer (w*h*4 bytes, owned by the bitmap) is copied out before the
    // bitmap is deleted.
    unsafe {
        let screen = GetDC(null_mut());
        if screen.is_null() {
            return Err(last_error("GetDC"));
        }
        let mem = CreateCompatibleDC(screen);
        if mem.is_null() {
            let e = last_error("CreateCompatibleDC");
            ReleaseDC(null_mut(), screen);
            return Err(e);
        }
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let mut bits: *mut c_void = null_mut();
        let bmp = CreateDIBSection(mem, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bmp.is_null() || bits.is_null() {
            let e = last_error("CreateDIBSection");
            if !bmp.is_null() {
                DeleteObject(bmp);
            }
            DeleteDC(mem);
            ReleaseDC(null_mut(), screen);
            return Err(e);
        }
        let old = SelectObject(mem, bmp);
        let ok = BitBlt(mem, 0, 0, w, h, screen, r.left, r.top, SRCCOPY);
        let result = if ok == 0 {
            Err(last_error("BitBlt"))
        } else {
            let n = (w as usize) * (h as usize) * 4;
            Ok(std::slice::from_raw_parts(bits.cast::<u8>(), n).to_vec())
        };
        SelectObject(mem, old);
        DeleteObject(bmp);
        DeleteDC(mem);
        ReleaseDC(null_mut(), screen);
        result
    }
}

/// What the overlay sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// The whole primary monitor.
    PrimaryMonitor,
    /// A window's client area, followed as it moves/resizes.
    Window(GameWindow),
}

/// What [`run_for`] saw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunReport {
    /// Last geometry of the followed window (`None` for the primary monitor
    /// or if it was never found).
    pub last_geom: Option<WindowGeometry>,
    pub capture: CaptureExclusion,
    /// The thread was per-monitor DPI aware (v2) while running.
    pub per_monitor_dpi_aware: bool,
    /// Polls during which the overlay was hidden because another app was
    /// in front, and the last hide reason seen.
    pub background_polls: u32,
    pub last_hide: Option<HideReason>,
    /// Present calls that failed (the overlay hides and retries).
    pub present_errors: u32,
}

/// Consecutive present failures (about 5 s of polls) after which
/// [`run_for`] gives up.
const MAX_PRESENT_ERRORS: u32 = 50;

/// Shows the overlay for `duration`, following `target`. `render(w, h,
/// dpi)` returns premultiplied BGRA for a `w` x `h` overlay on a monitor
/// with that effective DPI (96 = 100 %); it is called only when the size or
/// the DPI changes (low refresh: geometry is polled every 100 ms, so an
/// idle HUD costs almost nothing). An empty or wrong-sized result hides
/// the overlay for that poll.
///
/// Enables per-monitor DPI awareness (v2) for the process first, if no one
/// did, so rects are physical pixels.
pub fn run_for(
    duration: Duration,
    target: Target,
    opts: &OverlayOptions,
    render: impl FnMut(u32, u32, u32) -> Vec<u8>,
) -> Result<RunReport, Win32Error> {
    let start = Instant::now();
    run_until(
        target,
        opts,
        || (start.elapsed() < duration).then_some(false),
        render,
    )
}

/// Like [`run_for`], but driven by `tick`, called once per poll (every
/// 100 ms) before the geometry check: `None` stops, `Some(true)` asks for a
/// re-render at the current size (the content changed, e.g. new advice),
/// `Some(false)` keeps the current frame. Used by the live advisor, whose
/// HUD changes with every save write. An empty frame from `render` hides
/// the overlay without counting as a present error.
pub fn run_until(
    target: Target,
    opts: &OverlayOptions,
    mut tick: impl FnMut() -> Option<bool>,
    mut render: impl FnMut(u32, u32, u32) -> Vec<u8>,
) -> Result<RunReport, Win32Error> {
    enable_per_monitor_dpi_awareness();
    let mut ov = Overlay::new(opts)?;
    let mut report = RunReport {
        last_geom: None,
        capture: ov.capture_exclusion(),
        per_monitor_dpi_aware: per_monitor_dpi_aware(),
        background_polls: 0,
        last_hide: None,
        present_errors: 0,
    };
    let mut last_rect: Option<ScreenRect> = None;
    let mut last_key = (0u32, 0u32, 0u32);
    let mut frame = Vec::new();
    let mut was_front = false;
    let mut errors_in_row = 0u32;
    let mut last_raise = Instant::now();
    loop {
        if !ov.pump() {
            break;
        }
        match tick() {
            None => break,
            Some(true) => {
                // Force a re-render and re-present at the next placement.
                last_key = (0, 0, 0);
            }
            Some(false) => {}
        }
        let placed = match target {
            Target::PrimaryMonitor => primary_monitor().ok_or(HideReason::Gone),
            Target::Window(gw) => {
                let g = gw.geometry();
                report.last_geom = g.or(report.last_geom);
                overlay_visibility(g.map(|g| g.state), opts.hide_when_game_not_foreground).and_then(
                    |()| {
                        let g = g.ok_or(HideReason::Gone)?;
                        let r =
                            crate::display::overlay_rect(g.client).ok_or(HideReason::Minimized)?;
                        Ok((r, g.dpi))
                    },
                )
            }
        };
        match placed {
            Ok((r, dpi)) => {
                let key = (r.width() as u32, r.height() as u32, dpi);
                if key != last_key {
                    frame = render(key.0, key.1, key.2);
                    last_key = key;
                    last_rect = None;
                }
                if frame.is_empty() {
                    // Nothing to show (e.g. the advisor has no advice):
                    // hidden on purpose, not a present failure.
                    // (A re-render resets last_rect just above, so the
                    // hide must not depend on it: play-test 2026-12-12,
                    // the panel stayed over the victory window.)
                    ov.hide();
                    last_rect = None;
                } else if Some(r) != last_rect {
                    match ov.present(&frame, r) {
                        Ok(()) => {
                            last_rect = Some(r);
                            errors_in_row = 0;
                        }
                        Err(e) => {
                            // Transient (display change, lock screen, low
                            // memory, empty frame): hide and retry.
                            ov.hide();
                            last_rect = None;
                            report.present_errors += 1;
                            errors_in_row += 1;
                            if errors_in_row >= MAX_PRESENT_ERRORS {
                                return Err(e);
                            }
                        }
                    }
                } else if !was_front || last_raise.elapsed() >= Duration::from_secs(1) {
                    // Re-assert topmost (no move, no activation) when the
                    // game comes back and once a second, so another topmost
                    // window cannot bury the HUD.
                    ov.raise();
                    last_raise = Instant::now();
                }
                was_front = true;
            }
            Err(why) => {
                if why == HideReason::NotForeground {
                    report.background_polls += 1;
                }
                report.last_hide = Some(why);
                ov.hide();
                last_rect = None;
                was_front = false;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(report)
}
