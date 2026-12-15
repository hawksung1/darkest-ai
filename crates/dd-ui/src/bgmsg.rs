//! Background-message probe core (design `docs/design/background-input.md`).
//!
//! **Diagnostic only.** This is the platform-neutral half of the
//! `dd-advisor bg-probe` experiment: it decides whether ONE short script of
//! window-message mouse events (a hover, or a hover plus a left click) may be
//! delivered to the game's window while it is NOT in front, and it never
//! touches the OS itself. The only code that hands a message to the OS is
//! `win32::bgpost` (one file, CI-pinned); everything here is testable with a
//! mock [`Poster`] and a mock [`Witness`] on any OS.
//!
//! What it guarantees by construction:
//! * Only three messages exist ([`ProbeMessage`]: mouse move, left button
//!   down, left button up). No keyboard, no other button, no wheel, no
//!   activation or focus message, no cursor movement, no focus change.
//! * A [`BgPermit`] can only be made from a [`StartPress`] (a hardware F10
//!   press, which only dd-ui's low-level hook filter can create), is consumed
//!   by [`send`] (single use) and expires after [`PERMIT_TTL`].
//! * The permit names ONE window (handle, process id, process start time) and
//!   ONE client point; the point must lie inside the client rectangle.
//! * Before every message except a release, the [`Witness`] re-checks the
//!   target (same process, visible, not minimized, NOT in front, no stop
//!   request). A release (`Up`) is always attempted after a `Down` was
//!   posted, on every exit path including a panic (`Drop`).
//! * One script per permit: [`ProbeStep::Hover`] = 1 message,
//!   [`ProbeStep::Click`] = 3 messages.
//!
//! Not covered here (the caller's job, `dd_app::bgprobe`): spare-slot proof,
//! client-size/DPI mapping policy, screen check of the target, logging.

// Without the Win32 poster (non-Windows builds) only the tests use the
// crate-private send path.
#![cfg_attr(not(any(windows, test, feature = "win32-typecheck")), allow(dead_code))]

use std::time::{Duration, Instant};

use crate::control::StartPress;

/// The mouse-move message number.
pub const MSG_MOUSE_MOVE: u32 = 0x0200;
/// The left-button-down message number.
pub const MSG_LBUTTON_DOWN: u32 = 0x0201;
/// The left-button-up message number.
pub const MSG_LBUTTON_UP: u32 = 0x0202;
/// The `wParam` flag that says the left button is down.
const KEY_FLAG_LBUTTON: usize = 0x0001;

/// A permit is valid this long after the hardware press (the user has time to
/// put another window in front of the game, no longer).
pub const PERMIT_TTL: Duration = Duration::from_secs(30);
/// Pause between the move and the button-down, so the game sees a hover first.
pub const HOVER_SETTLE: Duration = Duration::from_millis(50);
/// Pause between button-down and button-up.
pub const CLICK_HOLD: Duration = Duration::from_millis(80);
/// Largest client dimension the packed coordinates can carry (15 bits).
pub const MAX_CLIENT: i32 = 0x7FFF;

/// The only messages the probe can send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeMessage {
    /// Mouse move (hover), no button.
    Move,
    /// Left button down.
    Down,
    /// Left button up.
    Up,
}

impl ProbeMessage {
    /// The message number.
    pub const fn code(self) -> u32 {
        match self {
            ProbeMessage::Move => MSG_MOUSE_MOVE,
            ProbeMessage::Down => MSG_LBUTTON_DOWN,
            ProbeMessage::Up => MSG_LBUTTON_UP,
        }
    }

    /// The `wParam` value: the left-button flag only while the button is down.
    pub const fn wparam(self) -> usize {
        match self {
            ProbeMessage::Down => KEY_FLAG_LBUTTON,
            ProbeMessage::Move | ProbeMessage::Up => 0,
        }
    }

    /// Short stable name for logs.
    pub const fn name(self) -> &'static str {
        match self {
            ProbeMessage::Move => "move",
            ProbeMessage::Down => "down",
            ProbeMessage::Up => "up",
        }
    }
}

/// What one permit may send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeStep {
    /// One mouse move, no button.
    Hover,
    /// Move, left down, left up at the same point.
    Click,
}

