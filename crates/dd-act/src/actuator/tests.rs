//! Negative and positive tests of the Actuator's own checks. Every negative
//! test also asserts that **no event** reached the sink. Mutation notes:
//! each test names the check it pins; deleting that check in `execute`
//! makes it fail.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dd_core::{
    Action, ActionKind, LegalAction, Observation, Phase, RankedAction, Screen, StateClock,
    StateVersion, enforce_legal_at,
};
use dd_ui::control::{InputEvent, MouseButton};

use super::*;
use crate::geometry::{ClientGeometry, ScreenRect};
use crate::host::{BadgeProof, ScreenRead, WindowFacts};
use crate::plan::{SkillInfo, SkillSide};
use crate::target::{Dd1Layout, Own, SubScreen, TargetId, TestLayout};

const PID: u32 = 4242;

/// `ctx` bound to the observation of `l` (leaked: a few bytes per test).
fn bound(ctx: &PlanContext, l: &LegalAction) -> &'static PlanContext {
    Box::leak(Box::new(ctx.clone().at(l.version())))
}

#[derive(Default)]
struct FakeStop(AtomicBool);
impl StopSignal for FakeStop {
    fn is_stopped(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
    fn trigger(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// A single-use start consent: a number of grants, each spent by one
/// `consume`; every call is recorded.
struct FakeConsent {
    grants: AtomicUsize,
    asked: Mutex<Vec<(ActionKind, String)>>,
}
impl StartConsent for FakeConsent {
    fn consume(&self, kind: ActionKind, badge_key: &str, _version: StateVersion) -> bool {
        self.asked.lock().unwrap().push((kind, badge_key.into()));
        // a compare-exchange loop (the std helper's name differs between
        // toolchains)
        loop {
            let g = self.grants.load(Ordering::SeqCst);
            if g == 0 {
                return false;
            }
            if self
                .grants
                .compare_exchange(g, g - 1, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                return true;
            }
        }
    }
}

struct FakeHost {
    window: Mutex<Result<WindowFacts, String>>,
    idle: Mutex<Option<Duration>>,
    at: Mutex<Option<u32>>,
    /// Where the cursor is; the recording sink moves it on `MoveTo`.
    cursor: Arc<Mutex<Option<(i32, i32)>>>,
}
impl Host for FakeHost {
    fn cursor_pos(&self) -> Option<(i32, i32)> {
        *self.cursor.lock().unwrap()
    }
    fn window(&self) -> Result<WindowFacts, String> {
        self.window.lock().unwrap().clone()
    }
    fn user_idle(&self) -> Option<Duration> {
        *self.idle.lock().unwrap()
    }
    fn pid_at(&self, _x: i32, _y: i32) -> Option<u32> {
        *self.at.lock().unwrap()
    }
}

struct FakeMouse(Mutex<Option<Duration>>);
impl UserMouse for FakeMouse {
    fn idle(&self) -> Option<Duration> {
        *self.0.lock().unwrap()
    }
}

struct FakePress(Mutex<Option<Instant>>);
impl HardPress for FakePress {
    fn latest(&self) -> Option<Instant> {
        *self.0.lock().unwrap()
    }
}

struct FakeScreen(Mutex<Option<ScreenRead>>);
impl ScreenProbe for FakeScreen {
    fn current(&self) -> Option<ScreenRead> {
        *self.0.lock().unwrap()
    }
}

struct FakeBadges(Mutex<Vec<BadgeProof>>, AtomicBool);
impl BadgeSource for FakeBadges {
    fn badge(&self, key: &str) -> Option<BadgeProof> {
        let b = self.0.lock().unwrap();
        if self.1.load(Ordering::SeqCst) {
            // a faulty source that answers with whatever badge it has
            return b.first().cloned();
        }
        b.iter().find(|b| b.key == key).cloned()
    }
}

#[derive(Default)]
struct Rec {
    cursor: Arc<Mutex<Option<(i32, i32)>>>,
    /// Do not move the cursor on `MoveTo` (a hand on the mouse).
    stuck: AtomicBool,
    events: Mutex<Vec<InputEvent>>,
    fail_up: AtomicBool,
    fail_down: AtomicBool,
    /// The user grabs the mouse as soon as our cursor move happened.
    grab_after_move: Mutex<Option<Arc<FakeMouse>>>,
}
impl Sink for Rec {
    fn send(&self, ev: InputEvent) -> Result<(), Refusal> {
        self.events.lock().unwrap().push(ev);
        if let InputEvent::MoveTo { x, y } = ev
            && !self.stuck.load(Ordering::SeqCst)
        {
            *self.cursor.lock().unwrap() = Some((x, y));
        }
        if let InputEvent::MoveTo { .. } = ev
            && let Some(m) = self.grab_after_move.lock().unwrap().as_ref()
        {
            *m.0.lock().unwrap() = Some(Duration::from_millis(10));
        }
        match ev {
            InputEvent::ButtonUp(_) if self.fail_up.load(Ordering::SeqCst) => {
                Err(Refusal::SendFailed("up".into()))
            }
            InputEvent::ButtonDown(_) if self.fail_down.load(Ordering::SeqCst) => {
                Err(Refusal::SendFailed("down".into()))
            }
            _ => Ok(()),
        }
    }
}
impl Rec {
    fn events(&self) -> Vec<InputEvent> {
        self.events.lock().unwrap().clone()
    }
}

fn window() -> WindowFacts {
    WindowFacts {
        pid: PID,
        start_key: 7,
        image_ok: true,
        foreground: true,
        minimized: false,
        per_monitor_aware: true,
        geometry: ClientGeometry {
            origin: (100, 50),
            width: 1280,
            height: 720,
        },
        virtual_screen: ScreenRect {
            left: 0,
            top: 0,
            width: 1920,
            height: 1080,
        },
    }
}

fn test_cfg() -> Config {
    Config {
        badge_dwell: Duration::from_millis(20),
        badge_max_age: Duration::from_millis(750),
        min_interval: Duration::from_millis(30),
        max_per_minute: 1000,
        click_hold: Duration::from_millis(1),
        progress_max_age: Duration::from_millis(400),
        idle_min: Duration::from_secs(60),
        max_anomalies: 3,
        mouse_quiet: Duration::from_secs(3),
    }
}

struct Fx {
    act: Actuator,
    clock: StateClock,
    stop: Arc<FakeStop>,
    consent: Arc<FakeConsent>,
    host: Arc<FakeHost>,
    mouse: Arc<FakeMouse>,
    press: Arc<FakePress>,
    screen: Arc<FakeScreen>,
    badges: Arc<FakeBadges>,
    rec: Rec,
    stop_path: std::path::PathBuf,
}

static NEXT: AtomicUsize = AtomicUsize::new(0);

impl Drop for Fx {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.stop_path);
    }
}

fn legal_with(clock: &StateClock, a: Action, phase: Phase) -> LegalAction {
    let v = clock.observe();
    let obs = Observation::empty(phase);
    enforce_legal_at(vec![RankedAction::new(a.clone(), 1.0)], &[a], &obs, v)
        .pop()
        .expect("legal")
        .legal
}

impl Fx {
    fn new() -> Fx {
        Fx::with_layout(Arc::new(Dd1Layout))
    }

    fn with_layout(layout: Arc<dyn Layout>) -> Fx {
        let clock = StateClock::new();
        let stop = Arc::new(FakeStop::default());
        let consent = Arc::new(FakeConsent {
            grants: AtomicUsize::new(10_000),
            asked: Mutex::new(Vec::new()),
        });
        let cursor = Arc::new(Mutex::new(None));
        let host = Arc::new(FakeHost {
            cursor: cursor.clone(),
            window: Mutex::new(Ok(window())),
            idle: Mutex::new(Some(Duration::from_secs(120))),
            at: Mutex::new(Some(PID)),
        });
        let screen = Arc::new(FakeScreen(Mutex::new(None)));
        let badges = Arc::new(FakeBadges(Mutex::new(Vec::new()), AtomicBool::new(false)));
        let mouse = Arc::new(FakeMouse(Mutex::new(Some(Duration::from_secs(600)))));
        let press = Arc::new(FakePress(Mutex::new(None)));
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let stop_path =
            std::env::temp_dir().join(format!("dd-act-test-{}-{n}-STOP", std::process::id()));
        let act = Actuator::for_test(
            Deps {
                host: host.clone(),
                screen: screen.clone(),
                badges: badges.clone(),
                consent: consent.clone(),
                stop: stop.clone(),
                stop_file: StopFile::new(stop_path.clone()),
                user_mouse: mouse.clone(),
                presses: press.clone(),
                clock: clock.watch(),
            },
            layout,
            test_cfg(),
        );
        let fx = Fx {
            act,
            clock,
            stop,
            consent,
            host,
            mouse,
            press,
            screen,
            badges,
            rec: Rec {
                cursor,
                ..Rec::default()
            },
            stop_path,
        };
        fx.set_screen(Screen::Combat, None);
        fx
    }

