//! The ranked-action box on every recognised screen, through the same
//! layout and render calls the overlay's frame function uses
//! (`dd_app::hudbox::layout_for` + `dd_ui::render_hud_frame`), and what the
//! heartbeat reports of it. No game data or real saves (the walk read uses
//! dd-save's upstream MIT fixture).
//!
//! Goldens (`tests/golden/box_*.scene.txt`) are new files; `DD_APP_BLESS=1`
//! rewrites them. A changed golden needs a QA-approved reason in the commit.

use std::path::{Path, PathBuf};

use dd_app::hudbox::{View, layout_for, not_recognised_model};
use dd_app::walk::{WalkCtx, WalkFrame, WalkState, walk_model, walk_unavailable_model};
use dd_app::walk_plan::{NoWalk, Objective, WalkCandidate, WalkPlan};
use dd_ui::{AnchorSet, Catalog, FontSet, HudAction, HudModel, LayoutOptions, Renderer};

fn plan(objective: Objective, probs: &[f32]) -> WalkPlan {
    WalkPlan {
        objective,
        target: 9,
        target_name: "rooT".into(),
        candidates: probs
            .iter()
            .enumerate()
            .map(|(i, p)| WalkCandidate {
                area: i as i32,
                name: ["corE", "rooB", "coBF", "rooQ"][i].into(),
                cost: 4 + i as u32,
                prob: *p,
            })
            .collect(),
        objective_unmodeled: false,
    }
}

/// Lays out and renders one view like the overlay does; returns the scene
/// snapshot (for the goldens) and what the rendered frame presented.
fn show(model: &HudModel, view: View, w: u32, h: u32) -> (String, dd_ui::Presented) {
    show_with(model, view, w, h, &AnchorSet::dd1_for_client(w, h))
}

/// The real registry never draws a walk badge (the map icon is unmeasured).
/// This set pretends the walk anchors were measured, to prove what the gate
/// would do once they are.
fn measured_walk_anchors() -> AnchorSet {
    let mut a = AnchorSet::dd1_for_client(1280, 720);
    a.unverified.clear();
    a
}

fn show_with(
    model: &HudModel,
    view: View,
    w: u32,
    h: u32,
    anchors: &AnchorSet,
) -> (String, dd_ui::Presented) {
    let opts = layout_for(view, &LayoutOptions::default(), 96);
    let cat = Catalog::english();
    let scene = dd_ui::layout(model, &cat, &FontSet::embedded(), anchors, w, h, &opts);
    let mut r = Renderer::new(FontSet::embedded());
    let (pm, presented) =
        dd_ui::render_hud_frame(&mut r, model, &cat, anchors, w, h, &opts).expect("frame");
    // The panel really has pixels in it.
    assert!(
        pm.pixels().iter().any(|p| p.alpha() > 0),
        "an empty bitmap would hide the overlay"
    );
    assert_eq!(presented.rows, scene.rows, "presented = the laid-out scene");
    (scene.snapshot(), presented)
}

fn golden(name: &str, snapshot: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.scene.txt"));
    if std::env::var_os("DD_APP_BLESS").is_some() {
        std::fs::write(&path, snapshot).unwrap();
    }
    let want = std::fs::read_to_string(&path)
        .expect("golden missing; run with DD_APP_BLESS=1")
        .replace("\r\n", "\n");
    assert_eq!(snapshot, want, "{name}");
}