impl ProbeStep {
    /// The complete message script of the step.
    pub const fn script(self) -> &'static [ProbeMessage] {
        match self {
            ProbeStep::Hover => &[ProbeMessage::Move],
            ProbeStep::Click => &[ProbeMessage::Move, ProbeMessage::Down, ProbeMessage::Up],
        }
    }

    /// Short stable name for logs and the command line.
    pub const fn name(self) -> &'static str {
        match self {
            ProbeStep::Hover => "hover",
            ProbeStep::Click => "click",
        }
    }
}

/// The identity of the window a permit is bound to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BgWindow {
    /// The window handle value.
    pub hwnd: isize,
    /// Owning process id.
    pub pid: u32,
    /// Owning process start time (unix ms), so a reused id or handle is not
    /// taken for the game.
    pub start_ms: u64,
}

/// Packs a client point into the `lParam` of a mouse message (`y << 16 | x`).
/// `None` when a coordinate is negative or above [`MAX_CLIENT`].
pub fn pack_point(x: i32, y: i32) -> Option<isize> {
    if !(0..=MAX_CLIENT).contains(&x) || !(0..=MAX_CLIENT).contains(&y) {
        return None;
    }
    Some(((y as isize) << 16) | (x as isize))
}

/// Why a permit could not be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermitError {
    /// The client size is not positive or exceeds [`MAX_CLIENT`].
    ClientSize,
    /// The point is outside `0..width` x `0..height`.
    PointOutsideClient,
}

/// Single-use permission to send one step to one window at one client point.
/// Not clonable; the only constructor consumes a hardware [`StartPress`].
///
/// ```compile_fail
/// let _ = dd_ui::bgmsg::BgPermit {
///     step: dd_ui::bgmsg::ProbeStep::Hover,
///     window: todo!(),
///     x: 1, y: 1,
///     press_at: std::time::Instant::now(),
/// };
/// ```
#[derive(Debug)]
pub struct BgPermit {
    step: ProbeStep,
    window: BgWindow,
    x: i32,
    y: i32,
    press_at: Instant,
}

impl BgPermit {
    /// Consumes a hardware press. `client` is the window's client size in the
    /// coordinate space of the messages; `point` must lie inside it.
    pub fn from_press(
        press: StartPress,
        step: ProbeStep,
        window: BgWindow,
        point: (i32, i32),
        client: (i32, i32),
    ) -> Result<BgPermit, PermitError> {
        Self::at(press.at(), step, window, point, client)
    }

    fn at(
        press_at: Instant,
        step: ProbeStep,
        window: BgWindow,
        point: (i32, i32),
        client: (i32, i32),
    ) -> Result<BgPermit, PermitError> {
        let (w, h) = client;
        if !(1..=MAX_CLIENT).contains(&w) || !(1..=MAX_CLIENT).contains(&h) {
            return Err(PermitError::ClientSize);
        }
        let (x, y) = point;
        if !(0..w).contains(&x) || !(0..h).contains(&y) {
            return Err(PermitError::PointOutsideClient);
        }
        Ok(BgPermit {
            step,
            window,
            x,
            y,
            press_at,
        })
    }

    /// What this permit may send.
    pub fn step(&self) -> ProbeStep {
        self.step
    }

    /// The bound window.
    pub fn window(&self) -> BgWindow {
        self.window
    }

    /// The client point.
    pub fn point(&self) -> (i32, i32) {
        (self.x, self.y)
    }
}

/// A failed hand-over of one message to the OS (`code` = the OS error).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PostError {
    pub code: u32,
}

/// Crate-private seal for [`Poster`]: nothing outside dd-ui can implement it.
pub(crate) mod sealed {
    pub trait Sealed {}
}

/// Hands one message to the OS. Sealed and crate-private: the only real
/// implementation is `win32::bgpost`'s poster, which computes the message
/// number and flags itself from the [`ProbeMessage`] (so no caller can post
/// anything else); tests use mocks.
pub(crate) trait Poster: sealed::Sealed {
    /// Queues one message for `window`. `Ok` only means "queued".
    fn post(&mut self, window: &BgWindow, m: ProbeMessage, lparam: isize) -> Result<(), PostError>;
}

/// Why the witness refuses the next message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The stop chord was seen or the STOP file exists (unknown = present).
    StopRequested,
    /// The handle no longer belongs to the bound process (or is gone).
    WindowChanged,
    /// The window is hidden or minimized.
    WindowNotReady,
    /// The game came to the front: the user may be using it now.
    GameInFront,
    /// The real mouse cursor is over the game window: a game that reads the
    /// real cursor would act on the user's pointer (design T-B1).
    CursorOverGame,
    /// Any other named reason from the caller.
    Other(&'static str),
}

