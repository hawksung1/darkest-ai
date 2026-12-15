//! P-5 (`docs/design/dd-act.md` 8, review 2026-12-14 recommendation "required
//! before wiring: a listen-only `WH_MOUSE_LL` hook"): how long ago the USER
//! last moved or clicked the mouse. **Listen-only, sends no input, stores no
//! position**: a low-level mouse hook thread (`crate::win32::safety`) turns
//! each event into a [`RawMouseEvent`], and this filter keeps one timestamp.
//!
//! Trust rules (same family as the gesture filters):
//! * A [`RawMouseEvent`] can only be built inside this crate (the Win32 hook
//!   procedure, unit tests). Other crates can read [`UserMouseWatch::idle`]
//!   but cannot feed it.
//! * Events injected by any program (`LLMHF_INJECTED`,
//!   `LLMHF_LOWER_IL_INJECTED`) and events carrying our own `dwExtraInfo`
//!   tag are ignored: our own clicks do not look like a hand on the mouse,
//!   and a program that injects mouse moves cannot make the user look
//!   active or idle. (Ignoring injected events is the only direction in
//!   which this could be abused: an injector could hide a real hand only by
//!   making the real events vanish, which it cannot.)
//! * The answer is `None` (fail closed) unless the hook thread is running
//!   and has beaten recently.
//! * What this cannot tell (residual risk, same as the Confirm gesture): a
//!   driver-level injector that sets no flag looks like the user, which is
//!   the safe direction here (it pauses clicking).

// Without the Win32 hook (non-Windows builds) nothing feeds the watch.
#![cfg_attr(not(any(windows, test, feature = "win32-typecheck")), allow(dead_code))]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use super::gesture::OUR_EXTRA_INFO_TAG;

/// A hook thread that has not beaten for this long counts as dead.
pub const MOUSE_HOOK_BEAT_MAX: Duration = Duration::from_millis(2_000);

/// One mouse event as the low-level hook saw it. Crate-internal.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RawMouseEvent {
    /// `LLMHF_INJECTED` or `LLMHF_LOWER_IL_INJECTED` was set.
    pub(crate) injected: bool,
    pub(crate) extra_info: usize,
    /// When the OS saw the event (mapped to `Instant`).
    pub(crate) at: Instant,
}

const NEVER: u64 = u64::MAX;

#[derive(Debug)]
struct Shared {
    since: Instant,
    /// Milliseconds since `since` of the last hardware mouse event.
    last_ms: AtomicU64,
    /// The hook is installed and its thread has not ended.
    installed: AtomicBool,
    /// Milliseconds since `since` of the thread's last wake-up.
    beat_ms: AtomicU64,
    /// Test double: always alive (only [`UserMouseWatch::for_test`] sets it,
    /// and only with the `test-support` feature).
    fixed: AtomicBool,
}

/// The user's mouse activity. Cheap to clone (shared state); read from any
/// thread. There is no public constructor: the one instance is made by the
/// Win32 safety service (and by [`testing`](super::testing) for tests).
#[derive(Debug, Clone)]
pub struct UserMouseWatch(Arc<Shared>);

impl UserMouseWatch {
    pub(crate) fn new() -> Self {
        UserMouseWatch(Arc::new(Shared {
            since: Instant::now(),
            last_ms: AtomicU64::new(NEVER),
            installed: AtomicBool::new(false),
            beat_ms: AtomicU64::new(0),
            fixed: AtomicBool::new(false),
        }))
    }

    /// A watch for tests of other crates: alive without a hook, with the
    /// user's last mouse event `idle` ago. Compiled only with the
    /// `test-support` feature, which only dev-dependencies enable.
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(idle: Duration) -> Self {
        let w = UserMouseWatch(Arc::new(Shared {
            since: Instant::now()
                .checked_sub(idle)
                .unwrap_or_else(Instant::now),
            last_ms: AtomicU64::new(NEVER),
            installed: AtomicBool::new(true),
            beat_ms: AtomicU64::new(0),
            fixed: AtomicBool::new(true),
        }));
        w.beat();
        w
    }

    /// Tests: the user moves the mouse now.
    #[cfg(any(test, feature = "test-support"))]
    pub fn user_moved_for_test(&self) {
        self.feed(RawMouseEvent {
            injected: false,
            extra_info: 0,
            at: Instant::now(),
        });
    }

    fn ms(&self, at: Instant) -> u64 {
        at.saturating_duration_since(self.0.since).as_millis() as u64
    }

    /// Records a hardware mouse event; injected and own-tagged events are
    /// ignored.
    pub(crate) fn feed(&self, ev: RawMouseEvent) {
        if ev.injected || ev.extra_info == OUR_EXTRA_INFO_TAG {
            return;
        }
        let now = Instant::now();
        // An event stamped in the future is clamped to now (a longer idle
        // would be the unsafe direction).
        let t = self.ms(ev.at.min(now));
        // keep the newest
        let mut cur = self.0.last_ms.load(Ordering::SeqCst);
        loop {
            if cur != NEVER && cur >= t {
                return;
            }
            match self
                .0
                .last_ms
                .compare_exchange_weak(cur, t, Ordering::SeqCst, Ordering::SeqCst)
            {
                Ok(_) => return,
                Err(c) => cur = c,
            }
        }
    }

