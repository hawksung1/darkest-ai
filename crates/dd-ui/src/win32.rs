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
//! - no input injection, hooks, hotkeys or cursor changes in this module;
//! - not in the taskbar or Alt+Tab (`WS_EX_TOOLWINDOW`);
//! - asks to be excluded from screen capture (`WDA_EXCLUDEFROMCAPTURE`,
//!   Windows 10 2004+; failure is ignored).
//!
//! Unverified on real hardware (no Windows build in the sandbox): runs only
//! in CI `windows-latest` (compile) and on the user's PC (behaviour).

use std::ffi::c_void;
use std::fmt;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, ClientToScreen,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC,
    GetMonitorInfoW, HBITMAP, HDC, HGDIOBJ, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
    MONITORINFO, MonitorFromPoint, MonitorFromWindow, ReleaseDC, SelectObject,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW, GWL_STYLE,
    GetClientRect, GetWindowLongW, GetWindowRect, HTTRANSPARENT, HWND_TOPMOST, IsIconic, IsWindow,
    MA_NOACTIVATE, MSG, PM_REMOVE, PeekMessageW, RegisterClassExW, SW_HIDE, SW_SHOWNOACTIVATE,
    SWP_NOACTIVATE, SetWindowDisplayAffinity, SetWindowPos, ShowWindow, TranslateMessage,
    ULW_ALPHA, UpdateLayeredWindow, WDA_EXCLUDEFROMCAPTURE, WM_MOUSEACTIVATE, WM_NCHITTEST,
    WM_QUIT, WNDCLASSEXW, WS_CAPTION, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::display::{DisplayMode, ScreenRect, classify};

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
            let dpi = GetDpiForWindow(h);
            Some(WindowGeometry {
                client,
                frame,
                monitor,
                dpi,
                has_caption,
                minimized,
                mode: classify(client, monitor, has_caption),
            })
        }
    }
}

/// Geometry of the followed window, all in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowGeometry {
    pub client: ScreenRect,
    pub frame: ScreenRect,
    pub monitor: ScreenRect,
    /// 96 = 100 %.
    pub dpi: u32,
    pub has_caption: bool,
    pub minimized: bool,
    pub mode: DisplayMode,
}

/// The primary monitor's rect.
pub fn primary_monitor_rect() -> ScreenRect {
    // SAFETY: read-only queries with valid out-params.
    unsafe {
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(mon, &mut mi) != 0 {
            rect(mi.rcMonitor)
        } else {
            ScreenRect::new(0, 0, 1920, 1080)
        }
    }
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
}

impl Overlay {
    /// Creates the (hidden) overlay window.
    pub fn new() -> Result<Self, Win32Error> {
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
            // Best effort: keep the HUD out of screen captures (ours and others').
            SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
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
                return Err(last_error("CreateDIBSection"));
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

/// What the overlay sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// The whole primary monitor.
    PrimaryMonitor,
    /// A window's client area, followed as it moves/resizes.
    Window(GameWindow),
}

/// Shows the overlay for `duration`, following `target`. `render(w, h)`
/// returns premultiplied BGRA for a `w` x `h` overlay; it is called only
/// when the size changes (low refresh: geometry is polled every 100 ms, so
/// an idle HUD costs almost nothing). Returns the last geometry seen.
pub fn run_for(
    duration: Duration,
    target: Target,
    mut render: impl FnMut(u32, u32) -> Vec<u8>,
) -> Result<Option<WindowGeometry>, Win32Error> {
    let mut ov = Overlay::new()?;
    let start = Instant::now();
    let mut last_rect: Option<ScreenRect> = None;
    let mut last_size = (0u32, 0u32);
    let mut frame = Vec::new();
    let mut last_geom = None;
    while start.elapsed() < duration {
        if !ov.pump() {
            break;
        }
        let rect = match target {
            Target::PrimaryMonitor => Some(primary_monitor_rect()),
            Target::Window(gw) => {
                let g = gw.geometry();
                last_geom = g.or(last_geom);
                g.filter(|g| !g.minimized)
                    .and_then(|g| crate::display::overlay_rect(g.client))
            }
        };
        match rect {
            Some(r) if Some(r) != last_rect => {
                let size = (r.width() as u32, r.height() as u32);
                if size != last_size {
                    frame = render(size.0, size.1);
                    last_size = size;
                }
                ov.present(&frame, r)?;
                last_rect = Some(r);
            }
            Some(_) => {}
            None => {
                ov.hide();
                last_rect = None;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(last_geom)
}