#[test]
fn dungeon_explore_box_with_two_three_and_four_candidates_sums_to_100() {
    let cases: [(&str, Objective, &[f32], &[u8]); 3] = [
        (
            "box_dungeon_2",
            Objective::ExploreFrontier,
            &[0.5, 0.5],
            &[50, 50],
        ),
        (
            "box_dungeon_3",
            Objective::ExploreFrontier,
            &[1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0],
            &[34, 33, 33],
        ),
        (
            "box_dungeon_4",
            Objective::ReachFinalRoom,
            &[0.4, 0.3, 0.2, 0.1],
            &[40, 30, 20, 10],
        ),
    ];
    for (name, objective, probs, want) in cases {
        let m = walk_model(&Ok(plan(objective, probs)));
        let (snap, p) = show(&m, View::Walk, 1280, 720);
        let got: Vec<u8> = p.rows.iter().filter_map(|r| r.pct).collect();
        assert_eq!(got, want, "{name}");
        assert_eq!(p.pct_sum(), 100, "{name}");
        assert_eq!(p.top_pct(), Some(want[0]));
        // Name, percent and reason of every row are drawn.
        for (i, row) in p.rows.iter().enumerate() {
            assert!(row.label.contains(["corE", "rooB", "coBF", "rooQ"][i]));
            assert!(row.reason.as_deref().is_some_and(|r| r.contains("tiles")));
            assert!(!row.confirm, "walking is reversible");
            assert!(snap.contains(&format!("\"{}%\"", want[i])), "{name} {i}");
        }
        assert!(snap.contains("Walk to corE"));
        // Rows beyond the user's row cap would add to "other"; here all fit.
        assert_eq!(p.other_pct, 0);
        golden(name, &snap);
    }
}

#[test]
fn the_box_is_drawn_at_every_client_size_even_without_trusted_anchors() {
    // Only 1280x720 has map anchors; the ranked box must not depend on them.
    let m = walk_model(&Ok(plan(Objective::ExploreFrontier, &[0.5, 0.5])));
    for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440), (3440, 1440)] {
        let (_, p) = show(&m, View::Walk, w, h);
        assert_eq!(p.top_pct(), Some(50), "{w}x{h}");
        assert_eq!(p.pct_sum(), 100, "{w}x{h}");
    }
}

#[test]
fn no_plan_draws_the_named_reason_and_na() {
    for (e, key_text) in [
        (NoWalk::InBattle, "a battle is running"),
        (NoWalk::MapUnreadable, "map not readable"),
        (NoWalk::NothingToDo, "Nothing left to explore"),
    ] {
        let (snap, p) = show(&walk_model(&Err(e)), View::Walk, 1280, 720);
        assert!(p.rows.is_empty());
        assert!(p.na_reason.as_deref().is_some_and(|t| t.contains(key_text)));
        assert!(snap.contains("\"n/a\""), "{e:?}");
        // No number is drawn, so no badge clock may run.
        assert_eq!(p.top_pct(), None);
    }
    let (snap, p) = show(&walk_unavailable_model(), View::Walk, 1280, 720);
    assert!(p.na_reason.unwrap().contains("save files not readable"));
    golden("box_dungeon_na_no_save", &snap);
}

#[test]
fn an_unrecognised_screen_shows_the_named_reason() {
    let (snap, p) = show(&not_recognised_model(), View::NotRecognised, 1280, 720);
    assert!(p.rows.is_empty());
    assert!(p.na_reason.unwrap().contains("Screen not recognised"));
    golden("box_not_recognised", &snap);
}

#[test]
fn the_popup_box_has_its_row_at_100_and_stays_off_the_close_button() {
    use dd_app::screen::PopupButton;
    let m = dd_app::advice::popup_model(Some(PopupButton::Close));
    let (snap, p) = show(&m, View::Popup, 1280, 720);
    assert_eq!(p.top_pct(), Some(100));
    assert_eq!(p.pct_sum(), 100);
    // The close X sits at (1007, 115) at 720p: the popup box is top-left.
    let opts = layout_for(View::Popup, &LayoutOptions::default(), 96);
    let scene = dd_ui::layout(
        &m,
        &Catalog::english(),
        &FontSet::embedded(),
        &AnchorSet::dd1_for_client(1280, 720),
        1280,
        720,
        &opts,
    );
    assert!(scene.panel.x + scene.panel.w < 1000.0, "{:?}", scene.panel);
    // The verified close button keeps its own badge as before.
    assert_eq!(p.badge_anchors, vec![dd_ui::AnchorId::PopupDismissClose]);
    golden("box_popup_close", &snap);
    // No button identified: the named reason.
    let (_, p) = show(&dd_app::advice::popup_model(None), View::Popup, 1280, 720);
    assert!(p.na_reason.unwrap().contains("not identified"));
}

