//! Proposed default hotkeys, as data only. Nothing registers them yet;
//! they are defaults **pending user approval** (D-039 "proposed, pending
//! user"; design 11.6, `docs/design/dd-hud.md` section 6, review M-8).
//!
//! - `Ctrl+Shift+H/A/Enter` as before; Settings `Ctrl+Shift+K` and Move
//!   panel `Ctrl+Shift+P` replace `S`/`O`, which are AMD Software
//!   (Adrenalin) defaults (save instant replay, performance overlay).
//! - Non-stop chords are registered only while DD1 is in the foreground
//!   ([`HotkeyAction::foreground_only`]), so they never swallow the same
//!   chord in other apps.
//! - Emergency stop: `Pause` under every modifier combination (a panicking
//!   user may hold a modifier), `Ctrl+Break` (Ctrl+Pause arrives as
//!   `VK_CANCEL`) under every modifier combination with Ctrl, and
//!   `Ctrl+Shift+Backspace` for keyboards without Pause. Always
//!   registered, never reassignable. If any stop or Confirm chord fails to
//!   register, single step and auto-play stay disabled
//!   (`control::SafetyStatus`).

/// What a hotkey does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    ToggleHud,
    Settings,
    AssistMode,
    MoveOverlay,
    /// Confirm a gated action / the single-step action (design 11.6).
    Confirm,
    EmergencyStop,
}

impl HotkeyAction {
    /// Catalog key of the action's description.
    pub fn message_key(self) -> &'static str {
        match self {
            HotkeyAction::ToggleHud => "hotkey-toggle-hud",
            HotkeyAction::Settings => "hotkey-settings",
            HotkeyAction::AssistMode => "hotkey-assist-mode",
            HotkeyAction::MoveOverlay => "hotkey-move-overlay",
            HotkeyAction::Confirm => "hotkey-confirm",
            HotkeyAction::EmergencyStop => "hotkey-emergency-stop",
        }
    }
}

impl HotkeyAction {
    /// Registered only while the game window is in the foreground
    /// (everything except the emergency stop).
    pub fn foreground_only(self) -> bool {
        self != HotkeyAction::EmergencyStop
    }

    /// The user may rebind it (everything except the emergency stop).
    pub fn reassignable(self) -> bool {
        self != HotkeyAction::EmergencyStop
    }
}

/// A key chord: `ctrl`/`shift`/`alt` plus a Win32 virtual-key code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chord {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub vk: u16,
}

const fn ctrl_shift(vk: u16) -> Chord {
    Chord {
        ctrl: true,
        shift: true,
        alt: false,
        vk,
    }
}

const fn chord(ctrl: bool, shift: bool, alt: bool, vk: u16) -> Chord {
    Chord {
        ctrl,
        shift,
        alt,
        vk,
    }
}

/// Win32 `VK_CANCEL` (what Ctrl+Pause/Break produces).
pub const VK_CANCEL: u16 = 0x03;
/// Win32 `VK_PAUSE`.
pub const VK_PAUSE: u16 = 0x13;
/// Win32 `VK_BACK`.
pub const VK_BACK: u16 = 0x08;
/// Win32 `VK_RETURN`.
pub const VK_RETURN: u16 = 0x0D;

