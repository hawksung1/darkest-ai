//! Proposed default hotkeys, as data only. Nothing registers them yet;
//! they are defaults **pending user approval** (design 11.6,
//! `docs/design/dd-hud.md` section 6).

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

/// Win32 `VK_PAUSE`.
pub const VK_PAUSE: u16 = 0x13;
/// Win32 `VK_BACK`.
pub const VK_BACK: u16 = 0x08;
/// Win32 `VK_RETURN`.
pub const VK_RETURN: u16 = 0x0D;

/// Proposed defaults. The emergency stop has two chords and is never
/// reassignable to another action.
pub const DEFAULT_HOTKEYS: &[(HotkeyAction, Chord)] = &[
    (HotkeyAction::ToggleHud, ctrl_shift(b'H' as u16)),
    (HotkeyAction::Settings, ctrl_shift(b'S' as u16)),
    (HotkeyAction::AssistMode, ctrl_shift(b'A' as u16)),
    (HotkeyAction::MoveOverlay, ctrl_shift(b'O' as u16)),
    (HotkeyAction::Confirm, ctrl_shift(VK_RETURN)),
    (
        HotkeyAction::EmergencyStop,
        Chord {
            ctrl: false,
            shift: false,
            alt: false,
            vk: VK_PAUSE,
        },
    ),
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
}