#[test]
fn the_panel_off_never_counts_as_a_drawn_box() {
    // A caller that draws only badges (`show_panel: false`) presents no
    // rows, so no clock may run on it (and layout must not panic on rows).
    let m = walk_model(&Ok(plan(Objective::ExploreFrontier, &[0.5, 0.5])));
    let opts = LayoutOptions {
        show_panel: false,
        ..Default::default()
    };
    let mut r = Renderer::new(FontSet::embedded());
    let (_, p) = dd_ui::render_hud_frame(
        &mut r,
        &m,
        &Catalog::english(),
        &AnchorSet::dd1_for_client(1280, 720),
        1280,
        720,
        &opts,
    )
    .unwrap();
    assert!(p.rows.is_empty() && p.top_pct().is_none());
}

/// Review A3 of PR #86 on the merged HUD: every view keeps its panel on
/// whatever the base options say, and an Actuator note on a popup, walk or
/// not-recognised box is really drawn (listed in `Presented::note_keys`),
/// which is what makes the confirm text count as shown.
#[test]
fn an_actuator_note_stays_on_the_panel_of_every_view_and_is_presented() {
    let off = LayoutOptions {
        show_panel: false,
        ..Default::default()
    };
    let models = [
        (
            View::Popup,
            dd_app::advice::popup_model(Some(dd_app::screen::PopupButton::Close)),
        ),
        (View::NotRecognised, not_recognised_model()),
        (
            View::Walk,
            walk_model(&Ok(plan(Objective::ExploreFrontier, &[0.5, 0.5]))),
        ),
    ];
    for (view, mut m) in models {
        assert!(layout_for(view, &off, 96).show_panel, "{view:?}");
        m.notes.insert(0, "act-confirm".into());
        m.notes.insert(1, "act-mode-live".into());
        let (_, p) = show(&m, view, 1280, 720);
        assert!(
            p.note_keys.iter().any(|k| k == "act-confirm"),
            "{view:?}: {:?}",
            p.note_keys
        );
    }
}

// ---- the heartbeat number equals the drawn number ---------------------------

fn fixture_slot(tag: &str) -> PathBuf {
    let src =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../dd-save/tests/fixtures/upstream/profile1");
    let dir = std::env::temp_dir()
        .join(format!("dd-app-hudbox-{tag}-{}", std::process::id()))
        .join("profile_1");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // Only the two files the walk read opens (a directory listing is for
    // dd_app::slot_quiet alone).
    for f in ["persist.map.json", "persist.raid.json"] {
        std::fs::copy(src.join(f), dir.join(f)).unwrap();
    }
    dir
}

fn ctx() -> WalkCtx {
    WalkCtx {
        now_ms: dd_app::walk::WALK_EXPIRES_MS - 1_000,
        uptime_ms: 120_000,
        profile: Some(1),
        screen_is_dungeon: true,
        slot_root_detected: true,
        other_slots_quiet: true,
        act_live: false,
    }
}

fn beat(s: &WalkState) -> serde_json::Value {
    serde_json::from_str(&format!("{{\"x\":0{}}}", s.heartbeat_json(&ctx()))).unwrap()
}

