//! The hardware-gesture path (review B-4). A [`UserGesture`] can only come
//! out of the [`GestureFilter`], and the filter only takes [`RawKeyEvent`]s,
//! which only this crate builds: on Windows from the `WH_KEYBOARD_LL` hook
//! (`crate::win32::safety`), in unit tests from a test helper. Code in other
//! crates therefore cannot fabricate a confirmation.
//!
//! What Windows allows [confirmed from the Win32 docs; behaviour on the
//! user's PC unverified, E6]:
//! - `KBDLLHOOKSTRUCT.flags` has `LLKHF_INJECTED` for any event from
//!   user-mode input injection (the Win32 injection calls), and `LLKHF_LOWER_IL_INJECTED` when the
//!   injector runs at a lower integrity level. Hardware events have
//!   neither. `dwExtraInfo` carries a value the injector chose; our own
//!   future injector tags with [`OUR_EXTRA_INFO_TAG`].
//! - `RegisterHotKey` fires for injected keystrokes too, so it is used only
//!   for the emergency stop (where an injected press stopping us is the
//!   safe direction), never for Confirm.
//! - A driver-level injector (or another program with a kernel driver) can
//!   produce events without these flags; user mode cannot tell them apart.
//!   Raw Input (`WM_INPUT`) gives the device handle (`hDevice` is 0 for
//!   injected events), which is a second signal the hook service may add;
//!   it does not defeat a driver either. This is the residual risk.
//! - The hook is meant to be installed only while DD1 is in front; the
//!   filter checks DD1's foreground state live at every Confirm press as
//!   well, so a press in another app never confirms anything.

// Without the Win32 hook (non-Windows builds) nothing feeds the filter.
#![cfg_attr(not(any(windows, test, feature = "win32-typecheck")), allow(dead_code))]

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::hotkeys::{Chord, DEFAULT_HOTKEYS, HotkeyAction};

use super::env::Env;
use super::stop::EmergencyStop;

/// A gesture older than this when it is used counts as stale.
pub const GESTURE_MAX_AGE: Duration = Duration::from_secs(1);

/// `dwExtraInfo` value a future injector of ours must put on every event,
/// so the hook can ignore our own input even if the injected flag were
/// missing ("DDAD").
pub const OUR_EXTRA_INFO_TAG: usize = 0x4444_4144;

/// Shared between the filter (writer) and the reset capability (reader).
#[derive(Debug, Default)]
pub(crate) struct GestureShared {
    pub(crate) stop_key_down: AtomicBool,
    next_serial: AtomicU64,
}

/// One key event as the low-level hook saw it. Crate-internal: only the
/// Win32 hook procedure (and unit tests) build these.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RawKeyEvent {
    pub(crate) vk: u16,
    pub(crate) down: bool,
    /// `LLKHF_INJECTED` or `LLKHF_LOWER_IL_INJECTED` was set.
    pub(crate) injected: bool,
    pub(crate) extra_info: usize,
    /// When the OS saw the event (`KBDLLHOOKSTRUCT.time` mapped to
    /// `Instant`), not when we processed it.
    pub(crate) at: Instant,
}

/// What a gesture means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GestureKind {
    /// The Confirm chord pressed on a hardware keyboard while DD1 was in
    /// front.
    Confirm,
}

/// One hardware gesture of the user. Not clonable, no public constructor;
/// consumed by the gate or the reset dialog, each serial at most once.
///
/// ```compile_fail
/// let _ = dd_ui::control::UserGesture { kind: dd_ui::control::GestureKind::Confirm, at: std::time::Instant::now(), serial: 1 };
/// ```
#[derive(Debug)]
pub struct UserGesture {
    kind: GestureKind,
    at: Instant,
    serial: u64,
}

impl UserGesture {
    pub fn kind(&self) -> GestureKind {
        self.kind
    }

    /// When the OS saw the key press.
    pub fn at(&self) -> Instant {
        self.at
    }

    pub(crate) fn serial(&self) -> u64 {
        self.serial
    }
}

const VK_SHIFT: u16 = 0x10;
const VK_CONTROL: u16 = 0x11;
const VK_MENU: u16 = 0x12;
const VK_LSHIFT: u16 = 0xA0;
const VK_RSHIFT: u16 = 0xA1;
const VK_LCONTROL: u16 = 0xA2;
const VK_RCONTROL: u16 = 0xA3;
const VK_LMENU: u16 = 0xA4;
const VK_RMENU: u16 = 0xA5;

/// Whether a key code can matter to any filter of this crate: the modifiers
/// and every key of the hotkey table (F7-F11, the stop keys Pause, Break and
/// Backspace). The low-level hook procedure drops every other key code before
/// anything is queued (review D-081 A1/A2: no typed text leaves the hook).
pub(crate) fn is_relevant_vk(vk: u16) -> bool {
    matches!(
        vk,
        VK_SHIFT
            | VK_CONTROL
            | VK_MENU
            | VK_LSHIFT
            | VK_RSHIFT
            | VK_LCONTROL
            | VK_RCONTROL
            | VK_LMENU
            | VK_RMENU
    ) || DEFAULT_HOTKEYS.iter().any(|(_, c)| c.vk == vk)
}

