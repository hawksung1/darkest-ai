//! D-081 (F10 = start): the hardware F10 press that is the user's one
//! explicit consent to the advisor's first click of a run
//! (`docs/design/f10-start.md`). **Sends no input and decides nothing about
//! clicking**: it only turns raw low-level key events into a [`StartPress`]
//! when a real F10 press happened, and into [`StartKeyEvent::Cancel`] when a
//! stop chord was seen. Which gates the press satisfies is decided by
//! `dd_app::start`; the click itself stays with the PC helpers.
//!
//! Same trust rules as [`super::GestureFilter`] (review B-4):
//! * A [`StartPress`] can only come out of [`StartKeyFilter`], and the filter
//!   only takes [`RawKeyEvent`]s, which only this crate builds (the Win32
//!   low-level hook, or unit tests). Other crates cannot fabricate one.
//! * Injected events (`LLKHF_INJECTED`, `LLKHF_LOWER_IL_INJECTED`, our own
//!   `dwExtraInfo` tag) never press and never move the F10 key state.
//! * F10 takes no modifier (hardware modifiers only count; injected Ctrl or
//!   Shift held while the user presses F10 is the accepted D-058 reading).
//! * A held key gives ONE press (auto-repeat is dropped until the key goes
//!   up), a press needs the game window in front at that moment (read from
//!   the OS live) and an OS event time at most [`START_PRESS_MAX_AGE`] old.
//! * Any emergency-stop chord, from any source (an injected stop is the safe
//!   direction), is reported as [`StartKeyEvent::Cancel`] so the consumer can
//!   void a grant at once.
//!
//! What this cannot tell (residual risk, same as the Confirm gesture): a
//! driver-level injector that sets neither flag.

// Without the Win32 hook (non-Windows builds) nothing feeds the filter.
#![cfg_attr(not(any(windows, test, feature = "win32-typecheck")), allow(dead_code))]

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::hotkeys::{Chord, DEFAULT_HOTKEYS, HotkeyAction, VK_F10};

use super::env::Env;
use super::gesture::{Mods, OUR_EXTRA_INFO_TAG, RawKeyEvent};

/// A press whose OS event time is older than this when the filter sees it
/// does not count.
pub const START_PRESS_MAX_AGE: Duration = Duration::from_secs(1);

/// One hardware F10 press while the game was in front. Not clonable, no
/// public constructor.
///
/// ```compile_fail
/// let _ = dd_ui::control::StartPress { at: std::time::Instant::now(), serial: 1 };
/// ```
#[derive(Debug)]
pub struct StartPress {
    at: Instant,
    serial: u64,
}

impl StartPress {
    /// When the OS saw the key press.
    pub fn at(&self) -> Instant {
        self.at
    }

    /// Increases with every press the filter accepts (starts at 1).
    pub fn serial(&self) -> u64 {
        self.serial
    }
}

/// Builds a press for tests of other crates (`dd-app`'s heartbeat tests);
/// compiled only with the `test-support` feature, which only dev-dependencies
/// enable (CI checks the release feature set).
#[cfg(any(test, feature = "test-support"))]
impl StartPress {
    pub fn for_test(at: Instant) -> Self {
        StartPress { at, serial: 0 }
    }
}

/// What the filter reports for one raw key event.
#[derive(Debug)]
pub enum StartKeyEvent {
    /// A valid start press.
    Press(StartPress),
    /// A hardware F10 event that is not a press: a key-up, an auto-repeat, a
    /// press with a wrong modifier, in another window or too old. The
    /// consumer needs its time for the "user input after F10" rule.
    F10Other { at: Instant },
    /// An emergency-stop chord was pressed (from any source).
    Cancel { at: Instant },
}

/// Turns raw events into [`StartKeyEvent`]s. Owned by the hook thread.
pub(crate) struct StartKeyFilter {
    env: Arc<Env>,
    next_serial: AtomicU64,
    /// Modifiers from hardware events only (for the press).
    hw_mods: Mods,
    /// Modifiers from any source (for the stop chords).
    any_mods: Mods,
    f10_down: bool,
    stop_keys_down: BTreeSet<u16>,
}