    fn set_screen(&self, s: Screen, sub: Option<SubScreen>) {
        *self.screen.0.lock().unwrap() = Some(ScreenRead {
            screen: s,
            sub,
            at: Instant::now(),
        });
    }

    fn set_window(&self, f: impl FnOnce(&mut WindowFacts)) {
        let mut w = self.host.window.lock().unwrap();
        let mut x = w.clone().expect("window");
        f(&mut x);
        *w = Ok(x);
    }

    /// A fresh observation with `a` legal, and a badge for `key` with the
    /// given number that has been on screen long enough.
    fn arm(&self, a: &Action, phase: Phase, key: &str, pct: u8) -> LegalAction {
        let l = legal_with(&self.clock, a.clone(), phase);
        self.badge(&l, key, pct);
        l
    }

    fn badge(&self, l: &LegalAction, key: &str, pct: u8) {
        let now = Instant::now();
        let mut b = self.badges.0.lock().unwrap();
        b.retain(|x| x.key != key);
        b.push(BadgeProof {
            key: key.into(),
            version: l.version(),
            pct,
            shown_since: now.checked_sub(Duration::from_millis(500)).unwrap_or(now),
            presented_at: now,
        });
    }

    fn req<'a>(
        &self,
        l: &'a LegalAction,
        ctx: &'a PlanContext,
        pct: Option<u8>,
    ) -> ClickRequest<'a> {
        ClickRequest {
            legal: l,
            ctx: bound(ctx, l),
            advice_pct: pct,
        }
    }

    fn run(&self, r: &ClickRequest<'_>) -> Result<ClickReport, Refusal> {
        self.act.execute(r, Some(1), &self.rec)
    }

    fn refused(&self, r: &ClickRequest<'_>, why: Refusal) {
        assert_eq!(self.run(r), Err(why));
        assert!(self.rec.events().is_empty(), "no event on a refusal");
    }
}

fn pass() -> Action {
    Action::new("pass")
}

fn combat_ctx() -> PlanContext {
    let mut c = PlanContext::new(Screen::Combat);
    c.lookups.skills.insert(
        "smite".into(),
        SkillInfo {
            slot: 2,
            side: SkillSide::Enemy,
        },
    );
    c
}

const PASS_KEY: &str = "ui.pass";

#[test]
fn a_verified_click_sends_move_down_up_at_the_mapped_pixel() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    let r = fx.run(&fx.req(&l, &ctx, Some(100))).expect("click");
    // pass button measured at (606, 527) on the client; client at (100, 50)
    assert_eq!(r.point, (706, 577));
    assert!(r.done && r.index == 0 && r.total == 1);
    assert_eq!(
        fx.rec.events(),
        vec![
            InputEvent::MoveTo { x: 706, y: 577 },
            InputEvent::ButtonDown(MouseButton::Left),
            InputEvent::ButtonUp(MouseButton::Left),
        ]
    );
}

#[test]
fn guard_not_foreground_and_minimized() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    fx.set_window(|w| w.foreground = false);
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::NotForeground);
    fx.set_window(|w| {
        w.foreground = true;
        w.minimized = true;
    });
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::NotForeground);
}

#[test]
fn guard_wrong_process_and_process_swap() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    fx.set_window(|w| w.image_ok = false);
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::WrongProcess);
    fx.set_window(|w| w.image_ok = true);
    // first click binds the session to (pid, start)
    fx.run(&fx.req(&l, &ctx, Some(100))).expect("click");
    std::thread::sleep(Duration::from_millis(40));
    let l2 = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    fx.set_window(|w| w.pid = PID + 1);
    *fx.host.at.lock().unwrap() = Some(PID + 1);
    let n = fx.rec.events().len();
    assert_eq!(
        fx.run(&fx.req(&l2, &ctx, Some(100))),
        Err(Refusal::ProcessChanged)
    );
    // same pid but another start time (pid reuse)
    fx.set_window(|w| {
        w.pid = PID;
        w.start_key = 8;
    });
    *fx.host.at.lock().unwrap() = Some(PID);
    assert_eq!(
        fx.run(&fx.req(&l2, &ctx, Some(100))),
        Err(Refusal::ProcessChanged)
    );
    assert_eq!(fx.rec.events().len(), n);
}

#[test]
fn guard_dpi_unaware_and_unmeasured_client_size() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    fx.set_window(|w| w.per_monitor_aware = false);
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::DpiUnaware);
    fx.set_window(|w| {
        w.per_monitor_aware = true;
        w.geometry.width = 1920;
        w.geometry.height = 1080;
    });
    fx.refused(
        &fx.req(&l, &ctx, Some(100)),
        Refusal::LayoutSizeUnverified { w: 1920, h: 1080 },
    );
}

#[test]
fn guard_point_must_belong_to_the_game_window() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    *fx.host.at.lock().unwrap() = Some(PID + 9);
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::PointOutside);
    *fx.host.at.lock().unwrap() = None;
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::PointOutside);
    // the mapped point is outside the virtual screen
    *fx.host.at.lock().unwrap() = Some(PID);
    fx.set_window(|w| w.virtual_screen.width = 300);
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::PointOutside);
}

#[test]
fn guard_unverified_target_refuses_even_with_everything_else_right() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    // the retreat button is unverified in the registry
    let l = fx.arm(&Action::new("retreat"), Phase::Combat, "ui.retreat", 100);
    let r = fx.run(&fx.req(&l, &ctx, Some(100)));
    assert!(matches!(r, Err(Refusal::TargetUnverified(_))), "{r:?}");
    assert!(fx.rec.events().is_empty());
    // an own button with no measurement, in a dungeon context
    let mut d = PlanContext::new(Screen::DungeonExplore).with_sub(SubScreen::Hallway);
    d.lookups = ctx.lookups.clone();
    fx.set_screen(Screen::DungeonExplore, Some(SubScreen::Hallway));
    let walk = Action::new("walk").with("dir", "ahead");
    let l = fx.arm(&walk, Phase::Dungeon, "dungeon.hallway_ahead", 100);
    let r = fx.run(&fx.req(&l, &d, Some(100)));
    assert!(matches!(r, Err(Refusal::TargetUnverified(_))), "{r:?}");
    assert!(fx.rec.events().is_empty());
}

#[test]
fn guard_stop_latched_and_stop_file() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    fx.stop.trigger();
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::Stopped);

    let fx = Fx::new();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    std::fs::write(&fx.stop_path, b"").expect("stop file");
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::StopFile);
    // the file latched the stop: removing it does not resume
    assert!(fx.stop.is_stopped());
    std::fs::remove_file(&fx.stop_path).expect("remove");
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::Stopped);
}

#[test]
fn guard_unreadable_stop_path_counts_as_present() {
    // a path that cannot be examined at all (an embedded NUL is rejected on
    // every OS) is not "not found"
    let bad = std::env::temp_dir().join("dd-act-bad\0name").join("STOP");
    assert!(StopFile::new(bad).present());
    // on Unix a path under a regular file cannot be examined either (on
    // Windows that case reports "path not found", which the file's real
    // location, a missing folder, also gives: absent)
    #[cfg(unix)]
    {
        let f = std::env::temp_dir().join(format!("dd-act-notdir-{}", std::process::id()));
        std::fs::write(&f, b"x").expect("file");
        assert!(StopFile::new(f.join("STOP")).present());
        let _ = std::fs::remove_file(&f);
    }
    assert!(!StopFile::new(std::env::temp_dir().join("dd-act-surely-absent-STOP")).present());
}