    /// The hook thread installed the hook (or is going away).
    pub(crate) fn set_installed(&self, v: bool) {
        self.0.installed.store(v, Ordering::SeqCst);
    }

    /// The hook thread is alive now.
    pub(crate) fn beat(&self) {
        self.0
            .beat_ms
            .store(self.ms(Instant::now()), Ordering::SeqCst);
    }

    /// Whether the hook is installed and its thread woke up recently.
    pub fn is_alive(&self) -> bool {
        if self.0.fixed.load(Ordering::SeqCst) {
            return true;
        }
        let now = self.ms(Instant::now());
        self.0.installed.load(Ordering::SeqCst)
            && now.saturating_sub(self.0.beat_ms.load(Ordering::SeqCst))
                <= MOUSE_HOOK_BEAT_MAX.as_millis() as u64
    }

    /// Time since the user's last mouse event. When none was seen yet it is
    /// the time the hook has been watching (a lower bound of the real idle
    /// time, so a freshly started hook never claims a long quiet). `None`
    /// when the hook is not alive: the caller must treat that as "the user
    /// may be using the mouse".
    pub fn idle(&self) -> Option<Duration> {
        if !self.is_alive() {
            return None;
        }
        let now = self.ms(Instant::now());
        let last = self.0.last_ms.load(Ordering::SeqCst);
        let from = if last == NEVER { 0 } else { last };
        Some(Duration::from_millis(now.saturating_sub(from)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(injected: bool, extra: usize, at: Instant) -> RawMouseEvent {
        RawMouseEvent {
            injected,
            extra_info: extra,
            at,
        }
    }

    fn alive() -> UserMouseWatch {
        let w = UserMouseWatch::new();
        w.set_installed(true);
        w.beat();
        w
    }

    #[test]
    fn a_hook_that_is_not_running_answers_none() {
        let w = UserMouseWatch::new();
        assert_eq!(w.idle(), None);
        w.beat();
        assert_eq!(w.idle(), None, "not installed");
        w.set_installed(true);
        assert!(w.idle().is_some());
        w.set_installed(false);
        assert_eq!(w.idle(), None, "uninstalled again");
    }

    #[test]
    fn a_hook_that_stopped_beating_answers_none() {
        let w = UserMouseWatch::new();
        w.set_installed(true);
        // never beat: the beat stamp is the start, so it is fresh only for
        // the first MOUSE_HOOK_BEAT_MAX
        w.0.beat_ms.store(0, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(5));
        assert!(w.is_alive());
        // fake an old beat by moving `since` back
        let w2 = UserMouseWatch(Arc::new(Shared {
            since: Instant::now()
                .checked_sub(MOUSE_HOOK_BEAT_MAX + Duration::from_secs(1))
                .unwrap(),
            last_ms: AtomicU64::new(NEVER),
            installed: AtomicBool::new(true),
            beat_ms: AtomicU64::new(0),
            fixed: AtomicBool::new(false),
        }));
        assert_eq!(w2.idle(), None);
        w2.beat();
        assert!(w2.idle().is_some());
    }

    #[test]
    fn a_hardware_event_resets_the_idle_time() {
        let w = UserMouseWatch::new();
        w.set_installed(true);
        std::thread::sleep(Duration::from_millis(30));
        w.beat();
        let before = w.idle().unwrap();
        assert!(before >= Duration::from_millis(30));
        w.feed(ev(false, 0, Instant::now()));
        let after = w.idle().unwrap();
        assert!(after < Duration::from_millis(20), "{after:?}");
    }

    #[test]
    fn injected_and_own_tagged_events_never_count() {
        let w = UserMouseWatch::new();
        w.set_installed(true);
        std::thread::sleep(Duration::from_millis(30));
        w.beat();
        w.feed(ev(true, 0, Instant::now()));
        w.feed(ev(false, OUR_EXTRA_INFO_TAG, Instant::now()));
        w.feed(ev(true, OUR_EXTRA_INFO_TAG, Instant::now()));
        assert!(w.idle().unwrap() >= Duration::from_millis(30));
    }

    #[test]
    fn an_older_event_never_moves_the_stamp_back_and_the_future_is_clamped() {
        let w = alive();
        let now = Instant::now();
        w.feed(ev(false, 0, now));
        let a = w.0.last_ms.load(Ordering::SeqCst);
        w.feed(ev(
            false,
            0,
            now.checked_sub(Duration::from_secs(5)).unwrap_or(now),
        ));
        assert_eq!(w.0.last_ms.load(Ordering::SeqCst), a);
        // an event stamped an hour ahead is treated as now, not as a long
        // quiet or a negative idle time
        w.feed(ev(false, 0, now + Duration::from_secs(3600)));
        let idle = w.idle().unwrap();
        assert!(idle < Duration::from_secs(1), "{idle:?}");
    }

    #[test]
    fn the_test_double_is_alive_with_the_idle_time_asked_for() {
        let w = UserMouseWatch::for_test(Duration::from_secs(600));
        assert!(w.idle().unwrap() >= Duration::from_secs(600));
        w.user_moved_for_test();
        assert!(w.idle().unwrap() < Duration::from_secs(1));
    }

    #[test]
    fn a_fresh_watch_never_claims_a_quiet_it_did_not_see() {
        let w = alive();
        // no event yet: the idle time is only how long we have watched
        assert!(w.idle().unwrap() < Duration::from_secs(1));
    }
}
