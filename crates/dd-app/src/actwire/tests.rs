//! Tests of the wiring. Every safety device is exercised against a
//! recording backend (the real input never exists in a test) and every
//! negative test asserts that **no input event** was recorded. The fake
//! operating system is `dd_ui::control::testing`; the Actuator under test is
//! the production one with its production layout and timing.

use dd_core::{Action, Observation, Phase};
use dd_ui::Catalog;
use dd_ui::control::testing::Harness;
use dd_ui::control::{InputEvent, KindClass};
use dd_ui::model::Highlight;

use super::testing::{self, FakeHost, PID, START_KEY, window};
use super::*;

struct Rig {
    t: testing::TestRig,
    model: HudModel,
    run: RunGate,
    screen_ctx: Context,
    button: Option<PopupButton>,
    drawn: AnchorId,
    show_confirm: bool,
}

fn model_with(anchor: AnchorId, pct: u8) -> HudModel {
    let mut m = HudModel::empty();
    m.badges = Some(vec![Highlight {
        anchor,
        rank: 1,
        prob: Some(f32::from(pct) / 100.0),
        pct: Some(pct),
        badge: true,
    }]);
    m
}

fn rig(mode: ActMode, auto: bool) -> Rig {
    let t = testing::build(mode, auto);
    Rig {
        t,
        model: model_with(AnchorId::SkillSlot(1), 55),
        run: RunGate {
            first_click_ok: true,
            popup_anchor: None,
            identity: Some((PID, START_KEY)),
            party_ok: true,
            hud_visible: true,
            service_alive: true,
        },
        screen_ctx: Context::Combat,
        button: None,
        drawn: AnchorId::SkillSlot(1),
        show_confirm: true,
    }
}

fn skill_action() -> Action {
    Action::new("skill").with("id", "smite").with("target", 1)
}

fn pass_input(pct: u8) -> ActInput {
    let a = Action::new("pass");
    ActInput {
        screen: Screen::Combat,
        sub: None,
        obs: Observation::empty(Phase::Combat),
        legal: vec![a.clone()],
        ranked: vec![RankedAction::new(a, 1.0)],
        lookups: Lookups::default(),
        pcts: vec![("ui.pass".into(), pct)],
        selected_slot: None,
    }
}

fn skill_input(pct: u8) -> ActInput {
    let a = skill_action();
    let mut lookups = Lookups::default();
    lookups.skills.insert(
        "smite".into(),
        SkillInfo {
            slot: 1,
            side: SkillSide::Enemy,
        },
    );
    ActInput {
        screen: Screen::Combat,
        sub: None,
        obs: Observation::empty(Phase::Combat),
        legal: vec![a.clone()],
        ranked: vec![RankedAction::new(a, 1.0)],
        lookups,
        pcts: vec![("ui.skill_1".into(), pct)],
        selected_slot: None,
    }
}