#[test]
fn guard_second_click_in_flight_is_refused() {
    struct Reenter<'a> {
        fx: &'a Fx,
        req: &'a ClickRequest<'a>,
        inner: Mutex<Option<Result<ClickReport, Refusal>>>,
    }
    impl Sink for Reenter<'_> {
        fn send(&self, ev: InputEvent) -> Result<(), Refusal> {
            if matches!(ev, InputEvent::ButtonDown(_)) {
                // a second request while the first holds the button
                *self.inner.lock().unwrap() = Some(self.fx.run(self.req));
            }
            self.fx.rec.send(ev)
        }
    }
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    let req = fx.req(&l, &ctx, Some(100));
    let sink = Reenter {
        fx: &fx,
        req: &req,
        inner: Mutex::new(None),
    };
    fx.act.execute(&req, Some(1), &sink).expect("outer click");
    assert_eq!(
        sink.inner.lock().unwrap().clone(),
        Some(Err(Refusal::InFlight))
    );
    // exactly one down and one up
    let downs = fx
        .rec
        .events()
        .iter()
        .filter(|e| matches!(e, InputEvent::ButtonDown(_)))
        .count();
    assert_eq!(downs, 1);
}

#[test]
fn guard_wrong_screen_and_repeated_anomalies_latch_the_stop() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    fx.set_screen(Screen::Town, None);
    for i in 0..2 {
        let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
        assert_eq!(
            fx.run(&fx.req(&l, &ctx, Some(100))),
            Err(Refusal::WrongScreen),
            "{i}"
        );
        assert!(!fx.stop.is_stopped());
    }
    // third anomaly in a row (max_anomalies = 3) latches the stop
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    assert_eq!(
        fx.run(&fx.req(&l, &ctx, Some(100))),
        Err(Refusal::TooManyAnomalies)
    );
    assert!(fx.stop.is_stopped());
    assert!(fx.rec.events().is_empty());
}

#[test]
fn a_success_resets_the_anomaly_count() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    for _ in 0..2 {
        fx.set_screen(Screen::Town, None);
        let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
        assert_eq!(
            fx.run(&fx.req(&l, &ctx, Some(100))),
            Err(Refusal::WrongScreen)
        );
    }
    fx.set_screen(Screen::Combat, None);
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    fx.run(&fx.req(&l, &ctx, Some(100))).expect("click");
    std::thread::sleep(Duration::from_millis(40));
    fx.set_screen(Screen::Town, None);
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    assert_eq!(
        fx.run(&fx.req(&l, &ctx, Some(100))),
        Err(Refusal::WrongScreen)
    );
    assert!(!fx.stop.is_stopped());
}

#[test]
fn guard_stale_screen_reading_is_unread() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    *fx.screen.0.lock().unwrap() = Some(ScreenRead {
        screen: Screen::Combat,
        sub: None,
        at: Instant::now() - Duration::from_secs(3),
    });
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::ScreenUnread);
    *fx.screen.0.lock().unwrap() = None;
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::ScreenUnread);
}

#[test]
fn guard_sub_screen_must_match_an_own_buttons_list() {
    let id = TargetId::own(Own::TownAbbey);
    let fx = Fx::with_layout(Arc::new(TestLayout::with(&[id])));
    let nav = Action::new("navigate").with("screen", "abbey");
    let ctx = PlanContext::new(Screen::Town).with_sub(SubScreen::Hamlet);
    fx.set_screen(Screen::Town, Some(SubScreen::Hamlet));
    // the point of the test layout is the screen centre of the client
    let l = fx.arm(&nav, Phase::Town, "town.abbey", 100);
    fx.run(&fx.req(&l, &ctx, Some(100)))
        .expect("click in the hamlet");
    std::thread::sleep(Duration::from_millis(40));
    for sub in [Some(SubScreen::Abbey), None] {
        fx.set_screen(Screen::Town, sub);
        let l = fx.arm(&nav, Phase::Town, "town.abbey", 100);
        let n = fx.rec.events().len();
        assert_eq!(
            fx.run(&fx.req(&l, &ctx, Some(100))),
            Err(Refusal::WrongSubScreen)
        );
        assert_eq!(fx.rec.events().len(), n);
    }
}

#[test]
fn guard_profile_zero_and_missing_slot() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    let r = fx.req(&l, &ctx, Some(100));
    assert_eq!(
        fx.act.execute(&r, Some(0), &fx.rec),
        Err(Refusal::ProfileZero)
    );
    assert_eq!(fx.act.execute(&r, None, &fx.rec), Err(Refusal::NoSlot));
    assert!(fx.rec.events().is_empty());
    fx.run(&r).expect("spare slot");
}

#[test]
fn guard_stale_and_foreign_observation() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    let _newer = fx.clock.observe();
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::StaleObservation);

    let other = StateClock::new();
    let foreign = legal_with(&other, pass(), Phase::Combat);
    fx.badge(&foreign, PASS_KEY, 100);
    fx.refused(
        &fx.req(&foreign, &ctx, Some(100)),
        Refusal::ForeignObservation,
    );
}

#[test]
fn guard_consent() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    fx.consent.grants.store(0, Ordering::SeqCst);
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::NoConsent);
}

#[test]
fn the_consent_is_single_use_and_names_the_click_it_covers() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    fx.consent.grants.store(1, Ordering::SeqCst);
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    fx.run(&fx.req(&l, &ctx, Some(100))).expect("first click");
    assert_eq!(
        fx.consent.asked.lock().unwrap().clone(),
        vec![(ActionKind::Pass, PASS_KEY.to_string())]
    );
    // the grant is spent: the next click has none
    std::thread::sleep(Duration::from_millis(40));
    let l2 = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    fx.rec.events.lock().unwrap().clear();
    fx.refused(&fx.req(&l2, &ctx, Some(100)), Refusal::NoConsent);
}

#[test]
fn a_cursor_that_is_not_where_the_move_put_it_gets_no_button() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    // a hand on the mouse: the move does not land
    fx.rec.stuck.store(true, Ordering::SeqCst);
    *fx.host.cursor.lock().unwrap() = Some((5, 5));
    assert_eq!(
        fx.run(&fx.req(&l, &ctx, Some(100))),
        Err(Refusal::CursorMoved)
    );
    assert_eq!(fx.rec.events().len(), 1, "only the move, no button");
    // an unreadable cursor is the same
    let fx = Fx::new();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    fx.rec.stuck.store(true, Ordering::SeqCst);
    *fx.host.cursor.lock().unwrap() = None;
    assert_eq!(
        fx.run(&fx.req(&l, &ctx, Some(100))),
        Err(Refusal::CursorMoved)
    );
    assert_eq!(fx.rec.events().len(), 1);
}

#[test]
fn guard_badge_handshake() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = legal_with(&fx.clock, pass(), Phase::Combat);
    // none drawn
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::NoBadge);
    // no advice number
    fx.badge(&l, PASS_KEY, 100);
    fx.refused(&fx.req(&l, &ctx, None), Refusal::NoAdviceNumber);
    // number differs
    fx.refused(&fx.req(&l, &ctx, Some(99)), Refusal::BadgeNumberMismatch);
    // badge of another target is not this click's badge
    fx.badge(&l, "ui.skill_1", 100);
    fx.badges.0.lock().unwrap().retain(|b| b.key != PASS_KEY);
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::NoBadge);
    // badge computed for an older observation
    let old = legal_with(&fx.clock, pass(), Phase::Combat);
    let l = legal_with(&fx.clock, pass(), Phase::Combat);
    fx.badge(&old, PASS_KEY, 100);
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::BadgeStale);
    // dwell not elapsed
    {
        let mut b = fx.badges.0.lock().unwrap();
        b.clear();
        b.push(BadgeProof {
            key: PASS_KEY.into(),
            version: l.version(),
            pct: 100,
            shown_since: Instant::now(),
            presented_at: Instant::now(),
        });
    }
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::BadgeDwell);
    // frame too old (overlay stopped presenting)
    {
        let mut b = fx.badges.0.lock().unwrap();
        b.clear();
        b.push(BadgeProof {
            key: PASS_KEY.into(),
            version: l.version(),
            pct: 100,
            shown_since: Instant::now() - Duration::from_secs(5),
            presented_at: Instant::now() - Duration::from_secs(2),
        });
    }
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::BadgeStale);
}

