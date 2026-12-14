//! The input backend: absolute mouse move and left button down/up through
//! `SendInput`, every event tagged with `OUR_EXTRA_INFO_TAG` so the
//! gesture hook never mistakes it for the user's. Mouse only: keyboard
//! events and the other buttons are refused. This is the only file allowed
//! to name `SendInput` (CI guard).

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, SendInput,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

use dd_ui::control::{InputBackend, InputEvent, MouseButton, OUR_EXTRA_INFO_TAG, SendToken};

use crate::geometry::{ScreenRect, normalize_absolute};

/// The virtual desktop in physical pixels (needs a per-monitor-aware
/// process; the host checks that before any click).
pub(super) fn virtual_screen() -> Option<ScreenRect> {
    // SAFETY: plain metric queries, no pointers.
    let (l, t, w, h) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    (w > 0 && h > 0).then_some(ScreenRect {
        left: l,
        top: t,
        width: w as u32,
        height: h as u32,
    })
}

fn mouse(dx: i32, dy: i32, flags: u32) -> Result<(), String> {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: OUR_EXTRA_INFO_TAG,
            },
        },
    };
    // SAFETY: one fully initialised INPUT and its exact size.
    let sent = unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) };
    if sent == 1 {
        Ok(())
    } else {
        Err("SendInput did not accept the event (blocked by UIPI or another desktop?)".into())
    }
}

/// `SendInput` mouse backend; install with
/// `SafetyRoot::install_with_backend`.
#[derive(Debug, Clone, Copy)]
pub(super) struct SendInputBackend(());

impl SendInputBackend {
    /// Only `win::install` builds one, and hands it to the safety root.
    pub(super) fn new() -> Self {
        SendInputBackend(())
    }
}

impl InputBackend for SendInputBackend {
    fn send(&self, _token: &SendToken, ev: InputEvent) -> Result<(), String> {
        match ev {
            InputEvent::MoveTo { x, y } => {
                let vs = virtual_screen().ok_or("no virtual screen")?;
                let (nx, ny) = normalize_absolute(x, y, vs).ok_or("point outside the desktop")?;
                mouse(
                    nx,
                    ny,
                    MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                )
            }
            InputEvent::ButtonDown(MouseButton::Left) => mouse(0, 0, MOUSEEVENTF_LEFTDOWN),
            InputEvent::ButtonUp(MouseButton::Left) => mouse(0, 0, MOUSEEVENTF_LEFTUP),
            InputEvent::ButtonDown(_) | InputEvent::ButtonUp(_) => {
                Err("only the left button is implemented".into())
            }
            InputEvent::KeyDown(_) | InputEvent::KeyUp(_) => {
                Err("keyboard input is not implemented".into())
            }
        }
    }
}