impl Rig {
    /// One frame and one poll, repeated for `ms`.
    fn pump(&mut self, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        loop {
            self.t.remote.beat();
            self.t
                .ctl
                .note_screen(Some((self.screen_ctx, self.button, Instant::now())));
            self.t.ctl.tick(&self.run);
            let confirm = self.show_confirm && self.t.ctl.confirm_pending();
            self.t.ctl.on_frame(&self.model, &[self.drawn], confirm);
            if Instant::now() >= end {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Offers the skill and runs until the confirmation text has been on
    /// screen for longer than the confirm dwell.
    fn reach_confirm(&mut self) {
        self.t.ctl.offer(skill_input(55));
        self.pump(900);
        assert!(
            self.notes().contains(&"act-confirm".to_string()),
            "no confirm request, notes: {:?}",
            self.notes()
        );
    }

    fn notes(&self) -> Vec<String> {
        self.t
            .ctl
            .notes()
            .into_iter()
            .map(|m| m.key.to_string())
            .collect()
    }

    fn events(&self) -> Vec<InputEvent> {
        self.t.backend.events()
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.t.ctl.log_path().unwrap()).unwrap_or_default()
    }

    fn live_gesture_pump(&mut self) {
        let g = self.t.remote.press();
        self.t.ctl.on_gesture(g);
    }
}

fn no_input(r: &Rig) {
    assert_eq!(r.events(), Vec::<InputEvent>::new(), "input was sent");
}

// ---- flags and configuration ------------------------------------------------

#[test]
fn flags_are_off_by_default_and_reject_contradictions() {
    assert_eq!(
        ActFlags::from_switches(false, false, false).unwrap(),
        ActFlags::default()
    );
    assert_eq!(ActFlags::default().mode, ActMode::Off);
    let live = ActFlags::from_switches(true, false, false).unwrap();
    assert_eq!(live.mode, ActMode::Live);
    assert!(!live.auto);
    assert_eq!(
        ActFlags::from_switches(false, true, false).unwrap().mode,
        ActMode::DryRun
    );
    assert!(ActFlags::from_switches(true, true, false).is_err());
    // auto-play is asked for only with the live flag
    assert!(ActFlags::from_switches(false, false, true).is_err());
    assert!(ActFlags::from_switches(false, true, true).is_err());
    assert!(ActFlags::from_switches(true, false, true).unwrap().auto);
}

#[test]
fn the_gate_config_keeps_the_reversible_auto_tier_off() {
    let cfg = gate_config();
    assert!(!cfg.policy().reversible_auto());
    // a tier-2 action (a regular walk) confirms like everything else
    let walk = Action::new("walk").with("room", "regular");
    assert_eq!(
        cfg.policy().classify(&walk, Phase::Dungeon),
        KindClass::AlwaysConfirm
    );
    // irreversible kinds always confirm
    let retreat = Action::new("retreat");
    assert_eq!(
        cfg.policy().classify(&retreat, Phase::Combat),
        KindClass::AlwaysConfirm
    );
}

#[test]
fn a_controller_cannot_be_built_off_or_for_profile_zero() {
    let (h, backend) = Harness::recording();
    let det = h.detach();
    let dir = std::env::temp_dir().join(format!("dd-actwire-x-{}", std::process::id()));
    let mk = |mode, profile| {
        // a fresh fake root per attempt
        let (h2, b2) = Harness::recording();
        let d2 = h2.detach();
        let env = ActEnv {
            host: Arc::new(FakeHost {
                backend: b2,
                window: Mutex::new(Ok(window())),
            }),
            mouse: UserMouseWatch::for_test(Duration::from_secs(300)),
            stop_file: StopFile::new(dir.join("STOP")),
            log_dir: dir.join("logs"),
            profile,
        };
        ActController::new(
            ActFlags { mode, auto: false },
            env,
            LiveParts {
                stop: d2.stop,
                gate: d2.gate,
                clock: d2.clock,
                screen: d2.screen,
                slot: d2.slot,
                reset: d2.reset,
            },
        )
    };
    assert!(mk(ActMode::Off, 1).is_err());
    assert!(mk(ActMode::Live, 0).is_err());
    assert!(mk(ActMode::DryRun, 0).is_err());
    assert!(mk(ActMode::DryRun, 1).is_ok());
    let _ = (det, backend);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn arming_profile_zero_is_refused() {
    let (h, _b) = Harness::recording();
    let det = h.detach();
    let err = arm_spare_slot(&det.slot, Path::new("/nonexistent"), 0).unwrap_err();
    assert!(err.contains("profile_0"), "{err}");
}

// ---- dry run ------------------------------------------------------------------

#[test]
fn dry_run_shows_the_target_and_sends_nothing() {
    let mut r = rig(ActMode::DryRun, false);
    r.t.ctl.offer(skill_input(55));
    r.pump(500);
    let notes = r.notes();
    assert!(notes.contains(&"act-mode-dry-run".to_string()), "{notes:?}");
    assert!(notes.contains(&"act-would-click".to_string()), "{notes:?}");
    let would =
        r.t.ctl
            .notes()
            .into_iter()
            .find(|m| m.key == "act-would-click")
            .unwrap();
    let text = Catalog::english().tr(&would);
    assert!(text.contains("ui.skill_1"), "{text}");
    assert!(text.contains("55"), "{text}");
    no_input(&r);
    // dry-run never moved the gate out of advice mode, never asked it for a
    // request and never consumed a state version for a click
    assert_eq!(r.t.gate.mode(), AssistMode::Advice);
    assert!(!r.t.ctl.confirm_pending());
    assert_eq!(r.t.ctl.clicks(), 0);
    assert!(r.log().contains("\"event\":\"preview\""), "{}", r.log());
    // a hardware key does nothing in dry-run
    r.live_gesture_pump();
    no_input(&r);
}

#[test]
fn dry_run_names_the_gates_that_would_still_refuse() {
    let mut r = rig(ActMode::DryRun, false);
    r.t.ctl.offer(skill_input(55));
    // no badge has been presented yet
    r.t.ctl
        .note_screen(Some((Context::Combat, None, Instant::now())));
    r.t.ctl.tick(&r.run);
    let notes = r.notes();
    assert!(notes.contains(&"act-would-click".to_string()), "{notes:?}");
    assert!(
        notes.contains(&"act-refused-no-badge".to_string()),
        "{notes:?}"
    );
    no_input(&r);
}

#[test]
fn unmeasured_targets_stay_refused_with_a_reason() {
    let mut r = rig(ActMode::DryRun, false);
    // the popup's bottom-centre continue button has no measured pixel
    let input = popup_input(Some(PopupButton::BottomCentre)).unwrap();
    r.t.ctl.offer(input);
    r.screen_ctx = Context::Popup;
    r.pump(200);
    let notes = r.notes();
    assert!(
        notes.iter().any(|n| n.starts_with("act-refused-")),
        "{notes:?}"
    );
    assert!(!notes.contains(&"act-would-click".to_string()), "{notes:?}");
    no_input(&r);
}

#[test]
fn a_retreat_click_is_refused_as_unverified() {
    let mut r = rig(ActMode::DryRun, false);
    let a = Action::new("retreat");
    let mut input = skill_input(55);
    input.legal = vec![a.clone()];
    input.ranked = vec![RankedAction::new(a, 1.0)];
    input.pcts = vec![("ui.retreat".into(), 10)];
    r.t.ctl.offer(input);
    r.pump(200);
    let notes = r.notes();
    assert!(
        notes.contains(&"act-refused-target-unverified".to_string()),
        "{notes:?}"
    );
    no_input(&r);
}

// ---- live: the confirm key ------------------------------------------------------

#[test]
fn a_live_click_needs_the_hardware_confirm_key() {
    let mut r = rig(ActMode::Live, false);
    r.reach_confirm();
    // the gate was moved to single step, nothing was sent yet
    assert_eq!(r.t.gate.mode(), AssistMode::SingleStep);
    no_input(&r);
    r.live_gesture_pump();
    let ev = r.events();
    assert!(
        matches!(ev.first(), Some(InputEvent::MoveTo { .. })),
        "{ev:?}"
    );
    assert!(ev.contains(&InputEvent::ButtonDown(dd_ui::control::MouseButton::Left)));
    assert!(ev.contains(&InputEvent::ButtonUp(dd_ui::control::MouseButton::Left)));
    assert_eq!(r.t.ctl.clicks(), 1);
    assert!(
        r.notes().contains(&"act-clicked".to_string()),
        "{:?}",
        r.notes()
    );
    assert!(r.log().contains("\"event\":\"click\""));
    // the click's decision is spent: nothing more happens without a new one
    let before = r.events().len();
    r.pump(800);
    assert_eq!(r.events().len(), before);
    let g = r.t.remote.press();
    r.t.ctl.on_gesture(g);
    assert_eq!(r.events().len(), before);
}

#[test]
fn injected_confirm_keys_make_no_gesture() {
    let mut r = rig(ActMode::Live, false);
    r.reach_confirm();
    assert_eq!(r.t.remote.press_injected(), 0);
    no_input(&r);
}

#[test]
fn a_press_before_the_request_text_was_shown_confirms_nothing() {
    let mut r = rig(ActMode::Live, false);
    r.show_confirm = false;
    r.t.ctl.offer(skill_input(55));
    r.pump(900);
    assert!(r.t.ctl.confirm_pending());
    r.live_gesture_pump();
    no_input(&r);
    assert_eq!(r.t.ctl.clicks(), 0);
}

#[test]
fn a_new_observation_voids_the_pending_confirmation() {
    let mut r = rig(ActMode::Live, false);
    r.reach_confirm();
    // the advice moves on: a new decision replaces the old one
    r.t.ctl.offer(skill_input(55));
    let g = r.t.remote.press();
    r.t.ctl.on_gesture(g);
    no_input(&r);
    assert!(!r.notes().contains(&"act-clicked".to_string()));
}

#[test]
fn without_a_badge_no_request_and_no_click() {
    let mut r = rig(ActMode::Live, false);
    r.model = HudModel::empty();
    r.t.ctl.offer(skill_input(55));
    r.pump(900);
    assert!(!r.t.ctl.confirm_pending());
    assert!(
        r.notes().contains(&"act-refused-no-badge".to_string()),
        "{:?}",
        r.notes()
    );
    r.live_gesture_pump();
    no_input(&r);
}

#[test]
fn a_badge_with_another_number_blocks_the_click() {
    let mut r = rig(ActMode::Live, false);
    r.model = model_with(AnchorId::SkillSlot(1), 40);
    r.t.ctl.offer(skill_input(55));
    r.pump(900);
    assert!(!r.t.ctl.confirm_pending());
    r.live_gesture_pump();
    no_input(&r);
}

#[test]
fn a_hidden_overlay_withdraws_the_badge() {
    let mut r = rig(ActMode::Live, false);
    r.reach_confirm();
    // the overlay goes away after the request was shown: a press that
    // follows finds no badge on screen and nothing is sent
    r.t.ctl.on_hidden();
    r.live_gesture_pump();
    no_input(&r);
    assert_eq!(r.t.ctl.clicks(), 0);
    assert!(
        r.notes().contains(&"act-refused-no-badge".to_string()),
        "{:?}",
        r.notes()
    );
}

#[test]
fn the_run_gate_blocks_the_first_click_without_the_start_verdict() {
    let mut r = rig(ActMode::Live, false);
    r.run.first_click_ok = false;
    r.t.ctl.offer(skill_input(55));
    r.pump(900);
    assert!(!r.t.ctl.confirm_pending());
    assert!(
        r.notes().contains(&"act-refused-run-gate".to_string()),
        "{:?}",
        r.notes()
    );
    r.live_gesture_pump();
    no_input(&r);
}

#[test]
fn an_unknown_game_process_blocks_every_click() {
    let mut r = rig(ActMode::Live, false);
    r.run.identity = None;
    r.t.ctl.offer(skill_input(55));
    r.pump(900);
    assert!(!r.t.ctl.confirm_pending());
    no_input(&r);
}

// ---- live: the stops --------------------------------------------------------------

#[test]
fn the_emergency_stop_latches_and_a_late_confirm_sends_nothing() {
    let mut r = rig(ActMode::Live, false);
    r.reach_confirm();
    r.t.stop.trigger();
    r.live_gesture_pump();
    no_input(&r);
    r.t.ctl.tick(&r.run);
    assert!(
        r.notes().contains(&"act-refused-stopped".to_string()),
        "{:?}",
        r.notes()
    );
    // it stays latched: new offers and keys do nothing
    r.t.ctl.offer(skill_input(55));
    r.pump(900);
    r.live_gesture_pump();
    no_input(&r);
}

#[test]
fn the_stop_file_blocks_the_click_after_the_confirm() {
    let mut r = rig(ActMode::Live, false);
    r.reach_confirm();
    std::fs::write(&r.t.stop_file, b"").unwrap();
    r.live_gesture_pump();
    no_input(&r);
    assert_eq!(r.t.ctl.clicks(), 0);
    assert!(
        r.notes().contains(&"act-refused-stop-file".to_string()),
        "{:?}",
        r.notes()
    );
}

#[test]
fn profile_zero_as_the_designated_slot_blocks_everything() {
    let mut r = rig(ActMode::Live, false);
    r.t.remote.set_slot_number(0);
    r.t.ctl.offer(skill_input(55));
    r.pump(900);
    r.live_gesture_pump();
    no_input(&r);
    assert!(!r.t.ctl.confirm_pending());
}

#[test]
fn the_game_leaving_the_foreground_blocks_the_click() {
    let mut r = rig(ActMode::Live, false);
    r.reach_confirm();
    r.t.remote.set_game_in_front(false);
    // the hardware filter itself refuses a press while the game is behind
    match r.t.remote.try_press() {
        None => {}
        Some(g) => r.t.ctl.on_gesture(g),
    }
    no_input(&r);
    assert_eq!(r.t.ctl.clicks(), 0);
}

#[test]
fn the_users_mouse_pauses_the_click_even_after_the_confirm() {
    let mut r = rig(ActMode::Live, false);
    r.reach_confirm();
    r.t.mouse.user_moved_for_test();
    r.live_gesture_pump();
    no_input(&r);
    assert!(
        r.notes().contains(&"act-refused-user-active".to_string()),
        "{:?}",
        r.notes()
    );
}

#[test]
fn a_lost_heartbeat_blocks_the_click() {
    let mut r = rig(ActMode::Live, false);
    r.reach_confirm();
    // the hook thread stops beating: more than the heartbeat age passes
    std::thread::sleep(Duration::from_millis(700));
    r.live_gesture_pump();
    no_input(&r);
}

// ---- consent -------------------------------------------------------------------------

#[test]
fn the_run_consent_is_single_use_and_bound_to_one_click() {
    let c = RunConsent::default();
    let v = StateClock::new().observe();
    let now = Instant::now();
    assert!(
        !c.consume(ActionKind::Skill, "ui.skill_1", v),
        "never granted"
    );
    c.authorize(ActionKind::Skill, "ui.skill_1", v, now);
    assert!(
        !c.consume(ActionKind::Skill, "ui.skill_2", v),
        "other target"
    );
    // a wrong question does not spend it ... but it must not be reusable
    assert!(c.consume(ActionKind::Skill, "ui.skill_1", v));
    assert!(!c.consume(ActionKind::Skill, "ui.skill_1", v), "spent");
    c.authorize(ActionKind::Skill, "ui.skill_1", v, now);
    c.revoke();
    assert!(!c.consume(ActionKind::Skill, "ui.skill_1", v), "revoked");
    c.authorize(ActionKind::Skill, "ui.skill_1", v, now);
    assert!(!c.consume(ActionKind::Pass, "ui.skill_1", v), "other kind");
    let other = StateClock::new().observe();
    assert!(
        !c.consume(ActionKind::Skill, "ui.skill_1", other),
        "other observation"
    );
}

#[test]
fn an_expired_consent_is_not_granted() {
    let c = RunConsent::default();
    let v = StateClock::new().observe();
    let old = Instant::now()
        .checked_sub(CONSENT_TTL + Duration::from_secs(1))
        .unwrap();
    c.authorize(ActionKind::Skill, "ui.skill_1", v, old);
    assert!(!c.consume(ActionKind::Skill, "ui.skill_1", v));
}

// ---- auto-play ---------------------------------------------------------------------

#[test]
fn auto_play_needs_its_own_hardware_confirm() {
    let mut r = rig(ActMode::Live, true);
    r.t.ctl.offer(skill_input(55));
    r.pump(900);
    // asked, not entered
    assert_ne!(r.t.gate.mode(), AssistMode::Auto);
    assert!(
        r.notes().contains(&"act-confirm-auto".to_string()),
        "{:?}",
        r.notes()
    );
    no_input(&r);
    r.live_gesture_pump();
    assert_eq!(r.t.gate.mode(), AssistMode::Auto);
    no_input(&r);
}

#[test]
fn the_reversible_tier_is_never_turned_on_by_a_flag() {
    // there is no input of this module that reaches the policy
    let live_auto = ActFlags::from_switches(true, false, true).unwrap();
    assert!(live_auto.auto);
    assert!(!gate_config().policy().reversible_auto());
}

// ---- the advice path as input -------------------------------------------------------------

#[test]
fn a_popup_close_is_the_only_popup_input_with_a_known_sub_screen() {
    let c = popup_input(Some(PopupButton::Close)).unwrap();
    assert_eq!(c.screen, Screen::Popup);
    assert_eq!(c.sub, Some(SubScreen::PopupTutorial));
    assert_eq!(c.pcts.len(), 1);
    assert_eq!(c.pcts[0].1, 100);
    let n = popup_input(Some(PopupButton::BottomCentre)).unwrap();
    assert_eq!(n.sub, None);
    assert!(popup_input(None).is_none());
}

#[test]
fn the_planner_with_no_data_offers_nothing() {
    let err = planner_input(Screen::Town, None, None, &[], &[]).unwrap_err();
    assert!(err.0.contains("no data"), "{err:?}");
    let err = planner_input(Screen::Combat, None, None, &[], &[]).unwrap_err();
    assert!(err.0.contains("combat"), "{err:?}");
}

#[test]
fn screens_map_to_phases() {
    assert_eq!(screen_of(Context::Unknown), None);
    assert_eq!(screen_of(Context::Combat), Some(Screen::Combat));
    assert_eq!(phase_of(Screen::Combat), Phase::Combat);
    assert_eq!(phase_of(Screen::Town), Phase::Town);
    assert_eq!(phase_of(Screen::DungeonExplore), Phase::Dungeon);
}

#[test]
fn a_skill_already_selected_on_screen_is_not_clicked_again() {
    let mut r = rig(ActMode::DryRun, false);
    let mut input = skill_input(55);
    input.selected_slot = Some(1);
    r.t.ctl.offer(input);
    r.pump(300);
    assert!(
        r.notes()
            .contains(&"act-refused-selection-on-screen".to_string()),
        "{:?}",
        r.notes()
    );
    no_input(&r);
}

#[test]
fn the_input_log_is_json_lines_with_no_paths() {
    let mut r = rig(ActMode::DryRun, false);
    r.t.ctl.offer(skill_input(55));
    r.pump(300);
    let log = r.log();
    assert!(!log.is_empty());
    for line in log.lines() {
        let v: serde_json::Value = serde_json::from_str(line).expect(line);
        assert_eq!(v["kind"], "act");
        assert!(!line.contains(":\\\\") && !line.contains("/home"), "{line}");
    }
    assert!(r.t.ctl.log_path().unwrap().ends_with("act-input.jsonl"));
}

#[test]
fn json_strings_are_escaped() {
    assert_eq!(json_str("a\"b\\c\n"), "\"a\\\"b\\\\c\\n\"");
    assert_eq!(json_str("\u{1}"), "\"\\u0001\"");
}

// ---- messages ---------------------------------------------------------------------------

#[test]
fn every_act_message_exists_in_the_english_and_korean_catalogs() {
    let en = Catalog::english();
    let ko = Catalog::for_locale("ko");
    let mut keys: Vec<String> = REFUSAL_KEYS
        .iter()
        .map(|k| format!("act-refused-{k}"))
        .collect();
    keys.extend(
        [
            "act-mode-dry-run",
            "act-mode-single-step",
            "act-mode-auto",
            "act-mode-waiting",
            "act-would-click",
            "act-confirm",
            "act-confirm-auto",
            "act-clicked",
        ]
        .map(String::from),
    );
    for k in keys {
        assert!(en.has(&k), "missing in en: {k}");
        assert!(ko.has(&k), "missing in ko: {k}");
    }
}

#[test]
fn every_refusal_has_a_name_that_is_a_listed_key() {
    use dd_act::Refusal;
    let all = [
        Refusal::UnknownTarget,
        Refusal::TargetUnverified("x".into()),
        Refusal::EmptyPlan,
        Refusal::Stopped,
        Refusal::StopFile,
        Refusal::NoConsent,
        Refusal::NoSlot,
        Refusal::ProfileZero,
        Refusal::StaleObservation,
        Refusal::UserActive,
        Refusal::NoBadge,
        Refusal::BadgeDwell,
        Refusal::NoAdviceNumber,
        Refusal::RateLimited,
        Refusal::InFlight,
    ];
    for r in all {
        assert!(REFUSAL_KEYS.contains(&refusal_name(&r)), "{r:?}");
    }
}

// ---- the run gate after the first click ----------------------------------------------

#[test]
fn later_combat_clicks_still_need_the_party_check() {
    let mut r = rig(ActMode::Live, false);
    r.reach_confirm();
    r.live_gesture_pump();
    assert_eq!(r.t.ctl.clicks(), 1);
    let sent = r.events().len();
    // the first-click verdict is gone (F10 grant used up) but the same
    // game process continues: allowed while the battle is the slot's own
    r.run.first_click_ok = false;
    std::thread::sleep(Duration::from_millis(700));
    r.model = model_with(AnchorId::PassButton, 30);
    r.drawn = AnchorId::PassButton;
    r.t.ctl.offer(pass_input(30));
    r.pump(900);
    assert!(
        r.notes().contains(&"act-confirm".to_string()),
        "{:?}",
        r.notes()
    );
    // ... and refused as soon as the screen-vs-save check fails
    r.run.party_ok = false;
    r.t.ctl.offer(pass_input(30));
    r.pump(900);
    assert!(!r.t.ctl.confirm_pending());
    assert!(
        r.notes().contains(&"act-refused-run-gate".to_string()),
        "{:?}",
        r.notes()
    );
    r.live_gesture_pump();
    assert_eq!(r.events().len(), sent);
}

#[test]
fn another_game_process_is_the_first_click_again() {
    let mut r = rig(ActMode::Live, false);
    r.reach_confirm();
    r.live_gesture_pump();
    assert_eq!(r.t.ctl.clicks(), 1);
    let sent = r.events().len();
    r.run.first_click_ok = false;
    r.run.identity = Some((PID, START_KEY + 1));
    std::thread::sleep(Duration::from_millis(700));
    r.model = model_with(AnchorId::PassButton, 30);
    r.drawn = AnchorId::PassButton;
    r.t.ctl.offer(pass_input(30));
    r.pump(900);
    assert!(!r.t.ctl.confirm_pending());
    assert_eq!(r.events().len(), sent);
}

#[test]
fn a_foreground_process_that_is_not_the_followed_game_blocks() {
    let mut r = rig(ActMode::Live, false);
    r.run.identity = Some((PID + 1, START_KEY));
    r.t.ctl.offer(skill_input(55));
    r.pump(900);
    assert!(!r.t.ctl.confirm_pending());
    no_input(&r);
    // The run gate itself says so (not only the Actuator's own checks,
    // which would also refuse): review A8 of PR #86.
    assert!(
        r.notes().contains(&"act-refused-run-gate".to_string()),
        "{:?}",
        r.notes()
    );
}

/// Review A8: after the first click the same process is enough, but only
/// while it is the one in front; a window of another process in front
/// closes the run gate (the followed id still matches).
#[test]
fn later_clicks_need_the_followed_process_in_front() {
    let mut r = rig(ActMode::Live, false);
    r.reach_confirm();
    r.live_gesture_pump();
    assert_eq!(r.t.ctl.clicks(), 1);
    let sent = r.events().len();
    r.run.first_click_ok = false;
    std::thread::sleep(Duration::from_millis(700));
    r.model = model_with(AnchorId::PassButton, 30);
    r.drawn = AnchorId::PassButton;
    // another process's window is in front; the followed id is unchanged
    let mut other = window();
    other.pid = PID + 5;
    *r.t.host.window.lock().unwrap() = Ok(other);
    r.t.ctl.offer(pass_input(30));
    r.pump(900);
    assert!(!r.t.ctl.confirm_pending());
    assert!(
        r.notes().contains(&"act-refused-run-gate".to_string()),
        "{:?}",
        r.notes()
    );
    assert_eq!(r.events().len(), sent);
}

/// Review A8: the run gate is checked again after the user's F9, not only
/// when the request was made. The tick does not look at the run gate while
/// a confirmation waits, so only that second check stops the click.
#[test]
fn the_run_gate_is_checked_again_after_the_confirm_key() {
    let mut r = rig(ActMode::Live, false);
    r.reach_confirm();
    // the first-click verdict goes away while the request is on screen
    r.run.first_click_ok = false;
    r.t.ctl.tick(&r.run);
    assert!(
        r.notes().contains(&"act-confirm".to_string()),
        "the request still waits: {:?}",
        r.notes()
    );
    r.live_gesture_pump();
    no_input(&r);
    assert_eq!(r.t.ctl.clicks(), 0);
    assert!(
        r.notes().contains(&"act-refused-run-gate".to_string()),
        "{:?}",
        r.notes()
    );
    // and the foreground leaving between request and key does the same
    let mut r = rig(ActMode::Live, false);
    r.reach_confirm();
    let mut other = window();
    other.pid = PID + 5;
    *r.t.host.window.lock().unwrap() = Ok(other);
    r.live_gesture_pump();
    no_input(&r);
}

/// Review A8: once the gate was in single step and fell back to advice
/// (a precondition lost, a mode cycle), the controller never moves it again
/// by itself.
#[test]
fn the_gate_is_never_moved_back_into_single_step_after_it_fell_back() {
    let mut r = rig(ActMode::Live, false);
    r.reach_confirm();
    assert_eq!(r.t.gate.mode(), AssistMode::SingleStep);
    // fall back to advice (as a lost precondition or a hotkey would do)
    r.t.gate.set_advice();
    assert_eq!(r.t.gate.mode(), AssistMode::Advice);
    r.t.ctl.offer(skill_input(55));
    r.pump(900);
    assert_eq!(
        r.t.gate.mode(),
        AssistMode::Advice,
        "the controller re-entered single step by itself"
    );
    assert!(!r.t.ctl.confirm_pending());
    assert!(
        r.notes().contains(&"act-refused-stopped".to_string()),
        "{:?}",
        r.notes()
    );
    no_input(&r);
}

/// Review A8: the badge dwell restarts when the number, the observation or
/// the badge itself changes; only an identical badge keeps its clock.
#[test]
fn the_badge_dwell_restarts_on_a_new_number_observation_or_after_a_gap() {
    use dd_core::StateClock;
    let badges = PresentedBadges::default();
    let clock = StateClock::new();
    let v1 = clock.observe();
    let t0 = Instant::now();
    let key = ("ui.pass".to_string(), 55u8);
    let shown = |pct: u8| vec![("ui.pass".to_string(), pct)];
    badges.present(v1, std::slice::from_ref(&key), t0);
    let later = t0 + Duration::from_millis(900);
    badges.present(v1, &shown(55), later);
    let b = badges.badge("ui.pass").unwrap();
    assert_eq!(b.shown_since, t0, "an identical badge keeps its clock");
    assert_eq!(b.presented_at, later);
    // the percent changes: the dwell starts again
    let t2 = later + Duration::from_millis(50);
    badges.present(v1, &shown(56), t2);
    assert_eq!(badges.badge("ui.pass").unwrap().shown_since, t2);
    // a new observation with the same number: again
    let v2 = clock.observe();
    let t3 = t2 + Duration::from_millis(50);
    badges.present(v2, &shown(56), t3);
    assert_eq!(badges.badge("ui.pass").unwrap().shown_since, t3);
    // a frame without the badge, then with it: again
    let t4 = t3 + Duration::from_millis(50);
    badges.present(v2, &[], t4);
    assert!(badges.badge("ui.pass").is_none());
    let t5 = t4 + Duration::from_millis(50);
    badges.present(v2, &shown(56), t5);
    assert_eq!(badges.badge("ui.pass").unwrap().shown_since, t5);
    badges.hide();
    assert!(badges.badge("ui.pass").is_none());
}

/// Review A2: a soft refusal retries only after a NEW screen read that still
/// shows the offer's screen; otherwise the old decision keeps its
/// observation (it is not re-stamped as fresh). A new advice record always
/// comes through `offer`.
#[test]
fn a_soft_retry_never_restamps_an_old_decision_without_a_new_screen_read() {
    let version_of = |r: &Rig| r.t.ctl.offered().map(|(l, _)| l.version());
    let mut r = rig(ActMode::Live, false);
    r.reach_confirm();
    let v0 = version_of(&r).expect("an offer");
    // the user's mouse moves: the click is refused softly after the F9
    r.t.mouse.user_moved_for_test();
    r.live_gesture_pump();
    no_input(&r);
    assert!(r.notes().contains(&"act-refused-user-active".to_string()));
    // time passes with NO new screen read: the old offer is not re-stamped
    let end = Instant::now() + Duration::from_millis(1900);
    while Instant::now() < end {
        r.t.remote.beat();
        r.t.ctl.tick(&r.run);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(version_of(&r), Some(v0), "re-stamped without a screen read");
    // a new read of ANOTHER screen does not count either
    r.t.ctl.note_screen(Some((
        Context::Popup,
        Some(PopupButton::Close),
        Instant::now(),
    )));
    r.t.remote.beat();
    r.t.ctl.tick(&r.run);
    assert_eq!(version_of(&r), Some(v0), "re-stamped on another screen");
    // a new read of the offer's screen: now it is offered again, afresh
    r.t.ctl
        .note_screen(Some((Context::Combat, None, Instant::now())));
    r.t.remote.beat();
    r.t.ctl.tick(&r.run);
    let v1 = version_of(&r).expect("re-offered");
    assert_ne!(v1, v0, "no retry after a fresh screen read");
    no_input(&r);
}

#[test]
fn a_popup_anchor_covers_one_popup_click() {
    let mut r = rig(ActMode::Live, false);
    r.screen_ctx = Context::Popup;
    r.button = Some(PopupButton::Close);
    r.model = model_with(AnchorId::PopupDismissClose, 100);
    r.drawn = AnchorId::PopupDismissClose;
    r.run.first_click_ok = false;
    r.run.popup_anchor = Some(5);
    r.t.ctl
        .offer(popup_input(Some(PopupButton::Close)).unwrap());
    r.pump(900);
    assert!(
        r.notes().contains(&"act-confirm".to_string()),
        "{:?}",
        r.notes()
    );
    r.live_gesture_pump();
    assert_eq!(r.t.ctl.clicks(), 1, "{:?}", r.notes());
    let sent = r.events().len();
    // the same anchor does not cover a second popup click
    std::thread::sleep(Duration::from_millis(700));
    r.t.ctl
        .offer(popup_input(Some(PopupButton::Close)).unwrap());
    r.pump(900);
    assert!(!r.t.ctl.confirm_pending());
    assert!(
        r.notes().contains(&"act-refused-run-gate".to_string()),
        "{:?}",
        r.notes()
    );
    r.live_gesture_pump();
    assert_eq!(r.events().len(), sent);
}

/// Review A-b (mutations M7/M8 of the second review): the soft-retry
/// screen check and the sub-screen check each stand alone. A read of
/// ANOTHER screen with the SAME (empty) sub-screen must not retry (screen
/// check); a read of the SAME screen with ANOTHER sub-screen must not retry
/// (sub-screen check).
#[test]
fn the_soft_retry_checks_the_screen_and_the_sub_screen_each_on_its_own() {
    let version_of = |r: &Rig| r.t.ctl.offered().map(|(l, _)| l.version());
    let idle = |r: &mut Rig, ms: u64| {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            r.t.remote.beat();
            r.t.ctl.tick(&r.run);
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    // (i) a combat offer (no sub-screen): a dungeon read has no sub-screen
    // either, so only the screen check can refuse it
    let mut r = rig(ActMode::Live, false);
    r.reach_confirm();
    let v0 = version_of(&r).expect("an offer");
    r.t.mouse.user_moved_for_test();
    r.live_gesture_pump();
    assert!(r.notes().contains(&"act-refused-user-active".to_string()));
    idle(&mut r, 1900);
    assert_eq!(version_of(&r), Some(v0));
    r.t.ctl
        .note_screen(Some((Context::DungeonExplore, None, Instant::now())));
    r.t.remote.beat();
    r.t.ctl.tick(&r.run);
    assert_eq!(version_of(&r), Some(v0), "retried on another screen");
    r.t.ctl
        .note_screen(Some((Context::Combat, None, Instant::now())));
    r.t.remote.beat();
    r.t.ctl.tick(&r.run);
    assert_ne!(version_of(&r), Some(v0), "no retry on the right screen");
    // (ii) a popup offer on the close button: a popup read of the other
    // button is the same screen, so only the sub-screen check can refuse it
    let mut r = rig(ActMode::Live, false);
    r.screen_ctx = Context::Popup;
    r.button = Some(PopupButton::Close);
    r.model = model_with(AnchorId::PopupDismissClose, 100);
    r.drawn = AnchorId::PopupDismissClose;
    r.run.first_click_ok = false;
    r.run.popup_anchor = Some(5);
    r.t.ctl
        .offer(popup_input(Some(PopupButton::Close)).unwrap());
    r.pump(900);
    assert!(
        r.notes().contains(&"act-confirm".to_string()),
        "{:?}",
        r.notes()
    );
    let v0 = version_of(&r).expect("an offer");
    r.t.mouse.user_moved_for_test();
    r.live_gesture_pump();
    assert!(
        r.notes().contains(&"act-refused-user-active".to_string()),
        "{:?}",
        r.notes()
    );
    idle(&mut r, 1900);
    assert_eq!(version_of(&r), Some(v0));
    r.t.ctl.note_screen(Some((
        Context::Popup,
        Some(PopupButton::BottomCentre),
        Instant::now(),
    )));
    r.t.remote.beat();
    r.t.ctl.tick(&r.run);
    assert_eq!(version_of(&r), Some(v0), "retried on another sub-screen");
    r.t.ctl.note_screen(Some((
        Context::Popup,
        Some(PopupButton::Close),
        Instant::now(),
    )));
    r.t.remote.beat();
    r.t.ctl.tick(&r.run);
    assert_ne!(version_of(&r), Some(v0), "no retry on the right sub-screen");
}

#[test]
fn a_two_step_skill_continues_with_the_target_badge_and_its_own_confirm() {
    let mut r = rig(ActMode::Live, false);
    r.reach_confirm();
    r.live_gesture_pump();
    assert_eq!(r.t.ctl.clicks(), 1);
    let first = r.events().len();
    // the next decision of the advice path (the skill is now selected):
    // the target badge, a new observation, a new confirm
    std::thread::sleep(Duration::from_millis(700));
    let mut input = skill_input(55);
    input.selected_slot = Some(1);
    input.pcts = vec![("ui.enemy_1".into(), 70)];
    r.model = model_with(AnchorId::EnemyRank(1), 70);
    r.drawn = AnchorId::EnemyRank(1);
    r.t.ctl.offer(input);
    r.pump(900);
    assert!(
        r.notes().contains(&"act-confirm".to_string()),
        "{:?}",
        r.notes()
    );
    assert_eq!(
        r.events().len(),
        first,
        "no second click without a second confirm"
    );
    r.live_gesture_pump();
    assert_eq!(r.t.ctl.clicks(), 2, "{:?}", r.notes());
    assert!(r.log().contains("ui.enemy_1"));
}

#[test]
fn a_dead_hook_thread_blocks_every_click() {
    let mut r = rig(ActMode::Live, false);
    r.reach_confirm();
    r.run.service_alive = false;
    r.t.ctl.tick(&r.run);
    assert!(
        r.notes()
            .contains(&"act-refused-safety-service".to_string()),
        "{:?}",
        r.notes()
    );
    assert!(!r.t.ctl.confirm_pending());
    r.live_gesture_pump();
    no_input(&r);
}