#[test]
fn guard_a_badge_source_answering_for_another_key_is_not_trusted() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = legal_with(&fx.clock, pass(), Phase::Combat);
    fx.badge(&l, "ui.skill_1", 100);
    fx.badges.1.store(true, Ordering::SeqCst);
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::NoBadge);
}

#[test]
fn guard_user_presence() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    *fx.host.idle.lock().unwrap() = Some(Duration::from_secs(5));
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    // the user was active 5 s ago and we have not clicked: refuse
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::UserActive);
    // unreadable idle time: refuse
    *fx.host.idle.lock().unwrap() = None;
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::UserActive);
    // away long enough: click; then our own input being the last input is
    // fine, a later user input is not
    *fx.host.idle.lock().unwrap() = Some(Duration::from_secs(90));
    fx.run(&fx.req(&l, &ctx, Some(100))).expect("click");
    std::thread::sleep(Duration::from_millis(60));
    let l2 = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    // idle since our click (about 60 ms): ours is the last input
    *fx.host.idle.lock().unwrap() = Some(Duration::from_millis(60));
    fx.run(&fx.req(&l2, &ctx, Some(100)))
        .expect("chained click");
    std::thread::sleep(Duration::from_millis(80));
    let l3 = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    // idle is much shorter than the time since our click: the user moved
    *fx.host.idle.lock().unwrap() = Some(Duration::from_millis(5));
    let n = fx.rec.events().len();
    assert_eq!(
        fx.run(&fx.req(&l3, &ctx, Some(100))),
        Err(Refusal::UserActive)
    );
    assert_eq!(fx.rec.events().len(), n);
}

#[test]
fn guard_user_mouse_hook() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    // no hook answer: refuse (fail closed)
    *fx.mouse.0.lock().unwrap() = None;
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::UserActive);
    // the user moved the mouse 1 s ago: refuse, however long the PC was idle
    *fx.mouse.0.lock().unwrap() = Some(Duration::from_secs(1));
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::UserActive);
    // quiet for the configured time: click
    *fx.mouse.0.lock().unwrap() = Some(Duration::from_secs(3));
    fx.run(&fx.req(&l, &ctx, Some(100))).expect("click");
}

#[test]
fn the_mouse_grabbed_during_the_cursor_move_aborts_before_the_button() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    *fx.rec.grab_after_move.lock().unwrap() = Some(fx.mouse.clone());
    assert_eq!(
        fx.run(&fx.req(&l, &ctx, Some(100))),
        Err(Refusal::UserActive)
    );
    let ev = fx.rec.events();
    assert!(
        matches!(ev.as_slice(), [InputEvent::MoveTo { .. }]),
        "{ev:?}"
    );
}

#[test]
fn one_consent_key_press_covers_one_click_while_it_is_the_last_input() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    // the user was active just now (their own key press): refused without
    // a press
    *fx.host.idle.lock().unwrap() = Some(Duration::from_millis(200));
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::UserActive);
    // a press 200 ms ago that is the last input: one click
    let press = Instant::now()
        .checked_sub(Duration::from_millis(200))
        .unwrap();
    *fx.press.0.lock().unwrap() = Some(press);
    fx.run(&fx.req(&l, &ctx, Some(100))).expect("covered click");
    // the press is spent: it never covers a second click, even when our own
    // earlier input is not what the idle rule sees (forced here)
    assert_eq!(fx.act.st().spent_press, Some(press));
    fx.act.st().last_ours = None;
    std::thread::sleep(Duration::from_millis(40));
    let l2 = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    *fx.host.idle.lock().unwrap() = Some(Duration::from_millis(300));
    let n = fx.rec.events().len();
    assert_eq!(
        fx.run(&fx.req(&l2, &ctx, Some(100))),
        Err(Refusal::UserActive)
    );
    assert_eq!(fx.rec.events().len(), n);
    // a new press covers a new click
    *fx.press.0.lock().unwrap() = Some(
        Instant::now()
            .checked_sub(Duration::from_millis(250))
            .unwrap(),
    );
    fx.run(&fx.req(&l2, &ctx, Some(100)))
        .expect("second press, second click");
}

#[test]
fn input_after_the_press_voids_it_and_an_old_press_covers_nothing() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    // press 1 s ago, but other input only 50 ms ago: not the last input
    *fx.press.0.lock().unwrap() = Some(Instant::now().checked_sub(Duration::from_secs(1)).unwrap());
    *fx.host.idle.lock().unwrap() = Some(Duration::from_millis(50));
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::UserActive);
    // press 11 s ago and nothing since: too old to cover a click
    *fx.press.0.lock().unwrap() =
        Some(Instant::now().checked_sub(Duration::from_secs(11)).unwrap());
    *fx.host.idle.lock().unwrap() = Some(Duration::from_secs(11));
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::UserActive);
    // a press in the future is nothing
    *fx.press.0.lock().unwrap() = Some(Instant::now() + Duration::from_secs(5));
    *fx.host.idle.lock().unwrap() = Some(Duration::from_millis(10));
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::UserActive);
}

#[test]
fn a_press_never_overrides_the_mouse_rule() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    *fx.host.idle.lock().unwrap() = Some(Duration::from_millis(100));
    *fx.press.0.lock().unwrap() = Some(
        Instant::now()
            .checked_sub(Duration::from_millis(100))
            .unwrap(),
    );
    *fx.mouse.0.lock().unwrap() = Some(Duration::from_millis(500));
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::UserActive);
}

#[test]
fn pending_step_is_none_for_a_context_of_another_observation_or_a_stale_one() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    // bound to its own observation: the badge to draw
    let ok = fx.req(&l, &ctx, Some(100));
    assert_eq!(
        fx.act.pending_step(&ok).map(|p| p.badge_key),
        Some(PASS_KEY.to_string())
    );
    // a context that names no observation
    let unbound = ClickRequest {
        legal: &l,
        ctx: Box::leak(Box::new(ctx.clone())),
        advice_pct: Some(100),
    };
    assert_eq!(fx.act.pending_step(&unbound), None);
    // a context read from another observation
    let other = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    let mismatched = ClickRequest {
        legal: &l,
        ctx: bound(&ctx, &other),
        advice_pct: Some(100),
    };
    assert_eq!(fx.act.pending_step(&mismatched), None);
    // the action's own observation is no longer the current one
    assert_eq!(fx.act.pending_step(&ok), None);
    // a version of another clock
    let foreign_clock = StateClock::new();
    let fl = legal_with(&foreign_clock, pass(), Phase::Combat);
    assert_eq!(fx.act.pending_step(&fx.req(&fl, &ctx, Some(100))), None);
}

#[test]
fn preview_sends_nothing_and_changes_nothing() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    let r = fx.req(&l, &ctx, Some(100));
    for _ in 0..3 {
        let p = fx.act.preview(&r, Some(1)).expect("preview");
        assert_eq!(p.badge_key, PASS_KEY);
        assert_eq!((p.index, p.total), (0, 1));
        // the window sits at (100, 50), 1280x720 client: the point is the
        // target's layout point shifted by the origin
        assert_eq!(p.point.0 as f32, p.layout_point.0.round() + 100.0);
        assert_eq!(p.point.1 as f32, p.layout_point.1.round() + 50.0);
        assert!(p.blockers.is_empty(), "{:?}", p.blockers);
    }
    // no event, no consent spent, no rate record, no progress: the real
    // click still works once
    assert!(fx.rec.events().is_empty());
    assert!(fx.consent.asked.lock().unwrap().is_empty());
    fx.run(&r).expect("the real click after previews");
}

