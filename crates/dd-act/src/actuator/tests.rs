//! Negative and positive tests of the Actuator's own checks. Every negative
//! test also asserts that **no event** reached the sink. Mutation notes:
//! each test names the check it pins; deleting that check in `execute`
//! makes it fail.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dd_core::{
    Action, LegalAction, Observation, Phase, RankedAction, Screen, StateClock, enforce_legal_at,
};
use dd_ui::control::{InputEvent, MouseButton};

use super::*;
use crate::geometry::{ClientGeometry, ScreenRect};
use crate::host::{BadgeProof, ScreenRead, WindowFacts};
use crate::plan::{SkillInfo, SkillSide};
use crate::target::{Dd1Layout, Own, SubScreen, TargetId, TestLayout};

const PID: u32 = 4242;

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

struct FakeConsent(AtomicBool);
impl StartConsent for FakeConsent {
    fn granted(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

struct FakeHost {
    window: Mutex<Result<WindowFacts, String>>,
    idle: Mutex<Option<Duration>>,
    at: Mutex<Option<u32>>,
}
impl Host for FakeHost {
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
    events: Mutex<Vec<InputEvent>>,
    fail_up: AtomicBool,
    fail_down: AtomicBool,
}
impl Sink for Rec {
    fn send(&self, ev: InputEvent) -> Result<(), Refusal> {
        self.events.lock().unwrap().push(ev);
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
    }
}

struct Fx {
    act: Actuator,
    clock: StateClock,
    stop: Arc<FakeStop>,
    consent: Arc<FakeConsent>,
    host: Arc<FakeHost>,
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
        let consent = Arc::new(FakeConsent(AtomicBool::new(true)));
        let host = Arc::new(FakeHost {
            window: Mutex::new(Ok(window())),
            idle: Mutex::new(Some(Duration::from_secs(120))),
            at: Mutex::new(Some(PID)),
        });
        let screen = Arc::new(FakeScreen(Mutex::new(None)));
        let badges = Arc::new(FakeBadges(Mutex::new(Vec::new()), AtomicBool::new(false)));
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let stop_path =
            std::env::temp_dir().join(format!("dd-act-test-{}-{n}-STOP", std::process::id()));
        let act = Actuator::for_test(
            Deps {
                layout,
                host: host.clone(),
                screen: screen.clone(),
                badges: badges.clone(),
                consent: consent.clone(),
                stop: stop.clone(),
                stop_file: StopFile::new(stop_path.clone()),
                clock: clock.watch(),
            },
            test_cfg(),
        );
        let fx = Fx {
            act,
            clock,
            stop,
            consent,
            host,
            screen,
            badges,
            rec: Rec::default(),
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
            ctx,
            advice_pct: pct,
            slot: Some(1),
        }
    }

    fn run(&self, r: &ClickRequest<'_>) -> Result<ClickReport, Refusal> {
        self.act.execute(r, &self.rec)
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
    // a path under a regular file cannot be examined: not "not found"
    let f = std::env::temp_dir().join(format!("dd-act-notdir-{}", std::process::id()));
    std::fs::write(&f, b"x").expect("file");
    let sf = StopFile::new(f.join("STOP"));
    assert!(sf.present());
    let _ = std::fs::remove_file(&f);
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
    fx.act.execute(&req, &sink).expect("outer click");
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
    let mut r = fx.req(&l, &ctx, Some(100));
    r.slot = Some(0);
    fx.refused(&r, Refusal::ProfileZero);
    r.slot = None;
    fx.refused(&r, Refusal::NoSlot);
    r.slot = Some(1);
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
    fx.consent.0.store(false, Ordering::SeqCst);
    fx.refused(&fx.req(&l, &ctx, Some(100)), Refusal::NoConsent);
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
    assert_eq!(fx.act.execute(&req, &sink), Err(Refusal::PointOutside));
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
    assert_eq!(fx.act.execute(&req, &sink), Err(Refusal::NotForeground));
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
}