/// Modifier keys currently down, left and right separately (the generic
/// codes count as left), so releasing one Ctrl keeps the other one down.
#[derive(Debug, Default, Clone)]
pub(super) struct Mods(BTreeSet<u16>);

impl Mods {
    /// Records a modifier event; `false` if `vk` is not a modifier.
    pub(super) fn update(&mut self, vk: u16, down: bool) -> bool {
        let key = match vk {
            VK_SHIFT => VK_LSHIFT,
            VK_CONTROL => VK_LCONTROL,
            VK_MENU => VK_LMENU,
            VK_LSHIFT | VK_RSHIFT | VK_LCONTROL | VK_RCONTROL | VK_LMENU | VK_RMENU => vk,
            _ => return false,
        };
        if down {
            self.0.insert(key);
        } else {
            self.0.remove(&key);
        }
        true
    }

    fn ctrl(&self) -> bool {
        self.0.contains(&VK_LCONTROL) || self.0.contains(&VK_RCONTROL)
    }
    fn shift(&self) -> bool {
        self.0.contains(&VK_LSHIFT) || self.0.contains(&VK_RSHIFT)
    }
    fn alt(&self) -> bool {
        self.0.contains(&VK_LMENU) || self.0.contains(&VK_RMENU)
    }

    pub(super) fn exactly(&self, c: &Chord) -> bool {
        self.ctrl() == c.ctrl && self.shift() == c.shift && self.alt() == c.alt
    }

    pub(super) fn at_least(&self, c: &Chord) -> bool {
        (!c.ctrl || self.ctrl()) && (!c.shift || self.shift()) && (!c.alt || self.alt())
    }
}

/// Turns raw key events from the low-level hook into gestures, and
/// triggers the stop on any stop chord. Owned by the hook thread; not
/// clonable.
pub struct GestureFilter {
    stop: EmergencyStop,
    shared: Arc<GestureShared>,
    env: Arc<Env>,
    /// Modifiers from hardware events only (for Confirm).
    hw_mods: Mods,
    /// Modifiers from any source (for the stop: injected presses may stop).
    any_mods: Mods,
    confirm_down: bool,
    stop_keys_down: BTreeSet<u16>,
}

impl std::fmt::Debug for GestureFilter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GestureFilter").finish_non_exhaustive()
    }
}

fn confirm_chord() -> Chord {
    DEFAULT_HOTKEYS
        .iter()
        .find(|(a, _)| *a == HotkeyAction::Confirm)
        .map(|(_, c)| *c)
        .expect("a Confirm chord is defined")
}

impl GestureFilter {
    pub(crate) fn new(stop: EmergencyStop, shared: Arc<GestureShared>, env: Arc<Env>) -> Self {
        GestureFilter {
            stop,
            shared,
            env,
            hw_mods: Mods::default(),
            any_mods: Mods::default(),
            confirm_down: false,
            stop_keys_down: BTreeSet::new(),
        }
    }

    fn is_hardware(ev: &RawKeyEvent) -> bool {
        !ev.injected && ev.extra_info != OUR_EXTRA_INFO_TAG
    }

    /// Feeds one event. Returns a gesture for a hardware Confirm press
    /// while DD1 is in front; triggers the stop for any stop chord, from
    /// any source (an injected stop is the safe direction).
    pub(crate) fn on_key(&mut self, ev: RawKeyEvent) -> Option<UserGesture> {
        let hardware = Self::is_hardware(&ev);
        if self.any_mods.update(ev.vk, ev.down) {
            if hardware {
                self.hw_mods.update(ev.vk, ev.down);
            }
            return None;
        }
        let is_stop_key = DEFAULT_HOTKEYS
            .iter()
            .any(|(a, c)| *a == HotkeyAction::EmergencyStop && c.vk == ev.vk);
        if is_stop_key {
            if ev.down {
                let chord_held = DEFAULT_HOTKEYS.iter().any(|(a, c)| {
                    *a == HotkeyAction::EmergencyStop && c.vk == ev.vk && self.any_mods.at_least(c)
                });
                if chord_held {
                    self.stop.trigger();
                }
                self.stop_keys_down.insert(ev.vk);
            } else {
                self.stop_keys_down.remove(&ev.vk);
            }
            self.shared
                .stop_key_down
                .store(!self.stop_keys_down.is_empty(), Ordering::SeqCst);
            // A stop key event is never also a Confirm event.
            return None;
        }
        let chord = confirm_chord();
        if ev.vk != chord.vk {
            return None;
        }
        // Only hardware events move the Confirm key state: an injected key-up
        // during a hardware hold must not re-arm auto-repeat into a second
        // gesture, and an injected key-down never confirms (review of #22).
        if !hardware {
            return None;
        }
        if !ev.down {
            self.confirm_down = false;
            return None;
        }
        // Auto-repeat: only the first down until the key goes up.
        if std::mem::replace(&mut self.confirm_down, true) {
            return None;
        }
        let now = Instant::now();
        if !self.hw_mods.exactly(&chord)
            || ev.at > now
            || now.saturating_duration_since(ev.at) > GESTURE_MAX_AGE
            || !self.env.game_in_front()
        {
            return None;
        }
        Some(UserGesture {
            kind: GestureKind::Confirm,
            at: ev.at,
            serial: self.shared.next_serial.fetch_add(1, Ordering::SeqCst) + 1,
        })
    }
}