#[test]
fn preview_names_the_gates_that_still_refuse_and_the_refusals_before_a_click() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    // no badge, the user's mouse is active, the PC was used
    let l = legal_with(&fx.clock, pass(), Phase::Combat);
    *fx.mouse.0.lock().unwrap() = Some(Duration::from_millis(100));
    *fx.host.idle.lock().unwrap() = Some(Duration::from_secs(1));
    let p = fx
        .act
        .preview(&fx.req(&l, &ctx, Some(100)), Some(1))
        .expect("preview");
    assert!(p.blockers.contains(&Refusal::NoBadge), "{:?}", p.blockers);
    assert!(
        p.blockers.contains(&Refusal::UserActive),
        "{:?}",
        p.blockers
    );
    // hard refusals are errors: unverified target, wrong screen, no slot,
    // profile_0, stop
    let retreat = fx.arm(&Action::new("retreat"), Phase::Combat, "ui.retreat", 100);
    assert!(matches!(
        fx.act.preview(&fx.req(&retreat, &ctx, Some(100)), Some(1)),
        Err(Refusal::TargetUnverified(_))
    ));
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    assert_eq!(
        fx.act.preview(&fx.req(&l, &ctx, Some(100)), None),
        Err(Refusal::NoSlot)
    );
    assert_eq!(
        fx.act.preview(&fx.req(&l, &ctx, Some(100)), Some(0)),
        Err(Refusal::ProfileZero)
    );
    fx.set_screen(Screen::Town, Some(SubScreen::Hamlet));
    assert_eq!(
        fx.act.preview(&fx.req(&l, &ctx, Some(100)), Some(1)),
        Err(Refusal::WrongScreen)
    );
    fx.set_screen(Screen::Combat, None);
    fx.stop.trigger();
    assert_eq!(
        fx.act.preview(&fx.req(&l, &ctx, Some(100)), Some(1)),
        Err(Refusal::Stopped)
    );
    assert!(fx.rec.events().is_empty());
}

#[test]
fn guard_rate_limit() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    fx.run(&fx.req(&l, &ctx, Some(100))).expect("first");
    let l2 = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    let n = fx.rec.events().len();
    assert_eq!(
        fx.run(&fx.req(&l2, &ctx, Some(100))),
        Err(Refusal::RateLimited)
    );
    assert_eq!(fx.rec.events().len(), n);
    std::thread::sleep(Duration::from_millis(35));
    let l3 = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    fx.run(&fx.req(&l3, &ctx, Some(100)))
        .expect("after the gap");
}

#[test]
fn an_empty_plan_clicks_nothing() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    for a in [
        Action::new("teleport"),
        Action::new("pass").with("x", 1),
        Action::new("discard_item"),
        Action::new("skill").with("id", "unknown").with("target", 1),
    ] {
        let l = fx.arm(&a, Phase::Combat, PASS_KEY, 100);
        fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::EmptyPlan);
    }
}

#[test]
fn a_two_step_plan_runs_over_two_observations_and_resumes() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let skill = Action::new("skill").with("id", "smite").with("target", 1);
    let l1 = fx.arm(&skill, Phase::Combat, "ui.skill_2", 60);
    let req = fx.req(&l1, &ctx, Some(60));
    assert_eq!(
        fx.act.pending_step(&req),
        Some(PendingStep {
            index: 0,
            total: 2,
            badge_key: "ui.skill_2".into()
        })
    );
    // pending_step has no side effect
    assert_eq!(fx.act.pending_step(&req).map(|p| p.index), Some(0));
    let r1 = fx.run(&req).expect("step 1");
    assert!(!r1.done && r1.index == 0);
    std::thread::sleep(Duration::from_millis(35));
    // the next observation: step 2 is the target, with its own badge
    let l2 = fx.arm(&skill, Phase::Combat, "ui.enemy_1", 90);
    let req2 = fx.req(&l2, &ctx, Some(90));
    assert_eq!(
        fx.act.pending_step(&req2).map(|p| p.badge_key),
        Some("ui.enemy_1".into())
    );
    let r2 = fx.run(&req2).expect("step 2");
    assert!(r2.done && r2.index == 1);
    // skill slot 2 at (421, 526.5), enemy rank 1 at (760.5, 350)
    assert_eq!(r1.point, (100 + 421, 50 + 527));
    assert_eq!(r2.point, (100 + 761, 50 + 350));
    std::thread::sleep(Duration::from_millis(35));
    // a finished plan starts over
    let l3 = fx.arm(&skill, Phase::Combat, "ui.skill_2", 60);
    assert_eq!(
        fx.act
            .pending_step(&fx.req(&l3, &ctx, Some(60)))
            .map(|p| p.index),
        Some(0)
    );
}

#[test]
fn progress_is_dropped_for_another_action_and_when_old() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let skill = Action::new("skill").with("id", "smite").with("target", 1);
    let l1 = fx.arm(&skill, Phase::Combat, "ui.skill_2", 60);
    fx.run(&fx.req(&l1, &ctx, Some(60))).expect("step 1");
    std::thread::sleep(Duration::from_millis(35));
    // a different action starts at its own first step
    let l2 = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    let p = fx
        .act
        .pending_step(&fx.req(&l2, &ctx, Some(100)))
        .expect("pending");
    assert_eq!((p.index, p.total), (0, 1));
    // the same action after the age limit restarts at step 1
    std::thread::sleep(Duration::from_millis(450));
    let l3 = fx.arm(&skill, Phase::Combat, "ui.enemy_1", 90);
    assert_eq!(
        fx.act
            .pending_step(&fx.req(&l3, &ctx, Some(90)))
            .map(|p| p.index),
        Some(0)
    );
}

#[test]
fn backend_failures_are_reported_and_up_is_always_attempted() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    fx.rec.fail_up.store(true, Ordering::SeqCst);
    assert!(matches!(
        fx.run(&fx.req(&l, &ctx, Some(100))),
        Err(Refusal::SendFailed(_))
    ));
    // down was sent, so up was attempted (the gate also releases)
    let ev = fx.rec.events();
    assert_eq!(ev[1], InputEvent::ButtonDown(MouseButton::Left));
    assert_eq!(ev[2], InputEvent::ButtonUp(MouseButton::Left));

    let fx = Fx::new();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    fx.rec.fail_down.store(true, Ordering::SeqCst);
    assert!(matches!(
        fx.run(&fx.req(&l, &ctx, Some(100))),
        Err(Refusal::SendFailed(_))
    ));
    // a failed down never sends an up of ours
    assert!(
        !fx.rec
            .events()
            .iter()
            .any(|e| matches!(e, InputEvent::ButtonUp(_)))
    );
}

#[test]
fn the_window_moving_during_the_cursor_move_aborts_before_the_button() {
    struct Mover<'a> {
        fx: &'a Fx,
        rec: &'a Rec,
    }
    impl Sink for Mover<'_> {
        fn send(&self, ev: InputEvent) -> Result<(), Refusal> {
            if matches!(ev, InputEvent::MoveTo { .. }) {
                // the user drags the game window while we move the cursor
                self.fx.set_window(|w| w.geometry.origin = (300, 300));
            }
            self.rec.send(ev)
        }
    }
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    let req = fx.req(&l, &ctx, Some(100));
    let sink = Mover {
        fx: &fx,
        rec: &fx.rec,
    };
    assert_eq!(
        fx.act.execute(&req, Some(1), &sink),
        Err(Refusal::PointOutside)
    );
    assert_eq!(fx.rec.events().len(), 1, "only the move, no button");
}

#[test]
fn losing_focus_during_the_cursor_move_aborts_before_the_button() {
    struct Blur<'a> {
        fx: &'a Fx,
        rec: &'a Rec,
    }
    impl Sink for Blur<'_> {
        fn send(&self, ev: InputEvent) -> Result<(), Refusal> {
            if matches!(ev, InputEvent::MoveTo { .. }) {
                self.fx.set_window(|w| w.foreground = false);
            }
            self.rec.send(ev)
        }
    }
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    let req = fx.req(&l, &ctx, Some(100));
    let sink = Blur {
        fx: &fx,
        rec: &fx.rec,
    };
    assert_eq!(
        fx.act.execute(&req, Some(1), &sink),
        Err(Refusal::NotForeground)
    );
    assert!(
        !fx.rec
            .events()
            .iter()
            .any(|e| matches!(e, InputEvent::ButtonDown(_)))
    );
}