/// The caller's live view of the world, asked before every message.
pub trait Witness {
    /// The clock (a mock in tests).
    fn now(&self) -> Instant;
    /// Waits (a mock in tests).
    fn sleep(&mut self, d: Duration);
    /// `Ok` only if every precondition still holds for `window`.
    fn check(&mut self, window: &BgWindow) -> Result<(), Refusal>;
}

/// Why [`send`] stopped.
#[derive(Debug, PartialEq, Eq)]
pub enum SendError {
    /// The permit is older than [`PERMIT_TTL`] (or the clock went backwards):
    /// nothing was posted.
    Expired,
    /// The witness refused before message number `at` of the script.
    Refused {
        at: usize,
        why: Refusal,
        posted: Vec<ProbeMessage>,
    },
    /// The OS refused message number `at`.
    Post {
        at: usize,
        err: PostError,
        posted: Vec<ProbeMessage>,
        /// A button-down was queued and its button-up could not be.
        up_failed: bool,
    },
}

/// What a finished script did.
#[derive(Debug, PartialEq, Eq)]
pub struct SendReport {
    /// The messages handed to the OS, in order.
    pub posted: Vec<ProbeMessage>,
}

/// Posts a button-up if a button-down went out and no up followed, whatever
/// the exit path (return, error, panic).
struct Session<'a, P: Poster> {
    poster: &'a mut P,
    window: BgWindow,
    lparam: isize,
    posted: Vec<ProbeMessage>,
    down: bool,
}

impl<P: Poster> Session<'_, P> {
    fn post(&mut self, m: ProbeMessage) -> Result<(), PostError> {
        self.poster.post(&self.window, m, self.lparam)?;
        self.posted.push(m);
        match m {
            ProbeMessage::Down => self.down = true,
            ProbeMessage::Up => self.down = false,
            ProbeMessage::Move => {}
        }
        Ok(())
    }

    /// Releases a pending down (one attempt). Returns whether a release was
    /// needed and failed.
    fn release(&mut self) -> bool {
        if !self.down {
            return false;
        }
        // One attempt only: never retried, never left pending.
        self.down = false;
        let m = ProbeMessage::Up;
        match self.poster.post(&self.window, m, self.lparam) {
            Ok(()) => {
                self.posted.push(m);
                false
            }
            Err(_) => true,
        }
    }

    /// Ends the session: release, then hand back what was posted and whether
    /// the release failed.
    fn finish(&mut self) -> (Vec<ProbeMessage>, bool) {
        let up_failed = self.release();
        (std::mem::take(&mut self.posted), up_failed)
    }
}

impl<P: Poster> Drop for Session<'_, P> {
    fn drop(&mut self) {
        // The panic and early-return net: a down is never left pending.
        let _ = self.release();
    }
}

/// Sends the permit's script, consuming the permit. Before every message
/// except a release the `witness` is asked; a release after a posted down is
/// always attempted. Stops at the first refusal or OS failure.
pub(crate) fn send(
    permit: BgPermit,
    poster: &mut impl Poster,
    witness: &mut impl Witness,
) -> Result<SendReport, SendError> {
    let now = witness.now();
    if now
        .checked_duration_since(permit.press_at)
        .is_none_or(|age| age > PERMIT_TTL)
    {
        return Err(SendError::Expired);
    }
    // The constructor checked the range.
    let Some(lparam) = pack_point(permit.x, permit.y) else {
        return Err(SendError::Expired);
    };
    let mut s = Session {
        poster,
        window: permit.window,
        lparam,
        posted: Vec::new(),
        down: false,
    };
    let script = permit.step.script();
    for (i, &m) in script.iter().enumerate() {
        match m {
            ProbeMessage::Up => {
                // Hold time, then the release: never conditional.
                witness.sleep(CLICK_HOLD);
                if let Err(err) = s.post(m) {
                    let (posted, up_failed) = s.finish();
                    return Err(SendError::Post {
                        at: i,
                        err,
                        posted,
                        // `finish` made one more release attempt.
                        up_failed,
                    });
                }
            }
            ProbeMessage::Move | ProbeMessage::Down => {
                if let Err(why) = witness.check(&permit.window) {
                    let (posted, _) = s.finish();
                    return Err(SendError::Refused { at: i, why, posted });
                }
                if let Err(err) = s.post(m) {
                    let (posted, up_failed) = s.finish();
                    return Err(SendError::Post {
                        at: i,
                        err,
                        posted,
                        up_failed,
                    });
                }
                if m == ProbeMessage::Move && script.len() > 1 {
                    witness.sleep(HOVER_SETTLE);
                }
            }
        }
    }
    let (posted, _) = s.finish();
    Ok(SendReport { posted })
}