fn blockers(v: &serde_json::Value) -> Vec<String> {
    v["walk_blockers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b.as_str().unwrap().to_owned())
        .collect()
}

fn state_with(probs: &[f32]) -> (WalkState, HudModel) {
    let mut s = WalkState::new(None);
    s.install_plan(
        Ok(plan(Objective::ExploreFrontier, probs)),
        dd_app::walk::WALK_EXPIRES_MS - 1_500,
    );
    let WalkFrame::Show(b) = s.on_dungeon_frame(1_000) else {
        panic!("the first dungeon frame shows the box");
    };
    (s, b.0)
}

/// Production anchors: the box is drawn and timed, but no badge sits on the
/// click target's anchor (unmeasured), so the badge fields stay empty and the
/// gate says so, whatever the corner box shows.
#[test]
fn the_corner_box_never_satisfies_the_walk_badge() {
    let (mut s, model) = state_with(&[0.4, 0.35, 0.25]);
    let v = beat(&s);
    assert!(v["walk_badge_ms"].is_null() && v["walk_badge_pct"].is_null());
    assert!(blockers(&v).contains(&"badge_not_shown".to_owned()));
    let (_, presented) = show(&model, View::Walk, 1280, 720);
    let drawn = presented.top_pct().expect("a number was drawn in the box");
    assert_eq!(drawn, 40);
    s.note_presented(Some(&presented));
    s.backdate_clocks(5_000);
    s.note_presented(Some(&presented));
    let v = beat(&s);
    assert_eq!(v["walk_plan_pct"], drawn, "the box shows the plan's number");
    assert_eq!(v["walk_box_sum"], 100);
    assert!(v["walk_badge_ms"].is_null() && v["walk_badge_pct"].is_null());
    assert!(v["walk_badge_area"].is_null());
    let b = blockers(&v);
    assert!(
        b.contains(&"target_badge_not_presented".to_owned()),
        "{b:?}"
    );
    assert!(b.contains(&"badge_not_shown".to_owned()), "{b:?}");
    assert!(b.contains(&"target_unverified".to_owned()), "{b:?}");
    assert!(
        b.contains(&"map_transform_uncalibrated".to_owned()),
        "{b:?}"
    );
    assert_eq!(v["walk_step_ok"], false);
    // A hidden overlay empties everything again.
    s.note_presented(None);
    assert!(beat(&s)["walk_box_sum"].is_null());
}

/// If the walk anchors were measured: the badge on the target's anchor is
/// presented through the real renderer, its number is the heartbeat's badge
/// number and equals the plan's, and only the target and transform blockers
/// stay.
#[test]
fn the_heartbeat_badge_number_is_the_number_drawn_on_the_target() {
    let (mut s, model) = state_with(&[0.4, 0.35, 0.25]);
    let anchors = measured_walk_anchors();
    let (_, presented) = show_with(&model, View::Walk, 1280, 720, &anchors);
    assert!(
        presented
            .badges
            .iter()
            .any(|b| b.anchor == dd_ui::AnchorId::WalkMapTarget(1) && b.pct == Some(40))
    );
    s.note_presented(Some(&presented));
    s.backdate_clocks(2_000);
    s.note_presented(Some(&presented));
    let v = beat(&s);
    assert_eq!(v["walk_badge_pct"], 40);
    assert_eq!(v["walk_plan_pct"], 40);
    assert_eq!(v["walk_badge_area"], "corE");
    assert_eq!(v["walk_best"], "corE");
    assert_eq!(v["walk_target"]["name"], "walk_target_1");
    assert_eq!(v["walk_target"]["area"], "corE");
    assert!(v["walk_badge_ms"].as_u64().unwrap() >= 2_000);
    // The badge conditions are all met; the unmeasured target and transform
    // still close the step (the streak and battle proof need a live session).
    let b = blockers(&v);
    for gone in [
        "target_badge_not_presented",
        "badge_not_shown",
        "badge_number_mismatch",
    ] {
        assert!(!b.contains(&gone.to_owned()), "{gone} in {b:?}");
    }
    assert!(b.contains(&"target_unverified".to_owned()), "{b:?}");
    assert!(
        b.contains(&"map_transform_uncalibrated".to_owned()),
        "{b:?}"
    );
    assert_eq!(v["walk_step_ok"], false);
    // The best candidate changes at the same percent: the dwell restarts.
    let mut other = plan(Objective::ExploreFrontier, &[0.4, 0.35, 0.25]);
    other.candidates[0].name = "rooQ".into();
    s.install_plan(Ok(other), dd_app::walk::WALK_EXPIRES_MS - 1_400);
    s.view = false; // as after a real re-read that changed the plan
    let WalkFrame::Show(b) = s.on_dungeon_frame(2_000) else {
        panic!("plan changed")
    };
    let (_, p2) = show_with(&b.0, View::Walk, 1280, 720, &anchors);
    s.note_presented(Some(&p2));
    let v = beat(&s);
    assert!(v["walk_badge_ms"].as_u64().unwrap() < 1_000, "{v}");
    assert_eq!(v["walk_badge_area"], "rooQ");
}

/// The reviewer's probe (D-070): the corner box's top row is "Close the
/// popup" at 50 % while the best walk candidate corE is also 50 %. With the
/// production anchors no target badge is presented; with measured anchors the
/// badge carries 50 % but its frame names no walk area, so it is a mismatch.
#[test]
fn a_box_whose_top_row_is_another_action_at_the_same_percent_is_not_the_badge() {
    let (mut s, model) = state_with(&[0.5, 0.5]);
    let mut probe = model.clone();
    probe.actions[0] = HudAction {
        prob: Some(0.5),
        pct: Some(50),
        ..dd_app::hudbox::popup_row(true)
    };
    // Production anchors.
    let (_, p) = show(&probe, View::Walk, 1280, 720);
    assert_eq!(p.top_pct(), Some(50));
    assert_eq!(p.rows[0].label, "Close the popup");
    s.note_presented(Some(&p));
    s.backdate_clocks(5_000);
    s.note_presented(Some(&p));
    let v = beat(&s);
    assert_eq!(v["walk_plan_pct"], 50);
    assert!(v["walk_badge_pct"].is_null(), "{v}");
    let b = blockers(&v);
    assert!(
        b.contains(&"target_badge_not_presented".to_owned()),
        "{b:?}"
    );
    // Measured anchors: the badge is presented with 50 %, same as the plan,
    // but the top row of that frame is not the best walk area.
    let (_, p) = show_with(&probe, View::Walk, 1280, 720, &measured_walk_anchors());
    s.note_presented(Some(&p));
    s.backdate_clocks(5_000);
    s.note_presented(Some(&p));
    let v = beat(&s);
    assert_eq!(v["walk_badge_pct"], 50);
    assert!(v["walk_badge_area"].is_null());
    assert_eq!(v["walk_best"], "corE");
    let b = blockers(&v);
    assert!(b.contains(&"badge_number_mismatch".to_owned()), "{b:?}");
    assert_eq!(v["walk_step_ok"], false);
}

/// The real save read (dd-save's upstream fixture: a raid in a battle) gives
/// the named reason in the box, never an empty overlay.
#[test]
fn a_real_read_with_no_walk_choice_shows_the_named_reason() {
    let dir = fixture_slot("na");
    let mut s = WalkState::new(Some(dir.clone()));
    let WalkFrame::Show(b) = s.on_dungeon_frame(1_000) else {
        panic!("shows the box");
    };
    let (model, log) = *b;
    assert_eq!(
        model.na_reason.as_ref().map(|m| m.key.as_ref()),
        Some("walk-na-in-battle")
    );
    assert!(log.contains("\"none\":\"in_battle\""), "{log}");
    let (_, p) = show(&model, View::Walk, 1280, 720);
    assert!(
        p.na_reason
            .as_deref()
            .unwrap()
            .contains("a battle is running")
    );
    s.note_presented(Some(&p));
    // "n/a" is no number: the badge fields stay empty.
    let v = beat(&s);
    assert!(v["walk_badge_ms"].is_null() && v["walk_badge_pct"].is_null());
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}