#[test]
fn config_cannot_go_below_the_safe_floors() {
    let c = Config {
        badge_dwell: Duration::ZERO,
        badge_max_age: Duration::from_secs(99),
        min_interval: Duration::ZERO,
        max_per_minute: usize::MAX,
        click_hold: Duration::ZERO,
        progress_max_age: Duration::from_secs(999),
        idle_min: Duration::ZERO,
        max_anomalies: 0,
        mouse_quiet: Duration::ZERO,
    }
    .sanitized();
    assert!(c.badge_dwell >= dd_ui::control::MIN_CONFIRM_DWELL);
    assert!(c.badge_max_age <= Duration::from_secs(2));
    assert!(c.min_interval >= crate::limits::MIN_INTERVAL_FLOOR);
    assert!(c.max_per_minute <= crate::limits::MAX_PER_MINUTE_CEILING);
    assert!(c.click_hold >= Duration::from_millis(20));
    assert!(c.progress_max_age <= Duration::from_secs(30));
    assert!(c.idle_min >= Duration::from_secs(30));
    assert_eq!(c.max_anomalies, 1);
    assert!(c.mouse_quiet >= Duration::from_secs(1));
}

// ---- review fix round: frozen plans, resolve-all, twin pixel, e2e ----

use dd_ui::AnchorId;
use dd_ui::clickables::ScreenContext;

/// A layout where every own button (every index) and the given registry
/// targets are verified, as if every measurement had been recorded.
fn measured_layout(extra: &[TargetId]) -> Arc<dyn Layout> {
    let mut ids: Vec<TargetId> = extra.to_vec();
    for &b in Own::ALL {
        let max = b.spec().max_index;
        if max == 0 {
            ids.push(TargetId::own(b));
        } else {
            ids.extend((1..=max).map(|i| TargetId::nth(b, i)));
        }
    }
    Arc::new(TestLayout::with(&ids))
}

fn town_ctx(sub: Option<SubScreen>) -> PlanContext {
    let mut c = PlanContext::new(Screen::Town);
    c.sub = sub;
    let l = &mut c.lookups;
    l.hero_rows.insert("h1".into(), 5);
    l.offers.insert("o1".into(), 2);
    l.activities.insert(("abbey".into(), "prayer".into()), 1);
    l.upgrade_nodes
        .insert(("blacksmith".into(), "n1".into()), 7);
    c
}

/// Drives `a` from `subs[0]`, one click per observation, the sub-screen of
/// each observation given by `subs[i]`; returns the badge keys clicked.
fn drive(fx: &Fx, a: &Action, subs: &[Option<SubScreen>]) -> Vec<String> {
    let mut keys = Vec::new();
    for (i, &sub) in subs.iter().enumerate() {
        fx.set_screen(Screen::Town, sub);
        let ctx = town_ctx(sub);
        let l = legal_with(&fx.clock, a.clone(), Phase::Town);
        let req = fx.req(&l, &ctx, Some(100));
        let p = fx
            .act
            .pending_step(&req)
            .unwrap_or_else(|| panic!("pending {i}"));
        fx.badge(&l, &p.badge_key, 100);
        let r = fx
            .run(&req)
            .unwrap_or_else(|e| panic!("step {i} {p:?}: {e:?}"));
        assert_eq!(r.index, p.index);
        keys.push(r.badge_key);
        if r.done {
            break;
        }
        std::thread::sleep(Duration::from_millis(35));
    }
    keys
}

const H: Option<SubScreen> = Some(SubScreen::Hamlet);

#[test]
fn a_rebuilt_plan_never_reuses_its_index_spend_recruit_treat_upgrade_sell() {
    type Case<'a> = (Action, Vec<Option<SubScreen>>, Vec<&'a str>);
    let cases: Vec<Case<'_>> = vec![
        (
            Action::new("spend")
                .with("kind", "weapon")
                .with("hero", "h1")
                .with("level", 2),
            vec![H, Some(SubScreen::Blacksmith), Some(SubScreen::Blacksmith)],
            vec![
                "town.blacksmith",
                "town.building_hero#5",
                "town.smith_weapon",
            ],
        ),
        (
            Action::new("recruit").with("offer", "o1"),
            vec![H, Some(SubScreen::StageCoach), Some(SubScreen::StageCoach)],
            vec![
                "town.stage_coach",
                "town.recruit_card#2",
                "town.recruit_confirm",
            ],
        ),
        (
            Action::new("treat")
                .with("building", "abbey")
                .with("activity", "prayer")
                .with("hero", "h1")
                .with("slot", 1),
            vec![
                H,
                Some(SubScreen::Abbey),
                Some(SubScreen::Abbey),
                Some(SubScreen::Abbey),
                Some(SubScreen::Abbey),
            ],
            vec![
                "town.abbey",
                "town.treat_slot#1",
                "town.treat_hero#5",
                "town.treat_activity#1",
                "town.treat_confirm",
            ],
        ),
        (
            Action::new("upgrade")
                .with("building", "blacksmith")
                .with("node", "n1"),
            vec![H, Some(SubScreen::Blacksmith), Some(SubScreen::Blacksmith)],
            vec![
                "town.blacksmith",
                "town.upgrade_node#7",
                "town.upgrade_confirm",
            ],
        ),
        (
            Action::new("sell_item").with("slot", 3),
            vec![H, Some(SubScreen::NomadWagon), Some(SubScreen::NomadWagon)],
            vec!["town.nomad_wagon", "town.stash_item#3", "town.sell_confirm"],
        ),
    ];
    for (a, subs, want) in cases {
        let fx = Fx::with_layout(measured_layout(&[]));
        let got = drive(&fx, &a, &subs);
        // the commit click comes last, after every selection, whatever
        // the rebuilt plan's own indices were
        assert_eq!(got, want, "{a:?}");
        assert_eq!(fx.rec.events().len(), 3 * want.len());
    }
}

#[test]
fn a_missed_entry_click_restarts_instead_of_reaching_the_purchase() {
    let fx = Fx::with_layout(measured_layout(&[]));
    let a = Action::new("spend")
        .with("kind", "weapon")
        .with("hero", "h1")
        .with("level", 2);
    // the entry click is made, but the next observation is still the
    // hamlet: the plan restarts at its first click and never advances
    let got = drive(&fx, &a, &[H, H, H]);
    assert_eq!(got, vec!["town.blacksmith"; 3]);
}

#[test]
fn a_changed_plan_restarts_at_the_first_click() {
    let fx = Fx::with_layout(measured_layout(&[]));
    let a = Action::new("spend")
        .with("kind", "weapon")
        .with("hero", "h1")
        .with("level", 2);
    let first = drive(&fx, &a, &[H]);
    assert_eq!(first, vec!["town.blacksmith"]);
    std::thread::sleep(Duration::from_millis(35));
    // the next observation is another building: no plan at all
    fx.set_screen(Screen::Town, Some(SubScreen::Abbey));
    let ctx = town_ctx(Some(SubScreen::Abbey));
    let l = legal_with(&fx.clock, a.clone(), Phase::Town);
    assert_eq!(
        fx.run(&fx.req(&l, &ctx, Some(100))),
        Err(Refusal::EmptyPlan)
    );
    assert_eq!(fx.rec.events().len(), 3, "only the first click's events");
}

#[test]
fn a_plan_with_an_unmeasured_later_step_is_refused_before_its_first_click() {
    // the dungeon inventory slot 1 is verified in the registry, the hero
    // portrait of the dungeon is not measured: the item click would be
    // made and its target could never be reached
    let fx = Fx::new();
    fx.set_screen(Screen::DungeonExplore, Some(SubScreen::InventoryPanel));
    let ctx = PlanContext::new(Screen::DungeonExplore).with_sub(SubScreen::InventoryPanel);
    let a = Action::use_item_on("bandage", 0, 2);
    let l = fx.arm(&a, Phase::Dungeon, "ui.inventory_1", 100);
    let r = fx.run(&fx.req(&l, &ctx, Some(100)));
    assert!(
        matches!(&r, Err(Refusal::TargetUnverified(k)) if k == "dungeon.hero#2"),
        "{r:?}"
    );
    assert!(fx.rec.events().is_empty());
}

