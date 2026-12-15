//! The ONE place that hands a window message to the OS (design
//! `docs/design/background-input.md`; the investor decision is pending, see
//! the proposed decision in that document; CI allows the API name only in
//! this file).
//!
//! Sealing (security review B1):
//! * the poster type is private to this file and has a private field, so no
//!   other module can build one; the poster trait is crate-private and
//!   sealed;
//! * the poster receives a [`ProbeMessage`] (three mouse values) and works out
//!   the message number and flags itself, so no caller can pass a number;
//! * the only public entry is [`send_with_permit`], which needs a
//!   [`BgPermit`] (made from a hardware F10 press and consumed by the call),
//!   installs a console control handler for the whole script (Ctrl+C,
//!   Ctrl+Break, and a closing console stop the script and still release a
//!   pressed button, review B2), and checks the caller's witness before every
//!   message.
//!
//! Right before the call the poster re-checks that the handle still is a
//! window of the process the permit was made for (a closed game's handle
//! value can be reused by another program).

use windows_sys::Win32::Foundation::{GetLastError, HWND};
use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowThreadProcessId, IsWindow, PostMessageW,
};
use windows_sys::core::BOOL;

use crate::bgmsg::{
    BgPermit, BgWindow, CTRL_CLOSE_WAIT, CtrlEvent, CtrlStop, PostError, Poster, ProbeMessage,
    SendError, SendReport, StopGuarded, Witness, console_refusal, sealed,
};

/// Error code reported when the handle is gone or belongs to another process.
pub const ERR_WINDOW_CHANGED: u32 = 0xFFFF_0001;

/// The console handler's shared state (one script at a time).
static CTRL: CtrlStop = CtrlStop::new();

/// Hands messages to the OS (`Ok` = queued, not "handled"). Private field:
/// only this file can make one.
struct Win32Poster(());

impl sealed::Sealed for Win32Poster {}

impl Poster for Win32Poster {
    fn post(&mut self, window: &BgWindow, m: ProbeMessage, lparam: isize) -> Result<(), PostError> {
        let h: HWND = std::ptr::without_provenance_mut(window.hwnd.cast_unsigned());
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
            if PostMessageW(h, m.code(), m.wparam(), lparam) == 0 {
                return Err(PostError {
                    code: GetLastError(),
                });
            }
        }
        Ok(())
    }
}

/// The console control handler (runs on a system thread).
unsafe extern "system" fn ctrl_handler(code: u32) -> BOOL {
    BOOL::from(CTRL.on_event(CtrlEvent::from_code(code), CTRL_CLOSE_WAIT))
}

/// Installs the handler for the length of one script.
struct CtrlGuard {
    installed: bool,
}

impl CtrlGuard {
    fn install() -> Self {
        CTRL.begin();
        // SAFETY: registers a handler function that lives for the whole
        // process; removed again in `Drop`.
        let installed = unsafe { SetConsoleCtrlHandler(Some(ctrl_handler), 1) } != 0;
        CtrlGuard { installed }
    }
}

impl Drop for CtrlGuard {
    fn drop(&mut self) {
        // Release a waiting close/logoff handler first, then remove ours.
        CTRL.finish();
        if self.installed {
            // SAFETY: removes the handler registered in `install`.
            unsafe { SetConsoleCtrlHandler(Some(ctrl_handler), 0) };
        }
    }
}

/// Sends the permit's script (one hover, or one click) to its window. The
/// permit is consumed. Ctrl+C, Ctrl+Break and closing the console end the
/// script at the next message boundary; a pressed button is always released.
/// Without a console control handler nothing is sent.
pub fn send_with_permit(
    permit: BgPermit,
    witness: &mut impl Witness,
) -> Result<SendReport, SendError> {
    let guard = CtrlGuard::install();
    if let Some(why) = console_refusal(guard.installed) {
        return Err(SendError::Refused {
            at: 0,
            why,
            posted: Vec::new(),
        });
    }
    let mut guarded = StopGuarded {
        inner: witness,
        stop: &CTRL,
    };
    // The guard outlives the send: handler installed, send, handler removed.
    let result = crate::bgmsg::send(permit, &mut Win32Poster(()), &mut guarded);
    drop(guard);
    result
}
