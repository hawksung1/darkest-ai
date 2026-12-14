//! Window and user-activity facts from the OS, read fresh at every call.

use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::HiDpi::{
    AreDpiAwarenessContextsEqual, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    GetThreadDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GetAncestor, GetClientRect, GetCursorPos, GetForegroundWindow,
    GetWindowThreadProcessId, IsIconic, WindowFromPoint,
};

use super::input::virtual_screen;
use crate::geometry::ClientGeometry;
use crate::host::{Host, WindowFacts, image_matches};

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: a handle we opened and own.
            unsafe { CloseHandle(self.0) };
        }
    }
}

fn open(pid: u32) -> Option<Handle> {
    // SAFETY: plain open with query-limited rights.
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    (!h.is_null()).then_some(Handle(h))
}

fn image_path(p: &Handle) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: buffer and its length in characters.
    let ok =
        unsafe { QueryFullProcessImageNameW(p.0, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) };
    (ok != 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
}

fn start_key(p: &Handle) -> Option<u64> {
    let z = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut c, mut e, mut k, mut u) = (z, z, z, z);
    // SAFETY: valid handle and four out pointers.
    let ok = unsafe { GetProcessTimes(p.0, &mut c, &mut e, &mut k, &mut u) };
    (ok != 0).then(|| (u64::from(c.dwHighDateTime) << 32) | u64::from(c.dwLowDateTime))
}

/// The live OS host. Stateless; every call asks Windows again.
#[derive(Debug, Default, Clone, Copy)]
pub struct WinHost;

impl Host for WinHost {
    fn window(&self) -> Result<WindowFacts, String> {
        // SAFETY: no arguments.
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.is_null() {
            return Err("no foreground window".into());
        }
        let mut pid = 0u32;
        // SAFETY: valid out pointer.
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid == 0 {
            return Err("no owner process".into());
        }
        let proc = open(pid).ok_or("cannot open the foreground process")?;
        let image_ok = image_path(&proc).is_some_and(|p| image_matches(&p));
        let start = start_key(&proc).ok_or("cannot read the process start time")?;
        // SAFETY: plain window query.
        let minimized = unsafe { IsIconic(hwnd) } != 0;
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: valid out pointer.
        if unsafe { GetClientRect(hwnd, &mut rc) } == 0 {
            return Err("GetClientRect failed".into());
        }
        let mut origin = POINT { x: 0, y: 0 };
        // SAFETY: valid out pointer.
        if unsafe { ClientToScreen(hwnd, &mut origin) } == 0 {
            return Err("ClientToScreen failed".into());
        }
        // SAFETY: no pointers.
        let aware = unsafe {
            AreDpiAwarenessContextsEqual(
                GetThreadDpiAwarenessContext(),
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            )
        } != 0;
        Ok(WindowFacts {
            pid,
            start_key: start,
            image_ok,
            foreground: true,
            minimized,
            per_monitor_aware: aware,
            geometry: ClientGeometry {
                origin: (origin.x, origin.y),
                width: (rc.right - rc.left).max(0) as u32,
                height: (rc.bottom - rc.top).max(0) as u32,
            },
            virtual_screen: virtual_screen().ok_or("no virtual screen")?,
        })
    }

    fn user_idle(&self) -> Option<Duration> {
        let mut li = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        // SAFETY: cbSize is set, valid out pointer.
        if unsafe { GetLastInputInfo(&mut li) } == 0 {
            return None;
        }
        // SAFETY: no arguments. Both values are tick counts that wrap
        // together, so the wrapping difference is the idle time.
        let now = unsafe { GetTickCount() };
        Some(Duration::from_millis(u64::from(
            now.wrapping_sub(li.dwTime),
        )))
    }

    fn pid_at(&self, x: i32, y: i32) -> Option<u32> {
        // SAFETY: plain window queries.
        let hwnd = unsafe { WindowFromPoint(POINT { x, y }) };
        if hwnd.is_null() {
            return None;
        }
        // SAFETY: as above.
        let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
        let w = if root.is_null() { hwnd } else { root };
        let mut pid = 0u32;
        // SAFETY: valid out pointer.
        unsafe { GetWindowThreadProcessId(w, &mut pid) };
        (pid != 0).then_some(pid)
    }

    fn cursor_pos(&self) -> Option<(i32, i32)> {
        let mut p = POINT { x: 0, y: 0 };
        // SAFETY: valid out pointer.
        (unsafe { GetCursorPos(&mut p) } != 0).then_some((p.x, p.y))
    }
}