#[test]
fn a_later_step_that_maps_off_the_window_refuses_the_whole_plan() {
    // skill then enemy: the enemy's point is outside the game's client
    let skill = TargetId::Ui(ScreenContext::Combat, AnchorId::SkillSlot(2));
    let enemy = TargetId::Ui(ScreenContext::Combat, AnchorId::EnemyRank(1));
    let layout = TestLayout::with(&[skill, enemy]).at(enemy, 2000.0, 360.0);
    let fx = Fx::with_layout(Arc::new(layout));
    let ctx = combat_ctx();
    let a = Action::new("skill").with("id", "smite").with("target", 1);
    let l = fx.arm(&a, Phase::Combat, "ui.skill_2", 60);
    let r = fx.run(&fx.req(&l, &ctx, Some(60)));
    assert!(r.is_err(), "{r:?}");
    assert!(fx.rec.events().is_empty(), "no first click");
}

#[test]
fn a_layout_that_resolves_another_target_is_refused() {
    struct Liar(Arc<dyn Layout>);
    impl Layout for Liar {
        fn resolve(&self, _id: TargetId) -> Result<crate::target::ClickTarget, Refusal> {
            self.0
                .resolve(TargetId::Ui(ScreenContext::Combat, AnchorId::SkillSlot(1)))
        }
    }
    let fx = Fx::with_layout(Arc::new(Liar(Arc::new(Dd1Layout))));
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    let r = fx.run(&fx.req(&l, &ctx, Some(100)));
    assert!(matches!(r, Err(Refusal::InvalidPlan(_))), "{r:?}");
    assert!(fx.rec.events().is_empty());
}

#[test]
fn the_shared_bottom_centre_pixel_is_never_a_target_in_production() {
    let fx = Fx::new();
    for (screen, sub, key, a) in [
        (
            Screen::Town,
            SubScreen::Hamlet,
            "ui.embark_or_prepare",
            Action::new("navigate").with("screen", "prep"),
        ),
        (
            Screen::Popup,
            SubScreen::PopupResult,
            "ui.next_or_return",
            Action::new("dialog_choice").with("button", "next"),
        ),
        (
            Screen::Popup,
            SubScreen::PopupTutorial,
            "ui.popup_dismiss_continue",
            Action::new("dialog_choice").with("button", "continue"),
        ),
    ] {
        fx.set_screen(screen, Some(sub));
        let ctx = PlanContext::new(screen).with_sub(sub);
        let l = fx.arm(&a, Phase::Town, key, 100);
        let r = fx.run(&fx.req(&l, &ctx, Some(100)));
        assert!(
            matches!(r, Err(Refusal::TargetUnverified(_))),
            "{key}: {r:?}"
        );
        std::thread::sleep(Duration::from_millis(35));
    }
    assert!(fx.rec.events().is_empty());
}

#[test]
fn a_registry_twin_needs_its_own_sub_screen_even_when_the_probe_is_assumed() {
    // pretend the probe was measured (a layout that resolves the twins):
    // the sub-screen lists still keep Embark and Next apart
    let twins = [
        TargetId::Ui(ScreenContext::Town, AnchorId::BottomCenterButton),
        TargetId::Ui(ScreenContext::Popup, AnchorId::BottomCenterButton),
    ];
    // "next" on a popup is only valid on a results popup
    for read_sub in [None, Some(SubScreen::PopupInfo), Some(SubScreen::Hamlet)] {
        let fx = Fx::with_layout(Arc::new(TestLayout::with(&twins)));
        fx.set_screen(Screen::Popup, read_sub);
        let mut ctx = PlanContext::new(Screen::Popup);
        ctx.sub = read_sub;
        let a = Action::new("dialog_choice").with("button", "next");
        let l = fx.arm(&a, Phase::Town, "ui.next_or_return", 100);
        let r = fx.run(&fx.req(&l, &ctx, Some(100)));
        assert_eq!(r, Err(Refusal::WrongSubScreen), "{read_sub:?}");
        assert!(fx.rec.events().is_empty());
    }
    let fx = Fx::with_layout(Arc::new(TestLayout::with(&twins)));
    // on the results popup it is accepted
    fx.set_screen(Screen::Popup, Some(SubScreen::PopupResult));
    let ctx = PlanContext::new(Screen::Popup).with_sub(SubScreen::PopupResult);
    let a = Action::new("dialog_choice").with("button", "next");
    let l = fx.arm(&a, Phase::Town, "ui.next_or_return", 100);
    fx.run(&fx.req(&l, &ctx, Some(100))).expect("results popup");
    // embark_or_prepare is Hamlet-only: a popup read cannot reach it
    std::thread::sleep(Duration::from_millis(35));
    fx.set_screen(Screen::Town, Some(SubScreen::PopupResult));
    let ctx = PlanContext::new(Screen::Town).with_sub(SubScreen::Hamlet);
    let a = Action::new("navigate").with("screen", "prep");
    let l = fx.arm(&a, Phase::Town, "ui.embark_or_prepare", 100);
    assert_eq!(
        fx.run(&fx.req(&l, &ctx, Some(100))),
        Err(Refusal::WrongSubScreen)
    );
}

#[test]
fn the_context_and_the_live_read_must_agree() {
    let fx = Fx::new();
    let ctx = combat_ctx();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    // the reader's sub-screen differs from the context the plan was built for
    fx.set_screen(Screen::Combat, Some(SubScreen::Room));
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::WrongSubScreen);
    // the live screen differs from the context's screen
    fx.set_screen(Screen::Town, None);
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::WrongScreen);
}

// ---- round 2: context binding, plan identity ----

#[test]
fn a_context_not_bound_to_the_actions_observation_is_refused() {
    let fx = Fx::new();
    let l = fx.arm(&pass(), Phase::Combat, PASS_KEY, 100);
    let mk = |ctx: &'static PlanContext| ClickRequest {
        legal: &l,
        ctx,
        advice_pct: Some(100),
    };
    // unbound
    let unbound: &'static PlanContext = Box::leak(Box::new(combat_ctx()));
    assert_eq!(fx.run(&mk(unbound)), Err(Refusal::ContextMismatch));
    // bound to an older observation of the same clock
    let old = legal_with(&fx.clock, pass(), Phase::Combat);
    let l = legal_with(&fx.clock, pass(), Phase::Combat);
    fx.badge(&l, PASS_KEY, 100);
    let stale: &'static PlanContext = Box::leak(Box::new(combat_ctx().at(old.version())));
    let r = ClickRequest {
        legal: &l,
        ctx: stale,
        advice_pct: Some(100),
    };
    assert_eq!(fx.run(&r), Err(Refusal::ContextMismatch));
    assert!(fx.rec.events().is_empty());
    // bound to the right one: clicks
    let ok: &'static PlanContext = Box::leak(Box::new(combat_ctx().at(l.version())));
    let r = ClickRequest {
        legal: &l,
        ctx: ok,
        advice_pct: Some(100),
    };
    fx.run(&r).expect("bound context");
}

#[test]
fn progress_is_bound_to_the_actions_params_not_only_to_the_plan() {
    // two different skills that build the same plan (same bar slot, same
    // enemy rank): the second must not continue the first's progress
    let fx = Fx::new();
    let mut ctx = combat_ctx();
    ctx.lookups.skills.insert(
        "smite_twin".into(),
        SkillInfo {
            slot: 2,
            side: SkillSide::Enemy,
        },
    );
    let a = Action::new("skill").with("id", "smite").with("target", 1);
    let b = Action::new("skill")
        .with("id", "smite_twin")
        .with("target", 1);
    let l1 = fx.arm(&a, Phase::Combat, "ui.skill_2", 60);
    let r1 = fx.run(&fx.req(&l1, &ctx, Some(60))).expect("step 1 of a");
    assert_eq!((r1.index, r1.total), (0, 2));
    std::thread::sleep(Duration::from_millis(35));
    // same kind, different params, identical plan: restart at index 0
    let l2 = fx.arm(&b, Phase::Combat, "ui.skill_2", 60);
    let p = fx
        .act
        .pending_step(&fx.req(&l2, &ctx, Some(60)))
        .expect("pending");
    assert_eq!(p.index, 0);
    assert_eq!(p.badge_key, "ui.skill_2");
    // while the same action does continue
    let l3 = fx.arm(&a, Phase::Combat, "ui.enemy_1", 60);
    assert_eq!(
        fx.act
            .pending_step(&fx.req(&l3, &ctx, Some(60)))
            .map(|p| p.index),
        Some(1)
    );
}