impl std::fmt::Debug for StartKeyFilter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StartKeyFilter").finish_non_exhaustive()
    }
}

impl StartKeyFilter {
    pub(crate) fn new(env: Arc<Env>) -> Self {
        StartKeyFilter {
            env,
            next_serial: AtomicU64::new(0),
            hw_mods: Mods::default(),
            any_mods: Mods::default(),
            f10_down: false,
            stop_keys_down: BTreeSet::new(),
        }
    }

    fn is_hardware(ev: &RawKeyEvent) -> bool {
        !ev.injected && ev.extra_info != OUR_EXTRA_INFO_TAG
    }

    /// Feeds one event.
    pub(crate) fn on_key(&mut self, ev: RawKeyEvent) -> Option<StartKeyEvent> {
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
            if !ev.down {
                self.stop_keys_down.remove(&ev.vk);
                return None;
            }
            self.stop_keys_down.insert(ev.vk);
            let chord_held = DEFAULT_HOTKEYS.iter().any(|(a, c)| {
                *a == HotkeyAction::EmergencyStop && c.vk == ev.vk && self.any_mods.at_least(c)
            });
            return chord_held.then_some(StartKeyEvent::Cancel { at: ev.at });
        }
        if ev.vk != VK_F10 || !hardware {
            // An injected F10 neither presses nor moves the key state (an
            // injected key-up during a hardware hold must not re-arm
            // auto-repeat into a second press).
            return None;
        }
        if !ev.down {
            self.f10_down = false;
            return Some(StartKeyEvent::F10Other { at: ev.at });
        }
        // Auto-repeat: only the first down until the key goes up.
        if std::mem::replace(&mut self.f10_down, true) {
            return Some(StartKeyEvent::F10Other { at: ev.at });
        }
        let now = Instant::now();
        let bare = Chord {
            ctrl: false,
            shift: false,
            alt: false,
            vk: VK_F10,
        };
        if !self.hw_mods.exactly(&bare)
            || ev.at > now
            || now.saturating_duration_since(ev.at) > START_PRESS_MAX_AGE
            || !self.env.game_in_front()
        {
            return Some(StartKeyEvent::F10Other { at: ev.at });
        }
        Some(StartKeyEvent::Press(StartPress {
            at: ev.at,
            serial: self.next_serial.fetch_add(1, Ordering::SeqCst) + 1,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::env::FakeOs;

    const VK_LCONTROL: u16 = 0xA2;
    const VK_LSHIFT: u16 = 0xA0;
    const VK_F9: u16 = 0x78;
    const VK_PAUSE: u16 = 0x13;

    fn key(vk: u16, down: bool) -> RawKeyEvent {
        RawKeyEvent {
            vk,
            down,
            injected: false,
            extra_info: 0,
            at: Instant::now(),
        }
    }
    fn injected(vk: u16, down: bool) -> RawKeyEvent {
        RawKeyEvent {
            injected: true,
            ..key(vk, down)
        }
    }

    fn filter(front: bool) -> (StartKeyFilter, Arc<FakeOs>) {
        let os = Arc::new(FakeOs::default());
        os.game_in_front.store(front, Ordering::SeqCst);
        (StartKeyFilter::new(Arc::new(Env::fake(os.clone()))), os)
    }

    fn feed(f: &mut StartKeyFilter, evs: &[RawKeyEvent]) -> Vec<StartKeyEvent> {
        evs.iter().filter_map(|e| f.on_key(*e)).collect()
    }
    fn presses(out: &[StartKeyEvent]) -> usize {
        out.iter()
            .filter(|e| matches!(e, StartKeyEvent::Press(_)))
            .count()
    }
    fn cancels(out: &[StartKeyEvent]) -> usize {
        out.iter()
            .filter(|e| matches!(e, StartKeyEvent::Cancel { .. }))
            .count()
    }

    #[test]
    fn only_keys_the_filters_can_use_leave_the_hook() {
        use super::super::gesture::is_relevant_vk;
        // F7..F11, the stop keys and every modifier.
        for vk in [
            0x76u16, 0x77, 0x78, VK_F10, 0x7A, VK_PAUSE, 0x03, 0x08, 0x10, 0x11, 0x12, 0xA0, 0xA1,
            0xA2, 0xA3, 0xA4, 0xA5,
        ] {
            assert!(is_relevant_vk(vk), "{vk:#x}");
        }
        // Typed text: letters, digits, space, Enter, Escape, F1, F12 (Steam).
        for vk in [
            0x41u16, 0x5A, 0x30, 0x39, 0x20, 0x0D, 0x1B, 0x70, 0x7B, 0x09, 0xBA,
        ] {
            assert!(!is_relevant_vk(vk), "{vk:#x}");
        }
    }

    #[test]
    fn the_key_is_the_f10_of_the_hotkey_table() {
        // The start key and D-058's AssistMode chord must not drift apart
        // silently (design/f10-start.md: the meaning of F10 is a decision).
        let (_, c) = DEFAULT_HOTKEYS
            .iter()
            .find(|(a, _)| *a == HotkeyAction::AssistMode)
            .expect("assist chord");
        assert_eq!(c.vk, VK_F10);
        assert_eq!(VK_F10, 0x79);
    }

    #[test]
    fn a_hardware_f10_press_in_front_of_the_game_is_one_press() {
        let (mut f, _os) = filter(true);
        let out = feed(&mut f, &[key(VK_F10, true), key(VK_F10, false)]);
        assert_eq!(presses(&out), 1);
        let Some(StartKeyEvent::Press(p)) = out.first() else {
            panic!("a press first");
        };
        assert_eq!(p.serial(), 1);
        // The next physical press is the next serial.
        let out = feed(&mut f, &[key(VK_F10, true), key(VK_F10, false)]);
        let Some(StartKeyEvent::Press(p)) = out.first() else {
            panic!("second press");
        };
        assert_eq!(p.serial(), 2);
    }

    #[test]
    fn the_game_not_in_front_gives_no_press() {
        let (mut f, os) = filter(false);
        let out = feed(&mut f, &[key(VK_F10, true), key(VK_F10, false)]);
        assert_eq!(presses(&out), 0);
        // The same key later, game in front: a press again (state reset).
        os.game_in_front.store(true, Ordering::SeqCst);
        let out = feed(&mut f, &[key(VK_F10, true), key(VK_F10, false)]);
        assert_eq!(presses(&out), 1);
    }

    #[test]
    fn injected_f10_never_presses() {
        let (mut f, _os) = filter(true);
        assert_eq!(
            presses(&feed(
                &mut f,
                &[injected(VK_F10, true), injected(VK_F10, false)]
            )),
            0
        );
        let tagged = |down| RawKeyEvent {
            extra_info: OUR_EXTRA_INFO_TAG,
            ..key(VK_F10, down)
        };
        assert_eq!(presses(&feed(&mut f, &[tagged(true), tagged(false)])), 0);
        // Injected modifiers around an injected F10: still nothing.
        for m in [VK_LCONTROL, VK_LSHIFT] {
            let out = feed(
                &mut f,
                &[
                    injected(m, true),
                    injected(VK_F10, true),
                    injected(VK_F10, false),
                    injected(m, false),
                ],
            );
            assert_eq!(presses(&out), 0, "{m:#x}");
        }
    }

    #[test]
    fn a_held_key_and_an_injected_key_up_give_one_press() {
        let (mut f, _os) = filter(true);
        let out = feed(
            &mut f,
            &[
                key(VK_F10, true),
                key(VK_F10, true),
                key(VK_F10, true),
                key(VK_F10, false),
            ],
        );
        assert_eq!(presses(&out), 1);
        // An injected key-up during a hardware hold does not re-arm.
        let (mut f, _os) = filter(true);
        let out = feed(
            &mut f,
            &[
                key(VK_F10, true),
                injected(VK_F10, false),
                key(VK_F10, true),
                key(VK_F10, true),
                key(VK_F10, false),
            ],
        );
        assert_eq!(presses(&out), 1);
    }

    #[test]
    fn wrong_hardware_modifiers_do_not_press() {
        let (mut f, _os) = filter(true);
        for m in [VK_LCONTROL, VK_LSHIFT, 0xA4] {
            let out = feed(
                &mut f,
                &[
                    key(m, true),
                    key(VK_F10, true),
                    key(VK_F10, false),
                    key(m, false),
                ],
            );
            assert_eq!(presses(&out), 0, "{m:#x}");
        }
        // Accepted D-058 reading: injected Ctrl/Shift held while the user
        // presses F10 on the hardware keyboard still presses.
        for m in [VK_LCONTROL, VK_LSHIFT] {
            let out = feed(
                &mut f,
                &[
                    injected(m, true),
                    key(VK_F10, true),
                    key(VK_F10, false),
                    injected(m, false),
                ],
            );
            assert_eq!(presses(&out), 1, "injected {m:#x}");
        }
    }

    #[test]
    fn a_stale_or_future_os_time_does_not_press() {
        let (mut f, _os) = filter(true);
        let old = Instant::now()
            .checked_sub(START_PRESS_MAX_AGE + Duration::from_millis(100))
            .expect("old instant");
        let out = feed(
            &mut f,
            &[
                RawKeyEvent {
                    at: old,
                    ..key(VK_F10, true)
                },
                key(VK_F10, false),
            ],
        );
        assert_eq!(presses(&out), 0);
        let future = Instant::now() + Duration::from_secs(5);
        let out = feed(
            &mut f,
            &[
                RawKeyEvent {
                    at: future,
                    ..key(VK_F10, true)
                },
                key(VK_F10, false),
            ],
        );
        assert_eq!(presses(&out), 0);
    }

    #[test]
    fn other_keys_do_not_press_and_f10_events_are_reported_for_the_idle_rule() {
        let (mut f, _os) = filter(true);
        assert_eq!(
            presses(&feed(&mut f, &[key(VK_F9, true), key(VK_F9, false)])),
            0
        );
        // A refused F10 event is still reported with its time (the helper's
        // "no user input after F10" rule needs the last F10 event).
        let (mut f, _os) = filter(false);
        let out = feed(&mut f, &[key(VK_F10, true), key(VK_F10, false)]);
        assert_eq!(out.len(), 2);
        assert!(
            out.iter()
                .all(|e| matches!(e, StartKeyEvent::F10Other { .. }))
        );
    }

    #[test]
    fn every_stop_chord_cancels_from_any_source() {
        let (mut f, _os) = filter(true);
        // Pause under no modifier, injected or hardware.
        assert_eq!(
            cancels(&feed(&mut f, &[key(VK_PAUSE, true), key(VK_PAUSE, false)])),
            1
        );
        assert_eq!(
            cancels(&feed(
                &mut f,
                &[injected(VK_PAUSE, true), injected(VK_PAUSE, false)]
            )),
            1
        );
        // A stop key is never also a press, and F10 after a stop is a press.
        let out = feed(
            &mut f,
            &[key(VK_PAUSE, true), key(VK_PAUSE, false), key(VK_F10, true)],
        );
        assert_eq!((cancels(&out), presses(&out)), (1, 1));
        // Ctrl+Shift+Backspace.
        let out = feed(
            &mut f,
            &[
                key(VK_LCONTROL, true),
                key(VK_LSHIFT, true),
                key(0x08, true),
                key(0x08, false),
                key(VK_LSHIFT, false),
                key(VK_LCONTROL, false),
            ],
        );
        assert_eq!(cancels(&out), 1);
        // Backspace alone is not a stop chord.
        let out = feed(&mut f, &[key(0x08, true), key(0x08, false)]);
        assert_eq!(cancels(&out), 0);
    }
}
