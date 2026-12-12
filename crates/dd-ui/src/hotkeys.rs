//! Default hotkeys (D-058, accepted by the user 2026-12-12; supersedes the
//! D-039 Ctrl+Shift set). Function keys, like spire-advisor
//! (`docs/design/dd-hud.md` section 6):
//!
//! - `F7` move the HUD panel, `F8` HUD on/off, `F9` single step / confirm
//!   (a **hardware** F9 press confirms and runs the shown action once),
//!   `F10` auto-play toggle (entering auto needs a hardware F9 confirmation;
//!   the gate decides, this table only names the key), `F11` settings.
//!   `F12` is left to Steam (in-game screenshot key). DD1's own bindings
//!   use no function keys.
//! - **F9 (Confirm / single step) and F10 turning auto-play on must never be
//!   driven from `WM_HOTKEY`**: `RegisterHotKey` also fires for injected
//!   keystrokes. They act only through `control::GestureFilter` (low-level
//!   hook, hardware events only). `WM_HOTKEY` may drive only F7, F8, F11,
//!   F10 turning auto-play *off*, and the emergency stop (where an injected
//!   press is the safe direction).
//! - Non-stop keys take no modifiers and are registered only while DD1 is
//!   in the foreground ([`HotkeyAction::foreground_only`]), so they never
//!   swallow the same key in other apps.
//! - Emergency stop (unchanged): `Pause` under every modifier combination
//!   (a panicking user may hold a modifier), `Ctrl+Break` (Ctrl+Pause
//!   arrives as `VK_CANCEL`) under every modifier combination with Ctrl,
//!   and `Ctrl+Shift+Backspace` for keyboards without Pause. Always
//!   registered, never reassignable. If any stop or Confirm chord fails to
//!   register, single step and auto-play stay disabled
//!   (`control::SafetyStatus`).

/// What a hotkey does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    ToggleHud,
    Settings,
    /// Auto-play on/off (F10); entering auto needs a Confirm (gate).
    AssistMode,
    MoveOverlay,
    /// Single step: confirm a gated action / run the shown action once
    /// (F9; hardware presses only, see `control::gesture`).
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
/// Win32 `VK_F7` .. `VK_F11` (F12 is left to Steam).
pub const VK_F7: u16 = 0x76;
pub const VK_F8: u16 = 0x77;
pub const VK_F9: u16 = 0x78;
pub const VK_F10: u16 = 0x79;
pub const VK_F11: u16 = 0x7A;
/// Win32 `VK_F12` (Steam's screenshot key; never ours).
pub const VK_F12: u16 = 0x7B;

const fn bare(vk: u16) -> Chord {
    Chord {
        ctrl: false,
        shift: false,
        alt: false,
        vk,
    }
}

/// Defaults (D-058, accepted). The emergency stop has many chords and is
/// never reassignable to another action.
pub const DEFAULT_HOTKEYS: &[(HotkeyAction, Chord)] = &[
    (HotkeyAction::MoveOverlay, bare(VK_F7)),
    (HotkeyAction::ToggleHud, bare(VK_F8)),
    (HotkeyAction::Confirm, bare(VK_F9)),
    (HotkeyAction::AssistMode, bare(VK_F10)),
    (HotkeyAction::Settings, bare(VK_F11)),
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

    /// D-058: F7 move, F8 HUD, F9 single step / confirm, F10 auto-play,
    /// F11 settings, no modifiers; F12 (Steam) and the game's own keys are
    /// never used by a non-stop action.
    #[test]
    fn defaults_are_the_accepted_function_keys() {
        assert_eq!(chords(HotkeyAction::MoveOverlay), [bare(VK_F7)]);
        assert_eq!(chords(HotkeyAction::ToggleHud), [bare(VK_F8)]);
        assert_eq!(chords(HotkeyAction::Confirm), [bare(VK_F9)]);
        assert_eq!(chords(HotkeyAction::AssistMode), [bare(VK_F10)]);
        assert_eq!(chords(HotkeyAction::Settings), [bare(VK_F11)]);
        // DD1's own PC bindings (control-help strings) and Steam's F12.
        let mut taken: Vec<u16> = b"HQEADTC12345".iter().map(|&k| u16::from(k)).collect();
        taken.extend([0x09, 0x20, VK_F12]);
        for (h, c) in DEFAULT_HOTKEYS {
            if *h != HotkeyAction::EmergencyStop {
                assert!(!taken.contains(&c.vk), "{h:?} uses a taken key {c:?}");
                assert!(!c.ctrl && !c.shift && !c.alt, "{h:?} has modifiers");
            }
        }
        let _ = ctrl_shift; // still used by the stop chords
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