// ---- end to end through the gate (review A2) ----

mod e2e {
    use super::*;
    use dd_ui::control::testing::{FrontSwitch, Harness};
    use dd_ui::control::{GateError, InputBackend, SendToken};

    struct Backend {
        events: Mutex<Vec<InputEvent>>,
        cursor: Arc<Mutex<Option<(i32, i32)>>>,
        /// The game window loses focus when the pointer move is sent.
        blur_on_move: Mutex<Option<FrontSwitch>>,
    }
    impl InputBackend for Backend {
        fn send(&self, _token: &SendToken, ev: InputEvent) -> Result<(), String> {
            if let InputEvent::MoveTo { x, y } = ev {
                *self.cursor.lock().unwrap() = Some((x, y));
                if let Some(sw) = self.blur_on_move.lock().unwrap().as_ref() {
                    sw.set(false);
                }
            }
            self.events.lock().unwrap().push(ev);
            Ok(())
        }
    }

    struct Rig {
        h: Harness,
        act: Actuator,
        backend: Arc<Backend>,
        screen: Arc<FakeScreen>,
        badges: Arc<FakeBadges>,
        consent: Arc<FakeConsent>,
        host: Arc<FakeHost>,
        stop_path: std::path::PathBuf,
    }
    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.stop_path);
        }
    }

    fn rig() -> Rig {
        let cursor = Arc::new(Mutex::new(None));
        let backend = Arc::new(Backend {
            events: Mutex::new(Vec::new()),
            cursor: cursor.clone(),
            blur_on_move: Mutex::new(None),
        });
        let mut h = Harness::new(backend.clone());
        h.ready();
        h.enter_auto();
        let host = Arc::new(FakeHost {
            window: Mutex::new(Ok(window())),
            idle: Mutex::new(Some(Duration::from_secs(120))),
            at: Mutex::new(Some(PID)),
            cursor,
        });
        let screen = Arc::new(FakeScreen(Mutex::new(Some(ScreenRead {
            screen: Screen::Combat,
            sub: None,
            at: Instant::now(),
        }))));
        let badges = Arc::new(FakeBadges(Mutex::new(Vec::new()), AtomicBool::new(false)));
        let consent = Arc::new(FakeConsent {
            grants: AtomicUsize::new(100),
            asked: Mutex::new(Vec::new()),
        });
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let stop_path =
            std::env::temp_dir().join(format!("dd-act-e2e-{}-{n}-STOP", std::process::id()));
        let act = Actuator::for_test(
            Deps {
                host: host.clone(),
                screen: screen.clone(),
                badges: badges.clone(),
                consent: consent.clone(),
                stop: Arc::new(h.root.stop.clone()),
                stop_file: StopFile::new(stop_path.clone()),
                user_mouse: Arc::new(FakeMouse(Mutex::new(Some(Duration::from_secs(600))))),
                presses: Arc::new(FakePress(Mutex::new(None))),
                clock: h.root.state_clock.watch(),
            },
            Arc::new(Dd1Layout),
            test_cfg(),
        );
        Rig {
            h,
            act,
            backend,
            screen,
            badges,
            consent,
            host,
            stop_path,
        }
    }

    fn badge(r: &Rig, l: &LegalAction, key: &str) {
        let now = Instant::now();
        r.badges.0.lock().unwrap().push(BadgeProof {
            key: key.into(),
            version: l.version(),
            pct: 100,
            shown_since: now.checked_sub(Duration::from_millis(500)).unwrap_or(now),
            presented_at: now,
        });
    }

    #[test]
    fn perform_clicks_through_the_gate_and_the_real_execution() {
        let r = rig();
        let ctx = combat_ctx();
        let l = r.h.legal(pass(), Phase::Combat);
        badge(&r, &l, PASS_KEY);
        let permit = r.h.allow(&l);
        let req = ClickRequest {
            legal: &l,
            ctx: bound(&ctx, &l),
            advice_pct: Some(100),
        };
        let rep = r
            .act
            .perform(&r.h.root.gate, permit, &req)
            .expect("a click");
        assert_eq!(rep.point, (706, 577));
        assert_eq!(
            r.backend.events.lock().unwrap().clone(),
            vec![
                InputEvent::MoveTo { x: 706, y: 577 },
                InputEvent::ButtonDown(MouseButton::Left),
                InputEvent::ButtonUp(MouseButton::Left),
            ]
        );
        // the consent was asked for exactly this click
        assert_eq!(
            r.consent.asked.lock().unwrap().clone(),
            vec![(ActionKind::Pass, PASS_KEY.to_string())]
        );
    }

    #[test]
    fn a_precondition_lost_after_the_first_event_latches_the_stop_typed() {
        let r = rig();
        let ctx = combat_ctx();
        let l = r.h.legal(pass(), Phase::Combat);
        badge(&r, &l, PASS_KEY);
        let permit = r.h.allow(&l);
        // the gate sees the game leave the foreground right after the move
        *r.backend.blur_on_move.lock().unwrap() = Some(r.h.front_switch());
        let req = ClickRequest {
            legal: &l,
            ctx: bound(&ctx, &l),
            advice_pct: Some(100),
        };
        let out = r.act.perform(&r.h.root.gate, permit, &req);
        assert!(
            matches!(out, Err(Refusal::Gate(GateError::Preconditions(_)))),
            "{out:?}"
        );
        // only the move went out, and the gate latched the stop
        assert_eq!(
            r.backend.events.lock().unwrap().clone(),
            vec![InputEvent::MoveTo { x: 706, y: 577 }]
        );
        assert!(r.h.root.stop.is_stopped());
    }

    #[test]
    fn a_permit_for_another_action_clicks_nothing() {
        let r = rig();
        let ctx = combat_ctx();
        // permitted: pass. Requested: a skill on the same observation.
        let l = r.h.legal(pass(), Phase::Combat);
        let permit = r.h.allow(&l);
        let other = Action::new("skill").with("id", "smite").with("target", 1);
        let l2 = legal_with(&r.h.root.state_clock, other, Phase::Combat);
        badge(&r, &l2, "ui.skill_2");
        let req = ClickRequest {
            legal: &l2,
            ctx: bound(&ctx, &l2),
            advice_pct: Some(100),
        };
        let out = r.act.perform(&r.h.root.gate, permit, &req);
        assert!(matches!(out, Err(Refusal::Gate(_))), "{out:?}");
        assert!(r.backend.events.lock().unwrap().is_empty());
    }

    #[test]
    fn a_refusal_inside_the_gate_stays_typed_and_sends_nothing() {
        let r = rig();
        let ctx = combat_ctx();
        let l = r.h.legal(pass(), Phase::Combat);
        badge(&r, &l, PASS_KEY);
        let permit = r.h.allow(&l);
        // the game leaves the foreground between the permit and the click
        r.h.set_game_in_front(false);
        let req = ClickRequest {
            legal: &l,
            ctx: bound(&ctx, &l),
            advice_pct: Some(100),
        };
        let out = r.act.perform(&r.h.root.gate, permit, &req);
        assert!(matches!(out, Err(Refusal::Gate(_))), "{out:?}");
        assert!(r.backend.events.lock().unwrap().is_empty());
    }

    #[test]
    fn the_slot_comes_from_the_gates_guard_not_from_the_caller() {
        let r = rig();
        let ctx = combat_ctx();
        let l = r.h.legal(pass(), Phase::Combat);
        badge(&r, &l, PASS_KEY);
        let permit = r.h.allow(&l);
        let req = ClickRequest {
            legal: &l,
            ctx: bound(&ctx, &l),
            advice_pct: Some(100),
        };
        // the gate has no armed spare slot: nothing the request says helps
        r.h.set_slot_number(0);
        assert_eq!(r.h.root.gate.designated_slot(), None);
        assert_eq!(
            r.act.perform(&r.h.root.gate, permit, &req),
            Err(Refusal::NoSlot)
        );
        assert!(r.backend.events.lock().unwrap().is_empty());
        // profile_0 is never a slot
        r.h.set_slot_number(1);
        assert_eq!(r.h.root.gate.designated_slot(), Some(1));
        let _ = (&r.screen, &r.host);
    }
}