/// A console control event (the numbers the console handler receives).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CtrlEvent {
    CtrlC,
    CtrlBreak,
    Close,
    Logoff,
    Shutdown,
    Other,
}

impl CtrlEvent {
    pub(crate) fn from_code(code: u32) -> Self {
        match code {
            0 => CtrlEvent::CtrlC,
            1 => CtrlEvent::CtrlBreak,
            2 => CtrlEvent::Close,
            5 => CtrlEvent::Logoff,
            6 => CtrlEvent::Shutdown,
            _ => CtrlEvent::Other,
        }
    }
}

/// How long the console handler may hold a close/logoff/shutdown event so
/// that a pending button-up goes out first (the system ends the process
/// after a few seconds anyway).
pub(crate) const CTRL_CLOSE_WAIT: Duration = Duration::from_secs(1);

/// The refusal for a script whose console control handler could not be
/// installed (review L32: pure, so the polarity is tested on every OS). A
/// script without it could not be stopped by Ctrl+C or a closing console.
pub(crate) fn console_refusal(handler_installed: bool) -> Option<Refusal> {
    if handler_installed {
        None
    } else {
        Some(Refusal::Other("console_handler_not_installed"))
    }
}

/// Stop flag set from the console handler thread while a script runs, and the
/// "script finished" flag the handler waits for (design review B2: Ctrl+C,
/// Ctrl+Break or closing the console must not leave a button down).
#[derive(Debug)]
pub(crate) struct CtrlStop {
    stop: std::sync::atomic::AtomicBool,
    done: std::sync::atomic::AtomicBool,
}

impl CtrlStop {
    /// No script running (`done`), no stop requested.
    pub(crate) const fn new() -> Self {
        CtrlStop {
            stop: std::sync::atomic::AtomicBool::new(false),
            done: std::sync::atomic::AtomicBool::new(true),
        }
    }

    /// A script starts.
    pub(crate) fn begin(&self) {
        use std::sync::atomic::Ordering::SeqCst;
        self.stop.store(false, SeqCst);
        self.done.store(false, SeqCst);
    }

    /// The script is over (its release, if needed, already went out).
    pub(crate) fn finish(&self) {
        self.done.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub(crate) fn stop_requested(&self) -> bool {
        self.stop.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The handler's decision. Ctrl+C and Ctrl+Break set the stop flag and are
    /// reported as handled (the process is not killed in the middle of a
    /// script). Close, logoff and shutdown set the flag and block up to
    /// `max_wait` until the script finished, then report handled. Anything
    /// else is not ours.
    pub(crate) fn on_event(&self, ev: CtrlEvent, max_wait: Duration) -> bool {
        use std::sync::atomic::Ordering::SeqCst;
        match ev {
            CtrlEvent::CtrlC | CtrlEvent::CtrlBreak => {
                self.stop.store(true, SeqCst);
                true
            }
            CtrlEvent::Close | CtrlEvent::Logoff | CtrlEvent::Shutdown => {
                self.stop.store(true, SeqCst);
                let t = Instant::now();
                while !self.done.load(SeqCst) && t.elapsed() < max_wait {
                    std::thread::sleep(Duration::from_millis(5));
                }
                true
            }
            CtrlEvent::Other => false,
        }
    }
}

/// A witness that refuses once the console handler asked to stop.
pub(crate) struct StopGuarded<'a, W: Witness> {
    pub(crate) inner: &'a mut W,
    pub(crate) stop: &'a CtrlStop,
}

impl<W: Witness> Witness for StopGuarded<'_, W> {
    fn now(&self) -> Instant {
        self.inner.now()
    }

    fn sleep(&mut self, d: Duration) {
        self.inner.sleep(d);
    }