/// Proposed defaults (D-039, pending user approval). The emergency stop
/// has many chords and is never reassignable to another action.
pub const DEFAULT_HOTKEYS: &[(HotkeyAction, Chord)] = &[
    (HotkeyAction::ToggleHud, ctrl_shift(b'H' as u16)),
    (HotkeyAction::Settings, ctrl_shift(b'K' as u16)),
    (HotkeyAction::AssistMode, ctrl_shift(b'A' as u16)),
    (HotkeyAction::MoveOverlay, ctrl_shift(b'P' as u16)),
    (HotkeyAction::Confirm, ctrl_shift(VK_RETURN)),
    // Pause under every modifier combination.
    (
        HotkeyAction::EmergencyStop,
        chord(false, false, false, VK_PAUSE),
    ),
    (
        HotkeyAction::EmergencyStop,
        chord(true, false, false, VK_PAUSE),
    ),
    (
        HotkeyAction::EmergencyStop,
        chord(false, true, false, VK_PAUSE),
    ),
    (
        HotkeyAction::EmergencyStop,
        chord(false, false, true, VK_PAUSE),
    ),
    (
        HotkeyAction::EmergencyStop,
        chord(true, true, false, VK_PAUSE),
    ),
    (
        HotkeyAction::EmergencyStop,
        chord(true, false, true, VK_PAUSE),
    ),
    (
        HotkeyAction::EmergencyStop,
        chord(false, true, true, VK_PAUSE),
    ),
    (
        HotkeyAction::EmergencyStop,
        chord(true, true, true, VK_PAUSE),
    ),
    // Ctrl+Break (VK_CANCEL) with any further modifiers.
    (
        HotkeyAction::EmergencyStop,
        chord(true, false, false, VK_CANCEL),
    ),
    (
        HotkeyAction::EmergencyStop,
        chord(true, true, false, VK_CANCEL),
    ),
    (
        HotkeyAction::EmergencyStop,
        chord(true, false, true, VK_CANCEL),
    ),
    (
        HotkeyAction::EmergencyStop,
        chord(true, true, true, VK_CANCEL),
    ),
    // Keyboards without a Pause key.
    (HotkeyAction::EmergencyStop, ctrl_shift(VK_BACK)),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_have_no_duplicate_chords_and_keys_exist() {
        for (i, (_, a)) in DEFAULT_HOTKEYS.iter().enumerate() {
            for (_, b) in &DEFAULT_HOTKEYS[i + 1..] {
                assert_ne!(a, b);
            }
        }
        let c = crate::i18n::Catalog::english();
        for (h, _) in DEFAULT_HOTKEYS {
            assert!(c.has(h.message_key()));
        }
    }

    fn chords(a: HotkeyAction) -> Vec<Chord> {
        DEFAULT_HOTKEYS
            .iter()
            .filter(|(h, _)| *h == a)
            .map(|(_, c)| *c)
            .collect()
    }

    /// Review M-8 / D-039: S and O are AMD Software defaults; settings and
    /// move panel use K and P; H, A and Enter stay.
    #[test]
    fn defaults_avoid_known_global_chords() {
        assert_eq!(chords(HotkeyAction::ToggleHud), [ctrl_shift(b'H' as u16)]);
        assert_eq!(chords(HotkeyAction::Settings), [ctrl_shift(b'K' as u16)]);
        assert_eq!(chords(HotkeyAction::AssistMode), [ctrl_shift(b'A' as u16)]);
        assert_eq!(chords(HotkeyAction::MoveOverlay), [ctrl_shift(b'P' as u16)]);
        assert_eq!(chords(HotkeyAction::Confirm), [ctrl_shift(VK_RETURN)]);
        // AMD Software defaults (review section 5 sources).
        let amd = b"SOLEJURCMG".map(|k| ctrl_shift(u16::from(k)));
        for (h, c) in DEFAULT_HOTKEYS {
            assert!(!amd.contains(c), "{h:?} uses an AMD default {c:?}");
        }
    }

    #[test]
    fn emergency_stop_covers_every_modifier_and_is_fixed() {
        let stop = chords(HotkeyAction::EmergencyStop);
        for bits in 0..8u8 {
            let (ctrl, shift, alt) = (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
            assert!(
                stop.contains(&chord(ctrl, shift, alt, VK_PAUSE)),
                "Pause {bits:03b}"
            );
            if ctrl {
                assert!(
                    stop.contains(&chord(ctrl, shift, alt, VK_CANCEL)),
                    "Break {bits:03b}"
                );
            }
        }
        assert!(stop.contains(&ctrl_shift(VK_BACK)));
        assert!(!HotkeyAction::EmergencyStop.reassignable());
        assert!(!HotkeyAction::EmergencyStop.foreground_only());
        for (h, _) in DEFAULT_HOTKEYS {
            if *h != HotkeyAction::EmergencyStop {
                assert!(h.foreground_only() && h.reassignable(), "{h:?}");
            }
        }
    }
}
