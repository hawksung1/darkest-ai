//! The ONE place that hands a window message to the OS (design
//! `docs/design/background-input.md`; investor decision pending, see the
//! "proposed decision" in that document; CI allows the API name only in this
//! file).
//!
//! It implements [`crate::bgmsg::Poster`] for the diagnostic `dd-advisor
//! bg-probe`. It cannot be used without a [`crate::bgmsg::BgPermit`] (which
//! needs a hardware F10 press) because the only caller is
//! [`crate::bgmsg::send`]; the message number comes from
//! [`crate::bgmsg::ProbeMessage`], which has three mouse values and nothing
//! else (a unit test pins this, and CI checks that this file passes the
//! caller's `msg` argument and names no key, character or activation message).
//!
//! Right before the call it re-checks that the handle still is a window of the
//! process the permit was made for (a closed game's handle value can be
//! reused by another program).

use windows_sys::Win32::Foundation::{GetLastError, HWND};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowThreadProcessId, IsWindow, PostMessageW,
};

use crate::bgmsg::{BgWindow, PostError, Poster};

/// Error code reported when the handle is gone or belongs to another process.
pub const ERR_WINDOW_CHANGED: u32 = 0xFFFF_0001;

/// Hands messages to the OS (`Ok` = queued, not "handled").
#[derive(Debug, Default)]
pub struct Win32Poster;

impl Poster for Win32Poster {
    fn post(
        &mut self,
        window: &BgWindow,
        msg: u32,
        wparam: usize,
        lparam: isize,
    ) -> Result<(), PostError> {
        let h = window.hwnd as HWND;
        // SAFETY: read-only window queries on a handle value; a stale value
        // only makes the calls fail. The queued message carries no pointers.
        unsafe {
            if IsWindow(h) == 0 {
                return Err(PostError {
                    code: ERR_WINDOW_CHANGED,
                });
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, &mut pid);
            if pid != window.pid {
                return Err(PostError {
                    code: ERR_WINDOW_CHANGED,
                });
            }
            if PostMessageW(h, msg, wparam, lparam) == 0 {
                return Err(PostError {
                    code: GetLastError(),
                });
            }
        }
        Ok(())
    }
}