    fn check(&mut self, window: &BgWindow) -> Result<(), Refusal> {
        if self.stop.stop_requested() {
            return Err(Refusal::StopRequested);
        }
        self.inner.check(window)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const WIN: BgWindow = BgWindow {
        hwnd: 0x1234,
        pid: 77,
        start_ms: 1_000,
    };

    #[derive(Default)]
    struct Mock {
        log: Vec<(u32, usize, isize)>,
        fail_on: Option<u32>,
        fail_up: bool,
        panic_on_up: bool,
    }
    impl sealed::Sealed for Mock {}
    impl Poster for Mock {
        fn post(&mut self, w: &BgWindow, m: ProbeMessage, lp: isize) -> Result<(), PostError> {
            assert_eq!(*w, WIN);
            let (msg, wp) = (m.code(), m.wparam());
            if self.fail_up && msg == MSG_LBUTTON_UP {
                return Err(PostError { code: 5 });
            }
            if self.panic_on_up && msg == MSG_LBUTTON_UP {
                // Once only: a second panic while unwinding would abort.
                self.panic_on_up = false;
                panic!("poster blew up");
            }
            if self.fail_on == Some(msg) {
                return Err(PostError { code: 1400 });
            }
            self.log.push((msg, wp, lp));
            Ok(())
        }
    }

    struct Wit {
        t0: Instant,
        offset: Cell<Duration>,
        checks: usize,
        refuse_at_check: Option<(usize, Refusal)>,
        slept: Vec<Duration>,
    }
    impl Wit {
        fn new() -> Self {
            Wit {
                t0: Instant::now(),
                offset: Cell::new(Duration::ZERO),
                checks: 0,
                refuse_at_check: None,
                slept: Vec::new(),
            }
        }
    }
    impl Witness for Wit {
        fn now(&self) -> Instant {
            self.t0 + self.offset.get()
        }
        fn sleep(&mut self, d: Duration) {
            self.slept.push(d);
        }
        fn check(&mut self, _w: &BgWindow) -> Result<(), Refusal> {
            self.checks += 1;
            match self.refuse_at_check {
                Some((n, why)) if n == self.checks => Err(why),
                _ => Ok(()),
            }
        }
    }

    fn permit(w: &Wit, step: ProbeStep, pt: (i32, i32)) -> BgPermit {
        BgPermit::at(w.t0, step, WIN, pt, (1280, 720)).unwrap()
    }

    #[test]
    fn only_three_messages_with_the_expected_numbers() {
        let all = [ProbeMessage::Move, ProbeMessage::Down, ProbeMessage::Up];
        let codes: Vec<u32> = all.iter().map(|m| m.code()).collect();
        assert_eq!(codes, vec![0x0200, 0x0201, 0x0202]);
        assert_eq!(ProbeMessage::Down.wparam(), 1);
        assert_eq!(ProbeMessage::Move.wparam(), 0);
        assert_eq!(ProbeMessage::Up.wparam(), 0);
        assert_eq!(ProbeStep::Hover.script(), &[ProbeMessage::Move]);
        assert_eq!(
            ProbeStep::Click.script(),
            &[ProbeMessage::Move, ProbeMessage::Down, ProbeMessage::Up]
        );
    }

    #[test]
    fn points_pack_into_the_low_and_high_word_and_range_is_checked() {
        assert_eq!(pack_point(10, 20), Some((20 << 16) | 10));
        assert_eq!(pack_point(0, 0), Some(0));
        assert_eq!(pack_point(MAX_CLIENT, MAX_CLIENT), Some(0x7FFF_7FFF));
        assert_eq!(pack_point(-1, 5), None);
        assert_eq!(pack_point(5, -1), None);
        assert_eq!(pack_point(MAX_CLIENT + 1, 5), None);
        assert_eq!(pack_point(5, MAX_CLIENT + 1), None);
    }

    #[test]
    fn a_permit_needs_a_point_inside_a_valid_client() {
        let t = Instant::now();
        let mk = |pt, c| BgPermit::at(t, ProbeStep::Hover, WIN, pt, c).map(|_| ());
        assert_eq!(mk((0, 0), (1280, 720)), Ok(()));
        assert_eq!(mk((1279, 719), (1280, 720)), Ok(()));
        assert_eq!(
            mk((1280, 10), (1280, 720)),
            Err(PermitError::PointOutsideClient)
        );
        assert_eq!(
            mk((10, 720), (1280, 720)),
            Err(PermitError::PointOutsideClient)
        );
        assert_eq!(
            mk((-1, 10), (1280, 720)),
            Err(PermitError::PointOutsideClient)
        );
        assert_eq!(mk((0, 0), (0, 720)), Err(PermitError::ClientSize));
        assert_eq!(mk((0, 0), (1280, -3)), Err(PermitError::ClientSize));
        assert_eq!(mk((0, 0), (40_000, 720)), Err(PermitError::ClientSize));
    }

    #[test]
    fn a_hover_posts_exactly_one_move_and_no_button() {
        let mut w = Wit::new();
        let mut p = Mock::default();
        let r = send(permit(&w, ProbeStep::Hover, (640, 360)), &mut p, &mut w).unwrap();
        assert_eq!(r.posted, vec![ProbeMessage::Move]);
        assert_eq!(p.log, vec![(0x0200, 0, (360 << 16) | 640)]);
        assert_eq!(w.checks, 1);
        assert!(w.slept.is_empty());
    }

    #[test]
    fn a_click_posts_move_down_up_in_order_with_the_button_flag() {
        let mut w = Wit::new();
        let mut p = Mock::default();
        let r = send(permit(&w, ProbeStep::Click, (1007, 115)), &mut p, &mut w).unwrap();
        assert_eq!(
            r.posted,
            vec![ProbeMessage::Move, ProbeMessage::Down, ProbeMessage::Up]
        );
        let lp = (115 << 16) | 1007;
        assert_eq!(
            p.log,
            vec![(0x0200, 0, lp), (0x0201, 1, lp), (0x0202, 0, lp)]
        );
        // Checked before the move and before the down, never before the up.
        assert_eq!(w.checks, 2);
        assert_eq!(w.slept, vec![HOVER_SETTLE, CLICK_HOLD]);
    }

    #[test]
    fn an_old_permit_posts_nothing() {
        let mut w = Wit::new();
        let mut p = Mock::default();
        let perm = permit(&w, ProbeStep::Hover, (1, 1));
        w.offset.set(PERMIT_TTL + Duration::from_millis(1));
        assert_eq!(send(perm, &mut p, &mut w), Err(SendError::Expired));
        assert!(p.log.is_empty());
        // A press that is in the future of the clock is refused too.
        let late = BgPermit::at(
            w.t0 + Duration::from_secs(500),
            ProbeStep::Hover,
            WIN,
            (1, 1),
            (1280, 720),
        )
        .unwrap();
        assert_eq!(send(late, &mut p, &mut w), Err(SendError::Expired));
        assert!(p.log.is_empty());
    }

    #[test]
    fn the_exact_ttl_is_still_valid() {
        let mut w = Wit::new();
        let mut p = Mock::default();
        let perm = permit(&w, ProbeStep::Hover, (1, 1));
        w.offset.set(PERMIT_TTL);
        assert!(send(perm, &mut p, &mut w).is_ok());
    }

    #[test]
    fn every_refusal_before_the_first_message_posts_nothing() {
        for why in [
            Refusal::StopRequested,
            Refusal::WindowChanged,
            Refusal::WindowNotReady,
            Refusal::GameInFront,
            Refusal::Other("x"),
        ] {
            let mut w = Wit::new();
            w.refuse_at_check = Some((1, why));
            let mut p = Mock::default();
            let e = send(permit(&w, ProbeStep::Click, (5, 5)), &mut p, &mut w).unwrap_err();
            assert_eq!(
                e,
                SendError::Refused {
                    at: 0,
                    why,
                    posted: vec![]
                }
            );
            assert!(p.log.is_empty(), "{why:?} must post nothing");
        }
    }

    #[test]
    fn a_refusal_before_the_down_leaves_only_the_move_and_no_button() {
        let mut w = Wit::new();
        w.refuse_at_check = Some((2, Refusal::GameInFront));
        let mut p = Mock::default();
        let e = send(permit(&w, ProbeStep::Click, (5, 5)), &mut p, &mut w).unwrap_err();
        assert_eq!(
            e,
            SendError::Refused {
                at: 1,
                why: Refusal::GameInFront,
                posted: vec![ProbeMessage::Move]
            }
        );
        assert_eq!(p.log.len(), 1);
        assert_eq!(p.log[0].0, MSG_MOUSE_MOVE);
    }

    #[test]
    fn the_up_is_posted_even_when_the_world_changes_after_the_down() {
        // The witness would refuse at a third check; the up is not checked.
        let mut w = Wit::new();
        w.refuse_at_check = Some((3, Refusal::StopRequested));
        let mut p = Mock::default();
        let r = send(permit(&w, ProbeStep::Click, (5, 5)), &mut p, &mut w).unwrap();
        assert_eq!(r.posted.last(), Some(&ProbeMessage::Up));
        assert_eq!(p.log.last().map(|m| m.0), Some(MSG_LBUTTON_UP));
    }

    #[test]
    fn a_failed_move_posts_nothing_else() {
        let mut w = Wit::new();
        let mut p = Mock {
            fail_on: Some(MSG_MOUSE_MOVE),
            ..Mock::default()
        };
        let e = send(permit(&w, ProbeStep::Click, (5, 5)), &mut p, &mut w).unwrap_err();
        assert_eq!(
            e,
            SendError::Post {
                at: 0,
                err: PostError { code: 1400 },
                posted: vec![],
                up_failed: false
            }
        );
        assert!(p.log.is_empty());
    }

    #[test]
    fn a_failed_down_posts_no_up_and_holds_nothing() {
        let mut w = Wit::new();
        let mut p = Mock {
            fail_on: Some(MSG_LBUTTON_DOWN),
            ..Mock::default()
        };
        let e = send(permit(&w, ProbeStep::Click, (5, 5)), &mut p, &mut w).unwrap_err();
        assert!(matches!(
            e,
            SendError::Post {
                at: 1,
                up_failed: false,
                ..
            }
        ));
        // Only the move reached the poster: no button was ever down.
        assert_eq!(p.log.len(), 1);
    }

    #[test]
    fn a_failed_up_is_reported_as_a_possibly_held_button() {
        let mut w = Wit::new();
        let mut p = Mock {
            fail_up: true,
            ..Mock::default()
        };
        let e = send(permit(&w, ProbeStep::Click, (5, 5)), &mut p, &mut w).unwrap_err();
        assert!(matches!(
            e,
            SendError::Post {
                at: 2,
                up_failed: true,
                ..
            }
        ));
    }

    #[test]
    fn a_panic_during_the_hold_still_releases_the_button() {
        struct HoldPanics(Wit);
        impl Witness for HoldPanics {
            fn now(&self) -> Instant {
                self.0.now()
            }
            fn sleep(&mut self, d: Duration) {
                if d == CLICK_HOLD {
                    panic!("witness blew up during the hold");
                }
                self.0.slept.push(d);
            }
            fn check(&mut self, w: &BgWindow) -> Result<(), Refusal> {
                self.0.check(w)
            }
        }
        let w0 = Wit::new();
        let perm = permit(&w0, ProbeStep::Click, (5, 5));
        let mut p = Mock::default();
        let mut w = HoldPanics(w0);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = send(perm, &mut p, &mut w);
        }));
        assert!(r.is_err());
        let sent: Vec<u32> = p.log.iter().map(|m| m.0).collect();
        assert_eq!(sent, vec![MSG_MOUSE_MOVE, MSG_LBUTTON_DOWN, MSG_LBUTTON_UP]);
    }

    #[test]
    fn a_poster_that_panics_once_on_the_up_gets_one_release_attempt() {
        let mut w = Wit::new();
        let mut p = Mock {
            panic_on_up: true,
            ..Mock::default()
        };
        let perm = permit(&w, ProbeStep::Click, (5, 5));
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = send(perm, &mut p, &mut w);
        }));
        assert!(r.is_err());
        // Move and down went out; the up panicked once, then the guard's
        // single release attempt got through.
        let sent: Vec<u32> = p.log.iter().map(|m| m.0).collect();
        assert_eq!(sent, vec![MSG_MOUSE_MOVE, MSG_LBUTTON_DOWN, MSG_LBUTTON_UP]);
    }

    #[test]
    fn a_permit_is_made_from_a_hardware_press_only_and_is_used_once() {
        let press = StartPress::for_test(Instant::now());
        let permit = BgPermit::from_press(press, ProbeStep::Hover, WIN, (3, 4), (1280, 720))
            .expect("point inside");
        assert_eq!(permit.step(), ProbeStep::Hover);
        assert_eq!(permit.window(), WIN);
        assert_eq!(permit.point(), (3, 4));
        // `send` takes the permit by value: a second send does not compile.
        let mut w = Wit::new();
        w.t0 = Instant::now();
        let mut p = Mock::default();
        assert!(send(permit, &mut p, &mut w).is_ok());
    }

    #[test]
    fn console_events_map_and_decide() {
        assert_eq!(CTRL_CLOSE_WAIT, Duration::from_secs(1));
        // Review L32: only an installed handler lets a script go on.
        assert_eq!(console_refusal(true), None);
        assert_eq!(
            console_refusal(false),
            Some(Refusal::Other("console_handler_not_installed"))
        );
        assert_eq!(CtrlEvent::from_code(0), CtrlEvent::CtrlC);
        assert_eq!(CtrlEvent::from_code(1), CtrlEvent::CtrlBreak);
        assert_eq!(CtrlEvent::from_code(2), CtrlEvent::Close);
        assert_eq!(CtrlEvent::from_code(5), CtrlEvent::Logoff);
        assert_eq!(CtrlEvent::from_code(6), CtrlEvent::Shutdown);
        assert_eq!(CtrlEvent::from_code(3), CtrlEvent::Other);
        let c = CtrlStop::new();
        assert!(!c.stop_requested());
        assert!(!c.on_event(CtrlEvent::Other, Duration::ZERO));
        assert!(!c.stop_requested(), "an unknown event is not a stop");
        c.begin();
        assert!(c.on_event(CtrlEvent::CtrlC, Duration::ZERO));
        assert!(c.stop_requested());
        c.begin();
        assert!(!c.stop_requested(), "begin clears the flag");
        assert!(c.on_event(CtrlEvent::CtrlBreak, Duration::ZERO));
        assert!(c.stop_requested());
    }

    #[test]
    fn close_waits_for_the_script_to_finish_but_only_up_to_the_limit() {
        let c = CtrlStop::new();
        c.begin();
        // Nobody finishes: the wait ends at the limit.
        let t = Instant::now();
        assert!(c.on_event(CtrlEvent::Close, Duration::from_millis(40)));
        assert!(t.elapsed() >= Duration::from_millis(40));
        assert!(c.stop_requested());
        // The script finishes while the handler waits: it returns early.
        let c = std::sync::Arc::new(CtrlStop::new());
        c.begin();
        let c2 = std::sync::Arc::clone(&c);
        let h = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            c2.finish();
        });
        let t = Instant::now();
        assert!(c.on_event(CtrlEvent::Shutdown, Duration::from_secs(5)));
        assert!(t.elapsed() < Duration::from_secs(2));
        h.join().unwrap();
        // No script running: no wait at all.
        let c = CtrlStop::new();
        let t = Instant::now();
        assert!(c.on_event(CtrlEvent::Logoff, Duration::from_secs(5)));
        assert!(t.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn a_stop_during_the_hold_still_posts_the_up_and_nothing_after_the_down() {
        // Ctrl+C arrives after the down went out: the script ends with a release.
        struct StopsAtHold<'a>(Wit, &'a CtrlStop);
        impl Witness for StopsAtHold<'_> {
            fn now(&self) -> Instant {
                self.0.now()
            }
            fn sleep(&mut self, d: Duration) {
                if d == CLICK_HOLD {
                    self.1.on_event(CtrlEvent::CtrlC, Duration::ZERO);
                }
            }
            fn check(&mut self, w: &BgWindow) -> Result<(), Refusal> {
                self.0.check(w)
            }
        }
        let stop = CtrlStop::new();
        stop.begin();
        let w0 = Wit::new();
        let perm = permit(&w0, ProbeStep::Click, (5, 5));
        let mut inner = StopsAtHold(w0, &stop);
        let mut guarded = StopGuarded {
            inner: &mut inner,
            stop: &stop,
        };
        let mut p = Mock::default();
        let r = send(perm, &mut p, &mut guarded).unwrap();
        assert_eq!(r.posted.last(), Some(&ProbeMessage::Up));
        assert_eq!(p.log.len(), 3);
        // A stop before the first message posts nothing.
        let w0 = Wit::new();
        let perm = permit(&w0, ProbeStep::Click, (5, 5));
        let mut inner = StopsAtHold(w0, &stop);
        let mut guarded = StopGuarded {
            inner: &mut inner,
            stop: &stop,
        };
        let mut p = Mock::default();
        let e = send(perm, &mut p, &mut guarded).unwrap_err();
        assert!(matches!(
            e,
            SendError::Refused {
                at: 0,
                why: Refusal::StopRequested,
                ..
            }
        ));
        assert!(p.log.is_empty());
    }
}
