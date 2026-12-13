//! Advice mode from save snapshots: turn resolution, decision state, advice
//! records, the save watcher, and a golden of the advice for a fixed
//! synthetic fight. No game data or real saves are used (synthetic content,
//! upstream MIT fixtures of dd-save).

use std::path::{Path, PathBuf};
use std::time::Duration;

use dd_app::advice::AdviceOptions;
use dd_app::live::{
    AdviceStatus, NextActor, SaveWatch, advise, battle_state, next_actor, read_snapshot, state_hash,
};
use dd_brain::RuleBrain;
use dd_save::views::{
    BattleSnapshot, InitiativeSlot, SnapshotEnemy, SnapshotHero, SnapshotStatus, UnitKey,
};
use dd_sim::state::{NO_SLOT, SIDE, flag};
use dd_sim::synthetic;

fn hero(index: usize, guid: i32, class: &str, skills: &[&str], hp: f32, init: f32) -> SnapshotHero {
    SnapshotHero {
        index,
        rank: Some(index as u8 + 1),
        guid,
        class_id: Some(class.into()),
        hp: Some(hp),
        stress: Some(10.0),
        stunned: Some(0),
        performing_turn: Some(0),
        buffs: Vec::new(),
        // The synthetic roster has no readable buff group unless a test
        // says so: hero effects stay unread (`hero_effects_*` tests).
        buffs_read: false,
        initiative: Some(init),
        initiative_is_bonus: Some(false),
        in_roster: true,
        weapon_rank: Some(0),
        armour_rank: Some(0),
        quirks: Vec::new(),
        trinkets: Vec::new(),
        resolve_xp: None,
        affliction: None,
        virtue: None,
        combat_skills: skills.iter().map(|s| ((*s).to_owned(), Some(0))).collect(),
    }
}

fn enemy(index: usize, guid: i32, class: &str, hp: f32, init: f32) -> SnapshotEnemy {
    SnapshotEnemy {
        index,
        rank: Some(index as u8 + 1),
        slot: index as u64,
        battle_guid: Some(guid),
        monster_class: Some(class.into()),
        hp: Some(hp),
        stunned: Some(0),
        performing_turn: Some(0),
        buffs: Vec::new(),
        cooldowns: Some(Vec::new()),
        initiative: Some(init),
        initiative_is_bonus: Some(false),
    }
}

/// The first synthetic fight as the game would have written it: round 2,
/// sorted order guard(9) > grunt(8) > rogue(7) > caster(6) > archer(5) >
/// healer(4) > grunt(3) > caster(2).
fn snapshot() -> BattleSnapshot {
    let heroes = vec![
        hero(
            0,
            1,
            "syn_guard",
            &["strike", "bash", "cover", "rally"],
            20.4,
            9.0,
        ),
        hero(
            1,
            2,
            "syn_rogue",
            &["cut", "lunge", "shove", "hook"],
            15.0,
            7.0,
        ),
        hero(
            2,
            3,
            "syn_archer",
            &["shot", "flag", "volley", "parry"],
            12.0,
            5.0,
        ),
        hero(
            3,
            4,
            "syn_healer",
            &["smite", "mend", "purge", "zap"],
            11.0,
            4.0,
        ),
    ];
    let enemies = vec![
        enemy(0, 11, "syn_grunt", 6.0, 8.0),
        enemy(1, 12, "syn_grunt", 3.2, 3.0),
        enemy(2, 13, "syn_caster", 7.0, 6.0),
        enemy(3, 14, "syn_caster", 7.0, 2.0),
    ];
    let mut initiative = Vec::new();
    for h in &heroes {
        initiative.push(InitiativeSlot {
            unit: UnitKey::Hero(h.guid),
            value: h.initiative,
            is_bonus: Some(false),
        });
    }
    for e in &enemies {
        initiative.push(InitiativeSlot {
            unit: UnitKey::Enemy(e.battle_guid.unwrap()),
            value: e.initiative,
            is_bonus: Some(false),
        });
    }
    BattleSnapshot {
        status: SnapshotStatus::Live,
        round: Some(2),
        current_turn: Some(1),
        before_turn_save: Some(false),
        party_surprised: Some(false),
        monsters_surprised: Some(false),
        retreat_attempts: Some(0),
        round_stall_count: Some(0),
        torchlight: Some(80.0),
        inventory: Some(Vec::new()),
        heroes,
        enemies,
        initiative,
        raid_build: None,
        roster_build: None,
        issues: Vec::new(),
        game_mode: None,
    }
}

fn opts() -> AdviceOptions {
    AdviceOptions {
        rollouts: 40,
        per_action: true,
        // Every legal action gets a row, so the tests see the whole
        // distribution (the live panel shows at most 5).
        top_n: 64,
        ..AdviceOptions::default()
    }
}

#[test]
fn next_actor_follows_the_sorted_initiative_and_the_stored_turn() {
    let mut s = snapshot();
    // currentturn 1 = the grunt has just acted -> the rogue (party 1) is next.
    assert_eq!(
        next_actor(&s),
        Ok(NextActor::Hero {
            party_index: 1,
            guid: 2
        })
    );
    // Round start: nobody has acted, index 0 (the guard) is next.
    s.before_turn_save = Some(true);
    s.current_turn = Some(0);
    assert_eq!(
        next_actor(&s),
        Ok(NextActor::Hero {
            party_index: 0,
            guid: 1
        })
    );
    // After the guard: the grunt (a monster) -> wait.
    s.before_turn_save = Some(false);
    assert_eq!(next_actor(&s), Ok(NextActor::Monster { guid: 11 }));
    // Past the end of the list.
    s.current_turn = Some(7);
    assert_eq!(next_actor(&s), Ok(NextActor::RoundEnd));
    // Unreadable values are errors, not guesses.
    s.current_turn = None;
    assert!(next_actor(&s).is_err());
    let mut s = snapshot();
    s.initiative[3].value = None;
    assert!(next_actor(&s).is_err());
}

#[test]
fn battle_state_copies_the_save_and_resumes_the_queue_after_the_actor() {
    let c = synthetic::content();
    let snap = snapshot();
    let live = battle_state(&c, &snap, 1).expect("builds");
    let s = &live.state;
    assert_eq!(s.actor, 1);
    assert_eq!(s.round, 2);
    // hp from the save, fractions rounded up; stress copied.
    assert_eq!(s.hp[0], 21);
    assert_eq!(s.hp[1], 15);
    assert_eq!(s.stress[1], 10);
    assert_eq!(s.hp[SIDE + 1], 4);
    // Rest of the round after the rogue (sorted: guard 9, grunt 8, rogue 7
    // | caster 6, archer 5, healer 4, grunt 3, caster 2).
    let q: Vec<u8> = s.queue[..s.queue_len as usize].to_vec();
    assert_eq!(
        q,
        [(SIDE + 2) as u8, 2, 3, (SIDE + 1) as u8, (SIDE + 3) as u8]
    );
    assert_eq!(s.queue_pos, 0);
    assert!(live.omitted.contains(&"monster buffs"));
    // Not the next actor -> refused.
    assert!(battle_state(&c, &snap, 0).is_err());
}

#[test]
fn battle_state_drops_dead_enemies_and_marks_corpses_and_stuns() {
    let c = synthetic::content();
    let mut snap = snapshot();
    snap.enemies[0].hp = Some(0.0);
    snap.heroes[2].stunned = Some(1);
    let live = battle_state(&c, &snap, 1).expect("builds");
    let s = &live.state;
    assert_eq!(s.line_len[1], 3);
    assert!(s.has(2, flag::STUNNED));
    assert!(!s.queue[..s.queue_len as usize].contains(&NO_SLOT));
}

#[test]
fn missing_values_give_no_state_instead_of_a_guess() {
    let c = synthetic::content();
    for edit in [
        (|s: &mut BattleSnapshot| s.heroes[0].hp = None) as fn(&mut BattleSnapshot),
        |s| s.heroes[2].weapon_rank = None,
        |s| s.heroes[3].combat_skills[1].1 = None,
        |s| s.heroes[1].combat_skills.clear(),
        |s| s.enemies[2].monster_class = Some("not_a_monster".into()),
        |s| s.round = None,
        |s| {
            let extra = s.heroes[0].combat_skills[0].clone();
            s.heroes[0].combat_skills.push(extra);
        },
    ] {
        let mut snap = snapshot();
        edit(&mut snap);
        assert!(battle_state(&c, &snap, 1).is_err());
        let (_, rec) = advise(&RuleBrain::default(), &c, &snap, opts());
        assert!(
            matches!(rec.status, AdviceStatus::Unreadable(_)),
            "{:?}",
            rec.status
        );
        assert!(rec.ranked.is_empty());
    }
}

#[test]
fn advice_record_has_ranked_actions_win_probability_and_valid_json() {
    let c = synthetic::content();
    let snap = snapshot();
    let (model, rec) = advise(&RuleBrain::default(), &c, &snap, opts());
    assert_eq!(rec.status, AdviceStatus::Advised);
    assert_eq!(rec.actor, Some((1, "syn_rogue".into())));
    assert!(!rec.ranked.is_empty());
    assert_eq!(rec.ranked.len(), model.actions.len());
    assert!(rec.ranked.windows(2).all(|w| w[0].score >= w[1].score));
    let p = rec.win_p.expect("rollouts");
    assert!((0.0..=1.0).contains(&p));
    assert_eq!(rec.rollouts, 40);
    assert_eq!(rec.state_hash, state_hash(&snap));
    let obs = rec.observation.as_ref().expect("observation");
    assert_eq!(obs.heroes.len(), 4);
    assert_eq!(obs.enemies.len(), 4);
    assert_eq!(obs.torch, Some(80));
    let v: serde_json::Value = serde_json::from_str(&rec.to_json()).expect("valid JSON");
    assert_eq!(v["status"], "advised");
    assert_eq!(v["actor"]["class"], "syn_rogue");
    assert_eq!(v["ranked"].as_array().map(Vec::len), Some(rec.ranked.len()));
    assert!(v["win_ci95"].is_array());
    // Catalog keys of the notes exist.
    let cat = dd_ui::Catalog::english();
    assert!(model.notes.iter().all(|n| cat.has(&n.key)));
}

#[test]
fn waiting_stale_and_stunned_states_give_no_ranking() {
    let c = synthetic::content();
    let brain = RuleBrain::default();
    let cat = dd_ui::Catalog::english();
    let mut snap = snapshot();
    snap.current_turn = Some(0); // the guard acted, the grunt is next
    let (m, rec) = advise(&brain, &c, &snap, opts());
    assert_eq!(rec.status, AdviceStatus::Waiting);
    assert!(m.actions.is_empty() && rec.ranked.is_empty());
    assert!(m.notes.iter().all(|n| cat.has(&n.key)));

    let mut snap = snapshot();
    snap.status = SnapshotStatus::StaleBlock;
    let (m, rec) = advise(&brain, &c, &snap, opts());
    assert_eq!(rec.status, AdviceStatus::NotInBattle);
    assert!(m.notes.iter().all(|n| cat.has(&n.key)));

    let mut snap = snapshot();
    snap.heroes[1].stunned = Some(1);
    let (_, rec) = advise(&brain, &c, &snap, opts());
    assert_eq!(rec.status, AdviceStatus::HeroStunned);
}

#[test]
fn same_state_same_hash_and_same_advice() {
    let c = synthetic::content();
    let a = advise(&RuleBrain::default(), &c, &snapshot(), opts()).1;
    let b = advise(&RuleBrain::default(), &c, &snapshot(), opts()).1;
    assert_eq!(a.state_hash, b.state_hash);
    assert_eq!(a.ranked, b.ranked);
    assert_eq!(a.win_p, b.win_p);
    let mut changed = snapshot();
    changed.enemies[0].hp = Some(5.0);
    assert_ne!(state_hash(&changed), a.state_hash);
}

/// Golden: ranked actions and fight estimate of the fixed synthetic state.
/// `DD_APP_BLESS=1` rewrites it.
#[test]
fn golden_advice_for_the_synthetic_fight() {
    let c = synthetic::content();
    let (_, rec) = advise(&RuleBrain::default(), &c, &snapshot(), opts());
    let other_pct = rec.other_pct;
    let mut text = String::new();
    for a in &rec.ranked {
        text.push_str(&format!(
            "{} {} {:.4} best_p {:.4} pct {} utility {:.4}\n",
            a.rank,
            a.short(),
            a.score,
            a.best_p.unwrap_or(f32::NAN),
            a.pct.map_or("-".to_owned(), |p| p.to_string()),
            a.utility.unwrap_or(f32::NAN)
        ));
    }
    text.push_str(&format!("other {:?}\n", other_pct));
    text.push_str(&format!(
        "win {:.4} ci {:?} rollouts {}/{}\n",
        rec.win_p.unwrap_or(f32::NAN),
        rec.win_ci95
            .map(|(l, h)| (format!("{l:.4}"), format!("{h:.4}"))),
        rec.rollouts_valid,
        rec.rollouts
    ));
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/advice_synthetic.txt");
    if std::env::var_os("DD_APP_BLESS").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &text).unwrap();
    }
    let want = std::fs::read_to_string(&path)
        .expect("golden missing; run with DD_APP_BLESS=1")
        .replace("\r\n", "\n");
    assert_eq!(text, want);
}

fn upstream(set: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../dd-save/tests/fixtures/upstream")
        .join(set)
}

#[test]
fn real_format_fixture_resolves_the_turn_and_refuses_unknown_content() {
    // A live battle written by the game (upstream MIT fixture, build 23941).
    let snap = read_snapshot(&upstream("profile1")).expect("reads");
    assert!(snap.is_live());
    assert!(next_actor(&snap).is_ok());
    // Synthetic content does not know the real classes: no advice, a reason.
    let (_, rec) = advise(&RuleBrain::default(), &synthetic::content(), &snap, opts());
    assert!(
        matches!(
            rec.status,
            AdviceStatus::Unreadable(_) | AdviceStatus::Waiting | AdviceStatus::HeroStunned
        ),
        "{:?}",
        rec.status
    );
    assert!(rec.ranked.is_empty());
}

fn temp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("dd-app-live-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn save_watch_delivers_once_per_settled_write() {
    let dir = temp_dir("watch").join("profile_3");
    std::fs::create_dir_all(&dir).unwrap();
    for f in ["persist.raid.json", "persist.roster.json"] {
        std::fs::copy(upstream("profile1").join(f), dir.join(f)).unwrap();
    }
    let settle = Duration::from_millis(30);
    let mut w = SaveWatch::new(&dir, settle).expect("opens");
    assert!(
        w.poll().is_none(),
        "first sight only starts the settle timer"
    );
    std::thread::sleep(settle * 2);
    let got = w.poll().expect("settled").expect("reads");
    assert!(got.snapshot.is_live());
    assert!(got.raid_mtime_ms.is_some());
    std::thread::sleep(settle * 2);
    assert!(w.poll().is_none(), "no change, no new delivery");
    // A rewrite (new mtime) is delivered again after it settles.
    std::thread::sleep(Duration::from_millis(20));
    let bytes = std::fs::read(dir.join("persist.raid.json")).unwrap();
    std::fs::write(dir.join("persist.raid.json"), bytes).unwrap();
    let f = std::fs::File::options()
        .write(true)
        .open(dir.join("persist.raid.json"))
        .unwrap();
    f.set_modified(std::time::SystemTime::now() + Duration::from_secs(5))
        .unwrap();
    drop(f);
    assert!(w.poll().is_none());
    std::thread::sleep(settle * 2);
    assert!(w.poll().expect("redelivered").is_ok());
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn save_watch_refuses_profile_0() {
    let dir = temp_dir("p0").join("profile_0");
    std::fs::create_dir_all(&dir).unwrap();
    assert!(SaveWatch::new(&dir, Duration::from_millis(10)).is_err());
    assert!(read_snapshot(&dir).is_err());
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

// ------------------------------------------------- screen + click flow ----

use dd_app::live::{advise_live, screen_vs_save};
use dd_app::screen::{Context, ScreenRead};

fn screen_read(actor: u8, selected: Option<u8>) -> ScreenRead {
    ScreenRead {
        context: Context::Combat,
        hero_hp: [Some(0.5), Some(1.0), Some(1.0), Some(1.0)],
        enemy_hp: [Some(1.0), Some(0.25), Some(1.0), Some(1.0)],
        acting_hero_rank: Some(actor),
        selected_slot: selected,
        selection_unknown: false,
        portrait: None,
        popup_button: None,
    }
}

#[test]
fn screen_actor_and_hp_override_the_lagging_save() {
    let c = synthetic::content();
    let snap = snapshot(); // the save says the rogue (rank 2) is next
    let r = screen_read(3, None); // the screen already shows the archer
    let (model, rec) = advise_live(&RuleBrain::default(), &c, &snap, Some(&r), opts());
    assert_eq!(rec.status, AdviceStatus::Advised);
    assert_eq!(rec.source, "screen+save");
    assert_eq!(rec.actor, Some((2, "syn_archer".into())));
    let obs = rec.observation.as_ref().unwrap();
    // Hero 1 at half of its maximum, enemy 2 at a quarter (rounded).
    assert_eq!(
        obs.heroes[0].hp,
        (obs.heroes[0].max_hp as f32 * 0.5).round() as i32
    );
    assert_eq!(
        obs.enemies[1].hp,
        (obs.enemies[1].max_hp as f32 * 0.25).round() as i32
    );
    // Step A: badges on commands only, at most three, the best first.
    assert_eq!(rec.step, "choose_command");
    assert!(!rec.badges.is_empty() && rec.badges.len() <= 3);
    assert!(rec.badges.iter().all(|(n, _, _, _)| n.starts_with("skill_")
        || n == "move"
        || n == "pass"
        || n == "retreat"));
    assert_eq!(rec.badges[0].1, 1);
    assert!(model.badges.is_some());
    // The registry of the combat screen is logged in full.
    assert!(rec.registry.len() >= 15);
    assert!(
        rec.registry
            .iter()
            .any(|(n, scored, _)| *n == "inventory_1" && !scored)
    );
    assert!(
        rec.registry
            .iter()
            .any(|(n, scored, _)| *n == "skill_1" && *scored)
    );
    let v: serde_json::Value = serde_json::from_str(&rec.to_json()).unwrap();
    assert_eq!(v["source"], "screen+save");
    assert_eq!(v["screen"]["acting_hero_rank"], 3);
    assert!(v["registry"].as_array().unwrap().len() >= 15);
}

#[test]
fn step_b_badges_targets_of_the_selected_skill() {
    let c = synthetic::content();
    let snap = snapshot();
    // Find the slot of the best action first (step A), then select it.
    let (_, a) = advise_live(
        &RuleBrain::default(),
        &c,
        &snap,
        Some(&screen_read(2, None)),
        opts(),
    );
    let best_slot: u8 = a.badges[0].0.trim_start_matches("skill_").parse().unwrap();
    let (_, b) = advise_live(
        &RuleBrain::default(),
        &c,
        &snap,
        Some(&screen_read(2, Some(best_slot))),
        opts(),
    );
    assert_eq!(b.step, format!("choose_target:{best_slot}"));
    assert!(b.badges.len() <= 3);
    // Badges are ordered by the number they show, and at least one is a
    // target (enemy or hero) of the selected skill.
    assert!(
        b.badges.windows(2).all(|w| w[0].3 >= w[1].3),
        "{:?}",
        b.badges
    );
    assert!(
        b.badges
            .iter()
            .any(|(n, _, _, _)| n.starts_with("enemy_") || n.starts_with("hero_"))
    );
}

#[test]
fn screen_vs_save_reports_actor_and_hp_agreement() {
    let c = synthetic::content();
    let snap = snapshot();
    let ok = ScreenRead {
        context: Context::Combat,
        hero_hp: [None; 4],
        enemy_hp: [None; 4],
        acting_hero_rank: Some(2),
        selected_slot: None,
        selection_unknown: false,
        portrait: None,
        popup_button: None,
    };
    let chk = screen_vs_save(&c, &snap, &ok);
    assert_eq!(chk.actor_screen, Some(2));
    assert_eq!(chk.actor_save, Some(2));
    assert_eq!(chk.hp_mismatches, 0);
    let bad = screen_read(1, None);
    let chk = screen_vs_save(&c, &snap, &bad);
    assert!(chk.hp_mismatches > 0);
    let v: serde_json::Value = serde_json::from_str(&chk.to_json(1, Some(5))).unwrap();
    assert_eq!(v["kind"], "screen_vs_save");
}

/// Goldens of the two click steps on the measured 1280x720 layout: scene
/// snapshots, exact. `DD_APP_BLESS=1` rewrites them.
#[test]
fn golden_click_steps_a_and_b() {
    let c = synthetic::content();
    let snap = snapshot();
    let (_, a) = advise_live(
        &RuleBrain::default(),
        &c,
        &snap,
        Some(&screen_read(2, None)),
        opts(),
    );
    let best_slot: u8 = a.badges[0].0.trim_start_matches("skill_").parse().unwrap();
    for (name, sel) in [("step_a", None), ("step_b", Some(best_slot))] {
        let (mut model, _) = advise_live(
            &RuleBrain::default(),
            &c,
            &snap,
            Some(&screen_read(2, sel)),
            opts(),
        );
        model.latency_ms = Some(0.1); // timing varies; fixed for the snapshot
        let sc = dd_ui::layout(
            &model,
            &dd_ui::Catalog::english(),
            &dd_ui::FontSet::embedded(),
            &dd_ui::AnchorSet::dd1_for_client(1280, 720),
            1280,
            720,
            &dd_ui::LayoutOptions {
                max_rows: 5,
                ..Default::default()
            },
        );
        let snapshot = sc.snapshot();
        let badges = snapshot
            .lines()
            .filter(|l| l.starts_with("text") && l.contains("#181008ff") && l.contains(" · "))
            .count();
        assert!((1..=3).contains(&badges), "{name}: {badges}");
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/golden/{name}_1280x720.scene.txt"));
        if std::env::var_os("DD_APP_BLESS").is_some() {
            std::fs::write(&path, &snapshot).unwrap();
        }
        let want = std::fs::read_to_string(&path)
            .expect("golden missing; run with DD_APP_BLESS=1")
            .replace("\r\n", "\n");
        assert_eq!(snapshot, want, "{name}");
    }
}

/// Visible text of the HUD scene as lines.
fn scene_snapshot(model: &dd_ui::HudModel) -> String {
    dd_ui::layout(
        model,
        &dd_ui::Catalog::english(),
        &dd_ui::FontSet::embedded(),
        &dd_ui::AnchorSet::dd1_for_client(1280, 720),
        1280,
        720,
        &dd_ui::LayoutOptions {
            max_rows: 5,
            ..Default::default()
        },
    )
    .snapshot()
}

/// D-068: the number on every row is the probability that the action is
/// the best press now. Over all legal actions the whole percents sum to
/// 100 (rows plus the "other" line), rows are ordered by it, nothing is
/// negative, the headline is "n/a" for both scopes and never takes a value
/// from the fight estimate, and no label says "fight".
#[test]
fn percents_sum_to_100_and_the_headline_is_na() {
    let c = synthetic::content();
    let snap = snapshot();
    for sel in [None, Some(1u8), Some(2), Some(3)] {
        let (model, rec) = advise_live(
            &RuleBrain::default(),
            &c,
            &snap,
            Some(&screen_read(2, sel)),
            opts(),
        );
        assert_eq!(model.score_kind, dd_ui::ScoreKind::BestPress);
        assert!(!rec.estimate_invalid);
        let pcts: Vec<u32> = model
            .actions
            .iter()
            .map(|a| u32::from(a.pct.expect("pct")))
            .collect();
        let other = u32::from(model.other_pct.unwrap_or(0));
        assert_eq!(pcts.iter().sum::<u32>() + other, 100, "{sel:?}");
        let probs: Vec<f32> = model.actions.iter().map(|a| a.prob.unwrap()).collect();
        assert!(probs.windows(2).all(|w| w[0] >= w[1]), "{probs:?}");
        assert!((probs.iter().sum::<f32>() - 1.0).abs() < 1e-3);
        // The log carries the same numbers.
        assert_eq!(
            rec.ranked.iter().map(|a| a.pct).collect::<Vec<_>>(),
            model.actions.iter().map(|a| a.pct).collect::<Vec<_>>()
        );
        assert!(
            rec.ranked
                .iter()
                .all(|a| a.best_p.is_some() && a.utility.is_some())
        );
        assert!(rec.win_p.is_some(), "fight estimate stays a diagnostic");
        // Headline: n/a, uncalibrated, no value from the fight estimate.
        assert_eq!(model.win.len(), 2);
        for w in &model.win {
            assert_eq!(w.p, None);
            assert_eq!(w.ci95, None);
            assert!(!w.calibrated);
            assert!(matches!(
                w.source,
                Some(dd_ui::EstimateSource::NotSimulated(_))
            ));
        }
        let text = scene_snapshot(&model);
        assert!(text.contains("\"chance this is the best press\""), "{text}");
        assert!(text.contains("\"uncalibrated\""));
        assert!(text.contains("\"n/a: no expedition simulation yet\""));
        assert!(text.contains("\"n/a: no campaign simulation yet\""));
        let lower = text.to_lowercase();
        assert!(!lower.contains("fight"), "{text}");
        assert!(!lower.contains("hp lost"), "{text}");
        // No negative numbers anywhere in the visible text.
        for l in text.lines().filter(|l| l.starts_with("text")) {
            let quoted = l.split('"').nth(1).unwrap_or("");
            assert!(!quoted.starts_with('-') || quoted.contains("hero"), "{l}");
            assert!(!quoted.contains("-1") || !quoted.contains('%'), "{l}");
        }
    }
}

/// Click flow (D-068, design 4 step 7): in step A each badge is the sum of
/// the rows of its command; in step B the targets of the selected skill
/// are renormalized to 100.
#[test]
fn badges_are_sums_in_step_a_and_renormalized_in_step_b() {
    let c = synthetic::content();
    let snap = snapshot();
    let (model, rec) = advise_live(
        &RuleBrain::default(),
        &c,
        &snap,
        Some(&screen_read(2, None)),
        opts(),
    );
    assert_eq!(rec.step, "choose_command");
    let badges = model.badges.as_ref().unwrap();
    assert!(!badges.is_empty());
    for h in badges.iter().filter(|h| h.badge) {
        let want: u32 = model
            .actions
            .iter()
            .filter(|a| a.highlights.first() == Some(&h.anchor))
            .map(|a| u32::from(a.pct.unwrap()))
            .sum();
        assert_eq!(h.pct.map(u32::from), Some(want), "{:?}", h.anchor);
    }
    let best_slot: u8 = rec.badges[0]
        .0
        .trim_start_matches("skill_")
        .parse()
        .unwrap();
    let (model, rec) = advise_live(
        &RuleBrain::default(),
        &c,
        &snap,
        Some(&screen_read(2, Some(best_slot))),
        opts(),
    );
    assert_eq!(rec.step, format!("choose_target:{best_slot}"));
    let badges = model.badges.as_ref().unwrap();
    let targets: u32 = badges
        .iter()
        .filter(|h| {
            h.badge
                && matches!(
                    h.anchor,
                    dd_ui::AnchorId::EnemyRank(_) | dd_ui::AnchorId::HeroRank(_)
                )
        })
        .map(|h| u32::from(h.pct.unwrap()))
        .sum();
    let n_targets = model
        .actions
        .iter()
        .filter(|a| a.highlights.first() == Some(&dd_ui::AnchorId::SkillSlot(best_slot)))
        .count();
    // With at most three badges the shown targets sum to 100 only when all
    // targets fit; otherwise to at most 100.
    if n_targets <= 3 {
        assert_eq!(targets, 100);
    } else {
        assert!(targets <= 100);
    }
}

/// D-070 invariant, where the code exists today: the badge with its number
/// is in the rendered frame for every click the advice proposes (the
/// logged value is the drawn value). A badge on an unverified anchor is
/// not drawn, and then the HUD says so (fail closed: no number, no click).
#[test]
fn the_badge_with_its_number_is_rendered_for_every_proposed_click() {
    let c = synthetic::content();
    let snap = snapshot();
    let anchors = dd_ui::AnchorSet::dd1_for_client(1280, 720);
    for sel in [None, Some(1u8), Some(2), Some(3)] {
        let (model, rec) = advise_live(
            &RuleBrain::default(),
            &c,
            &snap,
            Some(&screen_read(2, sel)),
            opts(),
        );
        let text = scene_snapshot(&model);
        let badges = model.badges.as_ref().unwrap();
        for h in badges.iter().filter(|h| h.badge) {
            let pct = h.pct.expect("a badge in a valid estimate has a number");
            let label = if pct == 0 && h.prob.is_some_and(|p| p > 0.0) {
                format!("{} · <1%", h.rank)
            } else {
                format!("{} · {pct}%", h.rank)
            };
            if anchors.unverified.contains(&h.anchor) || anchors.get(h.anchor).is_none() {
                continue;
            }
            assert!(
                text.contains(&format!("\"{label}\"")),
                "{sel:?}: {label}\n{text}"
            );
        }
        // The number in the log is the number drawn.
        let logged: Vec<_> = rec.badges.iter().map(|b| (b.1, b.3)).collect();
        let shown: Vec<_> = badges
            .iter()
            .filter(|h| h.badge)
            .map(|h| (h.rank, h.pct))
            .collect();
        assert_eq!(logged, shown);
    }
}

/// Design 4 saturation: when every action is within the indifference
/// margin, the percents are (nearly) equal and the HUD says so.
#[test]
fn a_huge_margin_makes_a_near_tie_and_the_hud_says_so() {
    let c = synthetic::content();
    let snap = snapshot();
    let mut o = opts();
    o.weights.eps = 1000.0;
    let (model, rec) = advise_live(
        &RuleBrain::default(),
        &c,
        &snap,
        Some(&screen_read(2, None)),
        o,
    );
    assert!(rec.near_tie);
    assert!(model.notes.iter().any(|n| n.key == "live-near-tie"));
    let pcts: Vec<u8> = model.actions.iter().filter_map(|a| a.pct).collect();
    let (lo, hi) = (pcts.iter().min().unwrap(), pcts.iter().max().unwrap());
    assert!(hi - lo <= 1, "{pcts:?}");
    assert_eq!(pcts.iter().map(|p| u32::from(*p)).sum::<u32>(), 100);
}

/// An estimate with stalled rollouts is "n/a", reported, never guessed.
#[test]
fn stalled_rollouts_give_no_percents() {
    let c = synthetic::content();
    let snap = snapshot();
    let mut o = opts();
    o.max_rollout_steps = 1;
    let (model, rec) = advise_live(
        &RuleBrain::default(),
        &c,
        &snap,
        Some(&screen_read(2, None)),
        o,
    );
    assert!(rec.estimate_invalid);
    assert!(
        model
            .actions
            .iter()
            .all(|a| a.pct.is_none() && a.prob.is_none())
    );
    assert!(model.notes.iter().any(|n| n.key == "live-estimate-invalid"));
    assert!(rec.badges.iter().all(|b| b.3.is_none()));
    let v: serde_json::Value = serde_json::from_str(&rec.to_json()).unwrap();
    assert_eq!(v["estimate_invalid"], true);
}

/// The percents are identical between runs (same state, seed, rollouts).
#[test]
fn percents_are_deterministic() {
    let c = synthetic::content();
    let snap = snapshot();
    let go = || {
        advise_live(
            &RuleBrain::default(),
            &c,
            &snap,
            Some(&screen_read(2, None)),
            opts(),
        )
        .0
    };
    let (a, b) = (go(), go());
    assert_eq!(a.actions, b.actions);
    assert_eq!(a.other_pct, b.other_pct);
}

// ------------------------------------------------------------- max HP ----

use dd_save::views::SnapshotBuff;
use dd_sim::{Content, SimRules};

/// Synthetic content with the live run's armour bases (crusader 33,
/// highwayman 23, plague doctor 22, vestal 24 on the four synthetic
/// classes) and invented max HP quirks shaped like the data's (`tough`
/// +10 %, `fragile` -10 %, `soft` -5 %, a -10 % disease).
fn hp_content() -> Content {
    let mut g = synthetic::game_data();
    let mut d = dd_data::Diagnostics::new();
    let buffs = r#"{"buffs": [
     {"id": "syn_maxhp_up", "stat_type": "combat_stat_multiply", "stat_sub_type": "max_hp", "amount": 0.1, "rule_type": "always"},
     {"id": "syn_maxhp_down", "stat_type": "combat_stat_multiply", "stat_sub_type": "max_hp", "amount": -0.1, "rule_type": "always"},
     {"id": "syn_maxhp_bit", "stat_type": "combat_stat_multiply", "stat_sub_type": "max_hp", "amount": -0.05, "rule_type": "always"},
     {"id": "syn_maxhp_lit", "stat_type": "combat_stat_multiply", "stat_sub_type": "max_hp", "amount": 0.5, "rule_type": "lightabove", "rule_data": {"float": 75, "string": ""}},
     {"id": "syn_maxhp_bare", "stat_type": "combat_stat_multiply", "stat_sub_type": "max_hp", "amount": 0.2, "rule_type": "no_trinkets", "is_false_rule": false, "rule_data": {"float": 0, "string": ""}},
     {"id": "syn_stun_down", "stat_type": "resistance", "stat_sub_type": "stun", "amount": -0.15, "rule_type": "always"},
     {"id": "syn_trap_down", "stat_type": "resistance", "stat_sub_type": "trap", "amount": -0.15, "rule_type": "always"},
     {"id": "syn_def_up", "stat_type": "combat_stat_add", "stat_sub_type": "defense_rating", "amount": 0.1, "rule_type": "always"},
     {"id": "syn_poison_chance", "stat_type": "poison_chance", "stat_sub_type": "", "amount": 0.1, "rule_type": "always"},
     {"id": "syn_stun_up", "stat_type": "resistance", "stat_sub_type": "stun", "amount": 0.25, "rule_type": "always"},
     {"id": "syn_prot_virtued", "stat_type": "combat_stat_add", "stat_sub_type": "protection_rating", "amount": 0.15, "rule_type": "virtued"},
     {"id": "syn_ring_hp", "stat_type": "combat_stat_multiply", "stat_sub_type": "max_hp", "amount": 0.1, "rule_type": "always"},
     {"id": "syn_ring_acc", "stat_type": "combat_stat_add", "stat_sub_type": "attack_rating", "amount": 0.05, "rule_type": "always"},
     {"id": "syn_locket_odd", "stat_type": "combat_stat_multiply", "stat_sub_type": "max_hp", "amount": 0.3, "rule_type": "lightabove", "rule_data": {"float": 75, "string": ""}}
    ]}"#;
    for b in dd_data::buffs::parse_buffs(buffs, &mut d) {
        g.buffs.insert(b.id.clone(), b);
    }
    let quirks = r#"{"quirks": [
     {"id": "syn_tough", "is_positive": true, "is_disease": false, "buffs": ["syn_maxhp_up"]},
     {"id": "syn_fragile", "is_positive": false, "is_disease": false, "buffs": ["syn_maxhp_down"]},
     {"id": "syn_soft", "is_positive": false, "is_disease": false, "buffs": ["syn_maxhp_bit"]},
     {"id": "syn_lit", "is_positive": true, "is_disease": false, "buffs": ["syn_maxhp_lit"]},
     {"id": "syn_runs", "is_positive": false, "is_disease": true, "buffs": ["syn_maxhp_down"], "random_chance": 1},
     {"id": "syn_natural", "is_positive": true, "is_disease": false, "buffs": ["syn_maxhp_bare"]}
    ]}"#;
    for q in dd_data::quirks::parse_quirks(quirks, &mut d) {
        g.quirks.insert(q.id.clone(), q);
    }
    // Invented trinkets: `syn_ring` (guard class only) +10 % max HP and +5
    // accuracy; `syn_locket` has only a buff under a rule the simulator
    // cannot evaluate.
    let trinkets = r#"{"entries": [
     {"id": "syn_ring", "buffs": ["syn_ring_hp", "syn_ring_acc"], "hero_class_requirements": ["syn_guard"], "rarity": "rare"},
     {"id": "syn_locket", "buffs": ["syn_locket_odd"], "hero_class_requirements": [], "rarity": "common"}
    ]}"#;
    for t in dd_data::trinkets::parse_trinkets(trinkets, &mut d) {
        g.trinkets.insert(t.id.clone(), t);
    }
    // Shaped like the data's `fearful` (affliction: -10 % max HP, -15 %
    // stun and trap resistance, +10 % dodge) and `stalwart` (virtue: +25 %
    // stun resistance, +15 % PROT under `virtued`); `syn_odd` has a buff
    // the simulator does not model.
    let traits = r#"{"traits": [
     {"id": "syn_fearful", "overstress_type": "affliction", "buff_ids": ["syn_maxhp_down", "syn_stun_down", "syn_trap_down", "syn_def_up"], "combat_start_turn_act_outs": [], "reaction_act_outs": []},
     {"id": "syn_stalwart", "overstress_type": "virtue", "buff_ids": ["syn_stun_up", "syn_prot_virtued"], "combat_start_turn_act_outs": [], "reaction_act_outs": []},
     {"id": "syn_odd", "overstress_type": "affliction", "buff_ids": ["syn_maxhp_down", "syn_poison_chance"], "combat_start_turn_act_outs": [], "reaction_act_outs": []}
    ]}"#;
    for t in dd_data::traits::parse_traits(traits, &mut d) {
        g.traits.insert(t.id.clone(), t);
    }
    let mut c = Content::from_game_data(&g, SimRules::fallback());
    for (class, hp) in [
        ("syn_guard", 33),
        ("syn_rogue", 23),
        ("syn_archer", 22),
        ("syn_healer", 24),
    ] {
        let i = c.hero(class).unwrap() as usize;
        c.heroes[i].armours[0].as_mut().unwrap().hp = hp;
    }
    c
}

/// Wiring test of quirk and save-buff multipliers: all modifiers (a +10 %
/// district buff in the save, `tough`, `fragile`, `soft`) are invented to
/// exercise the code paths; the real profile_1 crusader got its 40 from the
/// `natural` quirk (see `profile_1_shaped_party_matches_the_game_bars`).
/// No real save content.
fn hp_snapshot() -> BattleSnapshot {
    let mut snap = snapshot();
    let hp = [24.6, 11.0, 8.0, 7.0];
    let quirks: [&[&str]; 4] = [
        &["syn_tough", "syn_lit"],
        &["syn_fragile"],
        &["syn_soft"],
        &[],
    ];
    for (i, h) in snap.heroes.iter_mut().enumerate() {
        h.hp = Some(hp[i]);
        h.quirks = quirks[i].iter().map(|q| (*q).to_owned()).collect();
    }
    let buff = |stat_type: i32, amount: f32, rule: i32| SnapshotBuff {
        id: Some("syn_district".into()),
        stat_type: Some(stat_type),
        stat_sub_type: Some("max_hp".into()),
        amount: Some(amount),
        duration: Some(-1),
        duration_type: Some("after_turn".into()),
        source_guid: Some(0),
        rule: Some(rule),
    };
    // Counted: unconditional multiplier. Ignored: a conditional one.
    snap.heroes[0].buffs = vec![buff(3, 0.1, 0), buff(3, 0.5, 14)];
    snap
}

#[test]
fn hero_max_hp_includes_quirks_and_save_buffs_like_the_game() {
    let c = hp_content();
    let snap = hp_snapshot();
    let live = battle_state(&c, &snap, 1).expect("builds");
    let s = &live.state;
    assert_eq!(s.max_hp[..4], [40, 21, 21, 24]);
    assert_eq!(s.hp[..4], [25, 11, 8, 7]);
    // The observation the brain sees carries the same values.
    let obs = dd_app::live::observation(&c, s);
    assert_eq!(obs.heroes[0].max_hp, 40);
    assert_eq!(obs.heroes[0].hp, 25);
    // `syn_lit`'s max HP buff (rule `lightabove`) is dropped and reported.
    assert!(live.omitted.contains(&"quirk max HP conditions"));
    // The screen check (first-click party gate) compares against the same
    // maxima: the game's bars agree; with the armour value alone the
    // crusader read 24.6/33 = 0.75 against the game's 0.625.
    let r = ScreenRead {
        context: Context::Combat,
        hero_hp: [
            Some(25.0 / 40.0),
            Some(11.0 / 21.0),
            Some(8.0 / 21.0),
            Some(7.0 / 24.0),
        ],
        enemy_hp: [None; 4],
        acting_hero_rank: Some(2),
        selected_slot: None,
        selection_unknown: false,
        portrait: None,
        popup_button: None,
    };
    let chk = screen_vs_save(&c, &snap, &r);
    // Hero 1 has `syn_lit` (max HP buff under a rule the save cannot
    // decide): no comparison value, so the party gate fails closed for it.
    assert_eq!(chk.hp.len(), 3);
    assert!(chk.hp.iter().all(|(u, _, _)| u != "hero_1"));
    for (u, screen, save) in &chk.hp {
        assert!((screen - save).abs() <= 0.02, "{u}: {screen} vs {save}");
    }
    let mut plain = snap.clone();
    for h in &mut plain.heroes {
        h.quirks.clear();
        h.buffs.clear();
    }
    assert!(screen_vs_save(&c, &plain, &r).hp_mismatches > 0);
}

#[test]
fn a_disease_the_hero_has_counts_once_and_trinkets_are_reported() {
    let c = hp_content();
    let mut snap = hp_snapshot();
    snap.heroes[3].quirks = vec!["syn_runs".into()];
    snap.heroes[3].trinkets = vec!["syn_charm".into()];
    let live = battle_state(&c, &snap, 1).expect("builds");
    let s = &live.state;
    assert_eq!(s.max_hp[3], 22); // 24 x 0.9 = 21.6
    let runs = c.diseases.iter().position(|d| d.id == "syn_runs").unwrap();
    assert_ne!(s.diseases[3] & (1u64 << runs), 0);
    assert!(live.omitted.contains(&"trinkets"));
    assert!(
        !battle_state(&c, &hp_snapshot(), 1)
            .unwrap()
            .omitted
            .contains(&"trinkets")
    );
    let mut plain = hp_snapshot();
    plain.heroes[0].quirks = vec!["syn_tough".into()];
    let omitted = battle_state(&c, &plain, 1).unwrap().omitted;
    assert!(!omitted.contains(&"quirk max HP conditions"));
}

#[test]
fn a_known_trinket_adds_its_max_hp_and_stats_and_fails_safe_otherwise() {
    use dd_sim::content::StatKind;
    let c = hp_content();
    let mut snap = profile_1_shaped();
    // The ring on the guard class (base 33, `natural` +20 % only without
    // trinkets): 33 x 1.1 = 36.3 -> 36; the accuracy buff is in the state.
    snap.heroes[0].trinkets = vec!["syn_ring".into()];
    let live = battle_state(&c, &snap, 1).expect("builds");
    assert_eq!(live.state.max_hp[0], 36);
    assert!(!live.omitted.contains(&"trinkets"), "{:?}", live.omitted);
    assert!(
        live.state.buffs[0]
            .iter()
            .flatten()
            .any(|b| b.stat == StatKind::Acc
                && (b.amount - 0.05).abs() < 1e-6
                && b.rounds == dd_sim::state::PERMANENT)
    );
    // The same ring on another class: class restriction, not applied,
    // reported.
    let mut snap = profile_1_shaped();
    snap.heroes[1].trinkets = vec!["syn_ring".into()];
    let live = battle_state(&c, &snap, 1).expect("builds");
    assert_eq!(live.state.max_hp[1], 21);
    assert!(live.omitted.contains(&"trinkets"));
    // A trinket whose only buff is under an unevaluable rule: unresolved.
    let mut snap = profile_1_shaped();
    snap.heroes[2].trinkets = vec!["syn_locket".into()];
    let live = battle_state(&c, &snap, 1).expect("builds");
    assert_eq!(live.state.max_hp[2], 20);
    assert!(live.omitted.contains(&"trinkets"));
    assert!(live.unsupported.iter().any(|u| u.contains("syn_locket")));
}

fn full_hp_read() -> ScreenRead {
    ScreenRead {
        context: Context::Combat,
        hero_hp: [Some(1.0); 4],
        enemy_hp: [None; 4],
        acting_hero_rank: Some(2),
        selected_slot: None,
        selection_unknown: false,
        portrait: None,
        popup_button: None,
    }
}

#[test]
fn an_unresolved_trinket_has_no_screen_value_even_at_full_hp() {
    let c = hp_content();
    let r = full_hp_read();
    // Resolved trinket (guard 33 x 1.1 -> 36), everyone at full HP: agrees.
    let mut snap = profile_1_shaped();
    snap.heroes[0].trinkets = vec!["syn_ring".into()];
    for (h, hp) in snap.heroes.iter_mut().zip([36.0, 20.7, 19.8, 24.0]) {
        h.hp = Some(hp);
    }
    let chk = screen_vs_save(&c, &snap, &r);
    assert_eq!(chk.hp.len(), 4);
    assert_eq!(chk.hp_mismatches, 0);
    // The same party, one hero wearing a trinket the data cannot resolve:
    // that hero is missing from the comparison, which the gate treats as a
    // party mismatch (`hero_hp.len() != heroes`).
    for id in ["syn_locket", "syn_unknown_trinket"] {
        let mut snap2 = snap.clone();
        snap2.heroes[2].trinkets = vec![id.into()];
        let chk = screen_vs_save(&c, &snap2, &r);
        assert_eq!(chk.hp.len(), 3, "{id}");
        assert!(chk.hp.iter().all(|(u, _, _)| u != "hero_3"), "{id}");
    }
}

#[test]
fn a_save_hp_above_the_computed_maximum_is_a_mismatch() {
    let c = hp_content();
    let mut snap = profile_1_shaped();
    snap.heroes[3].hp = Some(40.0); // the maximum resolves to 24
    let chk = screen_vs_save(&c, &snap, &full_hp_read());
    assert!(chk.hp_mismatches > 0, "{:?}", chk.hp);
}

#[test]
fn hero_level_comes_from_the_save_xp_and_the_mode() {
    let c = hp_content();
    let mut snap = profile_1_shaped();
    snap.game_mode = Some("darkest".into());
    snap.heroes[0].resolve_xp = Some(14); // level 3 in the darkest table
    snap.heroes[1].resolve_xp = None; // unreadable: level unknown
    let live = battle_state(&c, &snap, 1).expect("builds");
    let base = c.heroes[c.hero("syn_guard").unwrap() as usize]
        .resist
        .unwrap();
    let lvl0 = {
        let mut s2 = snap.clone();
        s2.heroes[0].resolve_xp = Some(0);
        battle_state(&c, &s2, 1).unwrap().state.stats[0].resist
    };
    assert!((lvl0.stun - base.stun).abs() < 1e-6);
    let r = live.state.stats[0].resist;
    assert!((r.stun - (base.stun + 0.3)).abs() < 1e-5);
    assert!((r.disease - base.disease).abs() < 1e-6);
    assert!(
        live.approximated
            .iter()
            .any(|a| a.contains("resolve level unknown"))
    );
}

/// Shaped like the profile_1 party of the live run of 2026-12-13 (no real
/// save content): a crusader with a `natural`-like quirk (+20 % max HP
/// under `no_trinkets`) and no trinkets, two `fearful`-like afflicted
/// heroes (-10 %), one `stalwart`-like virtuous hero. The game's bars gave
/// maxima 40 / ~20.7 / ~19.8 / 24 for current HP 24.6 / 11 / 8 / 7.
fn profile_1_shaped() -> BattleSnapshot {
    let mut snap = snapshot();
    let hp = [24.6, 11.0, 8.0, 7.0];
    for (i, h) in snap.heroes.iter_mut().enumerate() {
        h.hp = Some(hp[i]);
    }
    snap.heroes[0].quirks = vec!["syn_natural".into()];
    snap.heroes[1].affliction = Some("syn_fearful".into());
    snap.heroes[2].affliction = Some("syn_fearful".into());
    snap.heroes[3].virtue = Some("syn_stalwart".into());
    snap
}

#[test]
fn profile_1_shaped_party_matches_the_game_bars() {
    let c = hp_content();
    let snap = profile_1_shaped();
    let live = battle_state(&c, &snap, 1).expect("builds");
    let s = &live.state;
    // 33 x 1.2 = 39.6, 23 x 0.9 = 20.7, 22 x 0.9 = 19.8, 24.
    assert_eq!(s.max_hp[..4], [40, 21, 20, 24]);
    assert_eq!(s.hp[..4], [25, 11, 8, 7]);
    assert!(s.has(1, flag::AFFLICTED) && s.has(2, flag::AFFLICTED));
    assert!(s.has(3, flag::VIRTUOUS) && !s.has(0, flag::AFFLICTED | flag::VIRTUOUS));
    // Modelled trait buffs are on the heroes for the whole battle: stun
    // resistance -15 % and dodge +10 % for the afflicted, stun +25 % and
    // PROT +15 % (`virtued`) for the virtuous; trap resistance is dropped.
    let stats = |slot: usize| -> Vec<(dd_sim::content::StatKind, f32)> {
        s.buffs[slot]
            .iter()
            .flatten()
            .map(|b| (b.stat, b.amount))
            .collect()
    };
    use dd_sim::content::StatKind;
    assert_eq!(
        stats(1),
        [(StatKind::ResStun, -0.15), (StatKind::Dodge, 0.1)]
    );
    assert_eq!(
        stats(3),
        [(StatKind::ResStun, 0.25), (StatKind::Prot, 0.15)]
    );
    assert!(stats(0).is_empty());
    assert!(live.omitted.contains(&"affliction act-outs"));
    assert!(
        !live
            .omitted
            .contains(&"affliction/virtue effects (partial)")
    );
    assert!(!live.omitted.contains(&"quirk max HP conditions"));
    // The game's bars (pixel fills of the live run) agree with these maxima.
    let r = ScreenRead {
        context: Context::Combat,
        hero_hp: [
            Some(42.0 / 67.0),
            Some(35.0 / 66.0),
            Some(27.0 / 66.0),
            Some(19.0 / 66.0),
        ],
        enemy_hp: [None; 4],
        acting_hero_rank: Some(2),
        selected_slot: None,
        selection_unknown: false,
        portrait: None,
        popup_button: None,
    };
    let chk = screen_vs_save(&c, &snap, &r);
    assert_eq!(chk.hp.len(), 4);
    for (u, screen, save) in &chk.hp {
        assert!((screen - save).abs() <= 0.02, "{u}: {screen} vs {save}");
    }
    // Without the trait and the quirk the bars disagree (the gate's
    // party_mismatch of the live run).
    let mut plain = snap.clone();
    for h in &mut plain.heroes {
        h.quirks.clear();
        h.affliction = None;
        h.virtue = None;
    }
    assert!(screen_vs_save(&c, &plain, &r).hp_mismatches > 0);
}

#[test]
fn no_trinkets_rule_and_unknown_trait_effects_are_handled() {
    let c = hp_content();
    // With a trinket the `no_trinkets` bonus does not apply (and trinkets
    // are reported as unresolved).
    let mut snap = profile_1_shaped();
    snap.heroes[0].trinkets = vec!["syn_charm".into()];
    let live = battle_state(&c, &snap, 1).expect("builds");
    assert_eq!(live.state.max_hp[0], 33);
    assert!(live.omitted.contains(&"trinkets"));
    // A trait buff the simulator does not model, and an unknown trait id.
    let mut snap = profile_1_shaped();
    snap.heroes[1].affliction = Some("syn_odd".into());
    let live = battle_state(&c, &snap, 1).expect("builds");
    assert_eq!(live.state.max_hp[1], 21);
    assert!(
        live.omitted
            .contains(&"affliction/virtue effects (partial)")
    );
    let mut snap = profile_1_shaped();
    snap.heroes[2].affliction = Some("syn_unknown".into());
    let live = battle_state(&c, &snap, 1).expect("builds");
    assert_eq!(live.state.max_hp[2], 22);
    assert!(
        live.omitted
            .contains(&"affliction/virtue effects (partial)")
    );
}

// ------------------------------------------------- monster HP by mode ----

/// The live run of 2026-12-13 was on a `bloodmoon` profile: skeletons with
/// 15 max HP in the data showed 18 in the game (modifier 0.2 of the mode's
/// rules). Synthetic grunts (15 in the data) stand in for them.
#[test]
fn enemy_max_hp_follows_the_profile_mode() {
    let mut c = synthetic::content();
    c.mode_monster_max_hp.insert("bloodmoon".into(), 0.2);
    let mut snap = snapshot();
    snap.enemies[0].hp = Some(5.0);
    snap.game_mode = Some("bloodmoon".into());
    let live = battle_state(&c, &snap, 1).expect("builds");
    assert_eq!(live.state.max_hp[SIDE], 18);
    assert_eq!(live.state.hp[SIDE], 5);
    assert!(!live.omitted.contains(&"monster HP mode scaling"));
    assert!(live.omitted.contains(&"summoned monster HP mode scaling"));
    // The screen check uses the same maximum: 5/18 on the bar agrees.
    let mut r = screen_read(2, None);
    r.hero_hp = [None; 4];
    r.enemy_hp = [Some(5.0 / 18.0), None, None, None];
    let chk = screen_vs_save(&c, &snap, &r);
    assert_eq!(chk.hp.len(), 1);
    assert_eq!(chk.hp_mismatches, 0, "{:?}", chk.hp);
    // Darkest: data value, nothing omitted for the mode.
    snap.game_mode = Some("darkest".into());
    let live = battle_state(&c, &snap, 1).expect("builds");
    assert_eq!(live.state.max_hp[SIDE], 15);
    assert!(!live.omitted.iter().any(|o| o.contains("HP mode scaling")));
    // Unknown or unread mode: data value, reported.
    for mode in [None, Some("stygian_x")] {
        snap.game_mode = mode.map(str::to_owned);
        let live = battle_state(&c, &snap, 1).expect("builds");
        assert_eq!(live.state.max_hp[SIDE], 15);
        assert!(live.omitted.contains(&"monster HP mode scaling"));
    }
    // A bloodmoon profile whose mode layer was not found: unknown too.
    let plain = synthetic::content();
    snap.game_mode = Some("bloodmoon".into());
    let live = battle_state(&plain, &snap, 1).expect("builds");
    assert_eq!(live.state.max_hp[SIDE], 15);
    assert!(live.omitted.contains(&"monster HP mode scaling"));
}

#[test]
fn enemy_max_hp_rounds_and_stays_positive() {
    use dd_app::live::enemy_max_hp;
    assert_eq!(enemy_max_hp(15, Some(0.2)), 18);
    assert_eq!(enemy_max_hp(8, Some(0.2)), 10); // 9.6
    assert_eq!(enemy_max_hp(15, None), 15);
    assert_eq!(enemy_max_hp(1, Some(-5.0)), 1);
    assert_eq!(enemy_max_hp(15, Some(f32::NAN)), 15);
}

#[test]
fn unknown_selection_starts_with_the_skill_step() {
    let c = synthetic::content();
    let snap = snapshot();
    let mut r = screen_read(2, Some(2));
    r.selection_unknown = true;
    let (_, rec) = advise_live(&RuleBrain::default(), &c, &snap, Some(&r), opts());
    assert_eq!(rec.step, "choose_command");
    assert!(
        rec.badges
            .iter()
            .all(|(n, _, _, _)| !n.starts_with("enemy_") && !n.starts_with("hero_"))
    );
    let v: serde_json::Value = serde_json::from_str(&rec.to_json()).unwrap();
    assert_eq!(v["screen"]["selected_slot"], "unknown");
    // A known selection still goes to the target step.
    let (_, rec) = advise_live(
        &RuleBrain::default(),
        &c,
        &snap,
        Some(&screen_read(2, Some(2))),
        opts(),
    );
    assert_eq!(rec.step, "choose_target:2");
}

/// D-073 (proposed): while a popup covers the game the HUD draws no panel
/// and one badge "1 · 100%" on the popup's single dismiss button. The
/// registry flags the measured close X verified and the continue button not
/// (it sits on Embark), so with the real set only the close badge is drawn;
/// the golden uses a test anchor set that treats the continue position as
/// verified too. `DD_APP_BLESS=1` rewrites the golden.
#[test]
fn golden_popup_badge_and_unverified_buttons_draw_nothing() {
    use dd_app::screen::PopupButton;
    let opts = dd_ui::LayoutOptions {
        show_panel: false,
        ..Default::default()
    };
    let draw = |button, anchors: &dd_ui::AnchorSet| {
        dd_ui::layout(
            &dd_app::advice::popup_model(button),
            &dd_ui::Catalog::english(),
            &dd_ui::FontSet::embedded(),
            anchors,
            1280,
            720,
            &opts,
        )
    };
    // Real registry: the close X is verified (badge, no panel); continue is not.
    let real = dd_ui::AnchorSet::dd1_for_client(1280, 720);
    let sc = draw(Some(PopupButton::Close), &real);
    assert_eq!(sc.badge_anchors, vec![dd_ui::AnchorId::PopupDismissClose]);
    assert_eq!(sc.panel.w, 0.0);
    let sc = draw(Some(PopupButton::BottomCentre), &real);
    assert!(sc.items.is_empty() && sc.badge_anchors.is_empty());
    assert_eq!(sc.panel.w, 0.0);
    // No button recognised: nothing.
    assert!(draw(None, &real).items.is_empty());
    // Test set with the dismiss anchors treated as verified.
    let mut shown = real.clone();
    shown.unverified.clear();
    for (name, b) in [
        ("popup_close", PopupButton::Close),
        ("popup_continue", PopupButton::BottomCentre),
    ] {
        let snapshot = draw(Some(b), &shown).snapshot();
        assert_eq!(
            snapshot.lines().filter(|l| l.contains("1 · 100%")).count(),
            1
        );
        assert!(!snapshot.contains("Advice"), "no combat panel: {name}");
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/golden/{name}_1280x720.scene.txt"));
        if std::env::var_os("DD_APP_BLESS").is_some() {
            std::fs::write(&path, &snapshot).unwrap();
        }
        let want = std::fs::read_to_string(&path)
            .expect("golden missing; run with DD_APP_BLESS=1")
            .replace("\r\n", "\n");
        assert_eq!(snapshot, want, "{name}");
    }
}

// ---------------------------------------------------------------- items ----
// D-071: combat items are ranked actions with their own percent.

fn stack(slot: u64, id: &str, kind: &str, amount: i32) -> dd_save::views::SnapshotItem {
    dd_save::views::SnapshotItem {
        slot,
        id: Some(id.into()),
        kind: Some(kind.into()),
        amount: Some(amount),
    }
}

/// The synthetic fight with a torch of 30 (so the item changes the light
/// band), a stack of torches in slot 2 (HUD slot 3), an item with no
/// verified rule, and a gold stack.
fn item_snapshot() -> BattleSnapshot {
    let mut snap = snapshot();
    snap.torchlight = Some(30.0);
    snap.inventory = Some(vec![
        stack(0, "holy_water", "supply", 2),
        stack(2, "torch", "supply", 4),
        stack(5, "", "gold", 900),
    ]);
    snap
}

#[test]
fn a_torch_in_the_inventory_is_a_ranked_item_action_with_a_percent() {
    let c = synthetic::content();
    let snap = item_snapshot();
    let live = battle_state(&c, &snap, 1).expect("builds");
    // The unverified item is excluded and reported, never ranked.
    assert!(live.omitted.contains(&"combat items (rules not verified)"));
    assert!(
        live.omitted_items
            .iter()
            .any(|a| a.contains("holy_water") && a.contains("not verified"))
    );
    assert!(live.approximated.iter().all(|a| !a.contains("holy_water")));
    // The turn cost of an item is unverified and the HUD says so.
    assert!(
        live.approximated
            .iter()
            .any(|a| a.contains("does not end the hero's turn") && a.contains("[unverified]"))
    );
    let (model, rec) = advise(&RuleBrain::default(), &c, &snap, opts());
    assert_eq!(rec.status, AdviceStatus::Advised);
    let items: Vec<_> = rec.ranked.iter().filter(|a| a.kind == "use_item").collect();
    assert_eq!(items.len(), 1, "{:?}", rec.ranked);
    let torch = items[0];
    assert_eq!(torch.skill.as_deref(), Some("torch"));
    assert_eq!(torch.short(), "item:torch@slot3");
    assert!(torch.pct.is_some());
    // Percents of all legal actions, items included, sum to 100.
    let total: u32 = rec.ranked.iter().filter_map(|a| a.pct).map(u32::from).sum();
    assert_eq!(total, 100);
    // The excluded item never appears.
    assert!(
        rec.ranked
            .iter()
            .all(|a| a.skill.as_deref() != Some("holy_water"))
    );
    assert!(model.notes.iter().any(|n| n.key == "live-items-excluded"));
    assert!(
        model
            .notes
            .iter()
            .any(|n| n.key == "live-item-turn-unverified")
    );
    let v: serde_json::Value = serde_json::from_str(&rec.to_json()).unwrap();
    assert!(
        v["ranked"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["kind"] == "use_item")
    );
}

#[test]
fn item_slots_beyond_the_verified_anchors_get_a_row_but_never_a_drawn_badge() {
    use dd_ui::AnchorSet;
    let c = synthetic::content();
    let mut snap = item_snapshot();
    // The torch stack sits in HUD slot 6: its anchor is `verified: false`.
    snap.inventory = Some(vec![stack(5, "torch", "supply", 3)]);
    let (_, rec) = advise(&RuleBrain::default(), &c, &snap, opts());
    assert!(rec.ranked.iter().any(|a| a.short() == "item:torch@slot6"));
    // The model carries the item's badge on the unverified anchor, the
    // click flow says so, and the render never draws it.
    let (model, rec) = advise_live(
        &RuleBrain::default(),
        &c,
        &snap,
        Some(&screen_read(2, None)),
        opts(),
    );
    let badges = model.badges.as_ref().expect("click flow badges");
    let item_badge = badges
        .iter()
        .find(|h| h.anchor == dd_ui::AnchorId::InventorySlot(6))
        .expect("the torch is among the badged actions of this fight");
    assert!(item_badge.badge);
    let label = format!("{} · {}%", item_badge.rank, item_badge.pct.unwrap());
    let drawn = scene_snapshot(&model);
    assert!(
        !drawn.contains(&format!("\"{label}\"")),
        "an unverified slot is never drawn: {label}\n{drawn}"
    );
    // The log still has the row, and the other badges are drawn.
    assert!(rec.badges.iter().any(|b| b.0 == "inventory_6"));
    assert!(
        model
            .notes
            .iter()
            .any(|n| n.key == "live-item-turn-unverified")
    );
    let other = badges
        .iter()
        .find(|h| h.anchor != dd_ui::AnchorId::InventorySlot(6))
        .unwrap();
    assert!(drawn.contains(&format!("\"{} · {}%\"", other.rank, other.pct.unwrap())));
    let set = AnchorSet::dd1_16x9();
    assert!(!set.is_verified(dd_ui::AnchorId::InventorySlot(6)));
    // Combat: every inventory anchor is unverified (D-075 security review
    // B1), slots 1-4 included, until E-ITEM Q5 and a combat-frame probe.
    for n in 1..=16 {
        assert!(!set.is_verified(dd_ui::AnchorId::InventorySlot(n)), "{n}");
    }
    // The registry still lists the slot, with `verified: false`.
    assert!(
        dd_ui::clickables::registry(dd_ui::clickables::ScreenContext::Combat)
            .iter()
            .any(|k| k.name == "inventory_6" && !k.verified)
    );
}

#[test]
fn no_inventory_means_no_item_rows_and_an_inventory_changes_the_hash() {
    let c = synthetic::content();
    let plain = snapshot();
    let (_, rec) = advise(&RuleBrain::default(), &c, &plain, opts());
    assert!(rec.ranked.iter().all(|a| a.kind != "use_item"));
    let mut with = plain.clone();
    with.inventory = Some(vec![stack(0, "torch", "supply", 1)]);
    assert_ne!(state_hash(&plain), state_hash(&with));
    // An empty and a missing inventory hash alike (no item either way).
    let mut missing = plain.clone();
    missing.inventory = None;
    assert_eq!(state_hash(&plain), state_hash(&missing));
}

#[test]
fn a_missing_inventory_block_is_unreadable_and_a_bad_stack_is_listed() {
    let c = synthetic::content();
    let mut snap = item_snapshot();
    snap.inventory = None;
    let live = battle_state(&c, &snap, 1).expect("builds");
    assert!(live.omitted.contains(&"inventory unreadable"));
    assert!(live.omitted_items.iter().any(|l| l.contains("missing")));
    assert_eq!(dd_sim::items::mask_bits(&c, &live.state, 0), 0);
    let (model, _) = advise(&RuleBrain::default(), &c, &snap, opts());
    assert!(
        model
            .notes
            .iter()
            .any(|n| n.key == "live-inventory-unreadable")
    );
    // Stacks without an id, with no amount or a negative one: listed, never
    // silently dropped; the readable torch still works.
    let bad = |amount: Option<i32>, id: Option<&str>| dd_save::views::SnapshotItem {
        slot: 7,
        id: id.map(Into::into),
        kind: Some("supply".into()),
        amount,
    };
    snap.inventory = Some(vec![
        stack(0, "torch", "supply", 2),
        bad(None, Some("bandage")),
        bad(Some(-3), Some("antivenom")),
        bad(Some(1), None),
    ]);
    let live = battle_state(&c, &snap, 1).expect("builds");
    let listed = live
        .omitted_items
        .iter()
        .filter(|l| l.starts_with("inventory stack"))
        .count();
    assert_eq!(listed, 3, "{:?}", live.omitted_items);
    assert!(
        live.omitted
            .contains(&"combat items (inventory stack unreadable)")
    );
    assert!(dd_sim::items::mask_bits(&c, &live.state, 0) != 0);
}

/// D-077: the live state reads neither bleed/blight nor buffs from the save,
/// so a supply that is only legal given them (bandage, holy water, herbs)
/// is excluded with its own reason line and HUD note, never offered on a
/// guess. Laudanum (unread effect field) keeps the "rules not verified"
/// reason; the torch needs neither and is still ranked.
#[test]
fn supplies_that_need_unread_hero_state_are_excluded_live_with_their_own_note() {
    let c = synthetic::supply_content();
    let mut snap = item_snapshot();
    snap.inventory = Some(vec![
        stack(0, "holy_water", "supply", 2),
        stack(1, "laudanum", "supply", 1),
        stack(2, "torch", "supply", 4),
        stack(3, "bandage", "supply", 3),
    ]);
    let live = battle_state(&c, &snap, 1).expect("builds");
    let line = |id: &str| live.omitted_items.iter().find(|l| l.contains(id)).cloned();
    let holy = line("holy_water").expect("listed");
    assert!(
        holy.contains("buffs") && holy.contains("excluded"),
        "{holy}"
    );
    let bandage = line("bandage").expect("listed");
    assert!(bandage.contains("bleed/blight"), "{bandage}");
    let laudanum = line("laudanum").expect("listed");
    assert!(laudanum.contains("effect key clear"), "{laudanum}");
    assert!(live.omitted.contains(&"combat items (hero effects unread)"));
    assert!(live.omitted.contains(&"combat items (rules not verified)"));
    assert!(
        live.approximated
            .iter()
            .all(|a| !a.contains("item target") && !a.contains("holy_water"))
    );
    let (model, rec) = advise(&RuleBrain::default(), &c, &snap, opts());
    assert_eq!(rec.status, AdviceStatus::Advised);
    assert!(
        model
            .notes
            .iter()
            .any(|n| n.key == "live-items-state-unread")
    );
    let items: Vec<_> = rec.ranked.iter().filter(|a| a.kind == "use_item").collect();
    assert_eq!(items.len(), 1, "{:?}", rec.ranked);
    assert_eq!(items[0].skill.as_deref(), Some("torch"));
    assert_eq!(items[0].item_target, None);
    let total: u32 = rec.ranked.iter().filter_map(|a| a.pct).map(u32::from).sum();
    assert_eq!(total, 100);
}

#[test]
fn excluded_non_combat_supplies_get_a_log_line_but_no_hud_note() {
    let c = synthetic::content();
    let mut snap = item_snapshot();
    snap.inventory = Some(vec![
        stack(0, "torch", "supply", 2),
        stack(1, "shovel", "supply", 1),
        stack(2, "skeleton_key", "supply", 1),
        stack(3, "", "provision", 12),
    ]);
    let live = battle_state(&c, &snap, 1).expect("builds");
    assert!(!live.omitted.contains(&"combat items (rules not verified)"));
    assert!(live.omitted_items.iter().any(|l| l.contains("shovel")));
    // Excluded items are not "approximated" any more.
    assert!(live.approximated.iter().all(|a| !a.contains("shovel")));
    let (model, rec) = advise(&RuleBrain::default(), &c, &snap, opts());
    assert!(model.notes.iter().all(|n| n.key != "live-items-excluded"));
    let v: serde_json::Value = serde_json::from_str(&rec.to_json()).unwrap();
    assert!(
        v["omitted_items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l.as_str().unwrap().contains("shovel"))
    );
}

/// The item does not end the hero's turn (user-stated, unmeasured): the
/// save after the click (light up, one torch fewer) has a different hash,
/// so the advice is recomputed for the same hero, whose percents now rest
/// on the new light, and the item stays a choice while torches are left.
#[test]
fn advice_is_recomputed_for_the_same_hero_after_an_item_use() {
    let c = synthetic::content();
    let before = item_snapshot();
    let mut after = before.clone();
    after.torchlight = Some(55.0);
    after.inventory = Some(vec![
        stack(0, "holy_water", "supply", 2),
        stack(2, "torch", "supply", 3),
        stack(5, "", "gold", 900),
    ]);
    assert_ne!(state_hash(&before), state_hash(&after));
    let (_, a) = advise(&RuleBrain::default(), &c, &before, opts());
    let (_, b) = advise(&RuleBrain::default(), &c, &after, opts());
    assert_eq!(a.actor, b.actor, "same hero decides again");
    assert_eq!(b.status, AdviceStatus::Advised);
    let total: u32 = b.ranked.iter().filter_map(|r| r.pct).map(u32::from).sum();
    assert_eq!(total, 100);
    let torch = |r: &dd_app::live::AdviceRecord| {
        r.ranked
            .iter()
            .find(|x| x.kind == "use_item")
            .and_then(|x| x.pct)
    };
    assert!(torch(&a).is_some() && torch(&b).is_some());
    // Percents are not copied from the earlier decision.
    assert_ne!(
        a.ranked.iter().map(|r| r.pct).collect::<Vec<_>>(),
        b.ranked.iter().map(|r| r.pct).collect::<Vec<_>>()
    );
}

/// B1: a torch in HUD slot 1 (save key 0) gets a ranked row with its percent
/// but no drawn badge, and the HUD says the best click is not shown
/// (inventory badges are off in combat until E-ITEM Q5 and a combat-frame
/// probe; re-enabling needs a recorded measurement).
#[test]
fn a_torch_in_hud_slot_1_in_combat_has_a_percent_but_no_drawn_badge() {
    let c = synthetic::content();
    let mut snap = item_snapshot();
    snap.torchlight = Some(0.0);
    snap.inventory = Some(vec![stack(0, "torch", "supply", 4)]);
    // Hero 4 at torch 0: the torch is the best action of this fight.
    let (model, rec) = advise_live(
        &RuleBrain::default(),
        &c,
        &snap,
        Some(&screen_read(4, None)),
        opts(),
    );
    let row = rec
        .ranked
        .iter()
        .find(|a| a.short() == "item:torch@slot1")
        .expect("a ranked row");
    assert!(row.pct.is_some());
    assert_eq!(rec.badges[0].0, "inventory_1", "{:?}", rec.badges);
    let best = model.badges.as_ref().unwrap()[0];
    assert_eq!(best.anchor, dd_ui::AnchorId::InventorySlot(1));
    let label = format!("{} · {}%", best.rank, best.pct.unwrap());
    let drawn = scene_snapshot(&model);
    assert!(!drawn.contains(&format!("\"{label}\"")), "{label}\n{drawn}");
    assert!(
        model
            .notes
            .iter()
            .any(|n| n.key == "live-badge-unconfirmed"),
        "the HUD says the best click is not shown"
    );
}

// ---------------------------------------------------------------------------
// Hero effects from the save (bleed/blight, buffs): which supplies become legal
// when the state IS known. Synthetic snapshots; the buff shapes follow the
// upstream fixtures (see the real-fixture test at the end).
// ---------------------------------------------------------------------------

use dd_app::live::{HeroEffects, battle_state_with_dot_mapping, read_hero_effects};
use dd_sim::content::StatKind;
use dd_sim::state::{Dot, PERMANENT};

/// A saved buff entry in the shape of the upstream fixtures.
fn saved(
    stat_type: i32,
    sub: &str,
    amount: f32,
    duration: i32,
    duration_type: &str,
    id: &str,
    rule: i32,
) -> SnapshotBuff {
    SnapshotBuff {
        id: Some(id.into()),
        stat_type: Some(stat_type),
        stat_sub_type: Some(sub.into()),
        amount: Some(amount),
        duration: Some(duration),
        duration_type: Some(duration_type.into()),
        source_guid: Some(0),
        rule: Some(rule),
    }
}

/// The synthetic holy water buff (library `syn_holy_dodge`: dodge +0.1; the
/// effect lasts 4 rounds).
fn holy_dodge(rounds: i32) -> SnapshotBuff {
    saved(2, "defense_rating", 0.1, rounds, "after_turn", "", 0)
}

/// A bleed-shaped entry (stat type 5, `before_turn`, no id).
fn dot5(amount: f32, rounds: i32) -> SnapshotBuff {
    saved(5, "", amount, rounds, "before_turn", "", 0)
}

/// A blight-shaped entry (stat type 4).
fn dot4(amount: f32, rounds: i32) -> SnapshotBuff {
    saved(4, "", amount, rounds, "before_turn", "", 0)
}

/// The item fight with every supply in the pack and the given buff list per
/// hero; `read` says whether the heroes' buff groups were present.
fn effects_snapshot(buffs: [Vec<SnapshotBuff>; 4], read: bool) -> BattleSnapshot {
    let mut snap = snapshot();
    snap.torchlight = Some(30.0);
    snap.inventory = Some(vec![
        stack(0, "holy_water", "supply", 2),
        stack(1, "bandage", "supply", 3),
        stack(2, "torch", "supply", 4),
        stack(3, "antivenom", "supply", 2),
        stack(4, "dog_treats", "supply", 2),
        stack(5, "medicinal_herbs", "supply", 1),
    ]);
    for (h, b) in snap.heroes.iter_mut().zip(buffs) {
        h.buffs = b;
        h.buffs_read = read;
    }
    snap
}

fn none4() -> [Vec<SnapshotBuff>; 4] {
    [Vec::new(), Vec::new(), Vec::new(), Vec::new()]
}

fn kind(c: &Content, id: &str) -> u8 {
    c.items.iter().position(|d| d.id == id).expect("kind") as u8
}

/// Is item `id` in the state's inventory (not excluded)?
fn offered(c: &Content, live: &dd_app::live::LiveState, id: &str) -> bool {
    live.state
        .items
        .iter()
        .any(|i| i.is_some() && c.items[i.def as usize].id == id)
}

/// Is the item's use legal now (the action mask)?
fn legal(c: &Content, live: &dd_app::live::LiveState, id: &str) -> bool {
    dd_sim::items::mask_bits(c, &live.state, 0) & (1 << kind(c, id)) != 0
}

fn listed(live: &dd_app::live::LiveState, id: &str) -> Option<String> {
    live.omitted_items.iter().find(|l| l.contains(id)).cloned()
}

#[test]
fn read_buff_groups_make_library_buff_items_legal_and_keep_the_rest_excluded() {
    let c = synthetic::supply_content();
    let snap = effects_snapshot(none4(), true);
    let live = battle_state(&c, &snap, 1).expect("builds");
    // Holy water's buff is a library entry on a stat the save shows (dodge):
    // known, so it is offered and legal (nobody has the buff).
    assert!(offered(&c, &live, "holy_water") && legal(&c, &live, "holy_water"));
    assert!(listed(&live, "holy_water").is_none());
    assert_ne!(
        live.item_state.library_buff_stats & StatKind::Dodge.bit(),
        0
    );
    assert!(!live.item_state.dots && !live.item_state.buffs);
    // The torch is unaffected; every other supply still needs state the save
    // reading does not give: effect stat keys, debuff clear, dots.
    assert!(offered(&c, &live, "torch"));
    for (id, what) in [
        ("dog_treats", "buffs"),
        ("medicinal_herbs", "buffs"),
        ("bandage", "bleed/blight"),
        ("antivenom", "bleed/blight"),
    ] {
        let line = listed(&live, id).unwrap_or_else(|| panic!("{id} not listed"));
        assert!(line.contains(what) && line.contains("excluded"), "{line}");
        assert!(!offered(&c, &live, id), "{id}");
    }
    assert!(live.omitted.contains(&"combat items (hero effects unread)"));
    assert!(!live.omitted.contains(&"hero effects (some not read)"));
    assert!(
        live.omitted.contains(&"bleed/blight"),
        "monsters' dots unread"
    );
    // The ranked advice offers the holy water on a hero and keeps 100 %.
    let (model, rec) = advise(&RuleBrain::default(), &c, &snap, opts());
    assert_eq!(rec.status, AdviceStatus::Advised);
    let holy: Vec<_> = rec
        .ranked
        .iter()
        .filter(|a| a.kind == "use_item" && a.skill.as_deref() == Some("holy_water"))
        .collect();
    assert_eq!(holy.len(), 1, "{:?}", rec.ranked);
    assert!(holy[0].item_target.is_some());
    let total: u32 = rec.ranked.iter().filter_map(|a| a.pct).map(u32::from).sum();
    assert_eq!(total, 100);
    // Some supplies stay excluded: the HUD still says so.
    assert!(
        model
            .notes
            .iter()
            .any(|n| n.key == "live-items-state-unread")
    );
    assert_eq!(rec.omitted_effects, Vec::<String>::new());
}

#[test]
fn a_buff_the_hero_already_has_decides_the_target_and_the_legality() {
    let c = synthetic::supply_content();
    let k = kind(&c, "holy_water");
    // Everyone already has the buff with all 4 rounds left: offered (the
    // state is known) but not legal; no exclusion line.
    let all = effects_snapshot(
        [
            vec![holy_dodge(4)],
            vec![holy_dodge(4)],
            vec![holy_dodge(5)],
            vec![holy_dodge(4)],
        ],
        true,
    );
    let live = battle_state(&c, &all, 1).expect("builds");
    assert!(offered(&c, &live, "holy_water") && !legal(&c, &live, "holy_water"));
    assert!(listed(&live, "holy_water").is_none());
    // The saved buffs are in the state (dodge +0.1, 4 rounds).
    let b = live.state.buffs[0]
        .iter()
        .flatten()
        .find(|b| b.stat == StatKind::Dodge);
    assert!(
        b.is_some_and(|b| b.rounds == 4 && (b.amount - 0.1).abs() < 1e-6),
        "{b:?}"
    );
    // One hero without it (slot 2): that hero is the target.
    let one = effects_snapshot(
        [
            vec![holy_dodge(4)],
            vec![holy_dodge(4)],
            Vec::new(),
            vec![holy_dodge(4)],
        ],
        true,
    );
    let live = battle_state(&c, &one, 1).expect("builds");
    assert!(legal(&c, &live, "holy_water"));
    assert_eq!(dd_sim::items::target_slot(&c, &live.state, k), Some(2));
    // Fewer rounds left than the item gives (2 of 4): a use refreshes it, so
    // it is legal again.
    let low = effects_snapshot(
        [
            vec![holy_dodge(2)],
            vec![holy_dodge(4)],
            vec![holy_dodge(4)],
            vec![holy_dodge(4)],
        ],
        true,
    );
    let live = battle_state(&c, &low, 1).expect("builds");
    assert!(legal(&c, &live, "holy_water"));
    assert_eq!(dd_sim::items::target_slot(&c, &live.state, k), Some(0));
}

#[test]
fn entries_that_do_not_map_are_listed_and_do_not_withdraw_the_knowledge() {
    let c = synthetic::supply_content();
    let district = || saved(12, "", 0.15, -1, "after_turn", "districts_library_1", 0);
    // A conditional entry of ANOTHER stat (attack) is not evaluated and does
    // not touch the dodge knowledge holy water needs.
    let conditional_acc = || saved(2, "attack_rating", 0.1, 4, "after_turn", "", 14);
    let snap = effects_snapshot(
        [
            vec![district()],
            vec![district(), conditional_acc()],
            vec![district()],
            vec![district()],
        ],
        true,
    );
    let live = battle_state(&c, &snap, 1).expect("builds");
    assert!(legal(&c, &live, "holy_water"));
    assert!(live.omitted.contains(&"hero effects (some not read)"));
    assert!(
        live.effects_not_read
            .iter()
            .any(|l| l.contains("buff type 12 id districts_library_1") && l.ends_with("x4")),
        "{:?}",
        live.effects_not_read
    );
    assert!(
        live.effects_not_read
            .iter()
            .any(|l| l.contains("conditional") && l.contains("attack_rating")),
        "{:?}",
        live.effects_not_read
    );
    assert_eq!(live.item_state.library_buff_stats & StatKind::Acc.bit(), 0);
    assert_ne!(
        live.item_state.library_buff_stats & StatKind::Dodge.bit(),
        0
    );
    // Nothing from those entries is in the state.
    assert!(
        live.state.buffs[1]
            .iter()
            .flatten()
            .all(|b| b.stat != StatKind::Acc)
    );
    let (_, rec) = advise(&RuleBrain::default(), &c, &snap, opts());
    assert!(
        rec.omitted_effects
            .iter()
            .any(|l| l.contains("districts_library_1"))
    );
    assert!(rec.to_json().contains("\"omitted_effects\":[\""));
}

/// QA A1 (rule 3): a conditional entry, or one whose rule is unreadable, of
/// the stat an item buffs may or may not be active now: that stat is no
/// longer known, so holy water is excluded rather than offered on a guess.
#[test]
fn a_conditional_or_rule_less_entry_of_the_items_stat_withdraws_that_stat() {
    let c = synthetic::supply_content();
    let conditional = saved(2, "defense_rating", 0.1, 4, "after_turn", "", 14);
    let mut no_rule = saved(2, "defense_rating", 0.1, 4, "after_turn", "", 0);
    no_rule.rule = None;
    for (what, entry) in [("conditional", conditional), ("rule unreadable", no_rule)] {
        let snap = effects_snapshot([Vec::new(), vec![entry], Vec::new(), Vec::new()], true);
        let live = battle_state(&c, &snap, 1).expect("builds");
        assert_eq!(
            live.item_state.library_buff_stats & StatKind::Dodge.bit(),
            0,
            "{what}"
        );
        assert!(!offered(&c, &live, "holy_water"), "{what}");
        assert!(listed(&live, "holy_water").is_some_and(|l| l.contains("buffs")));
        assert!(
            live.effects_not_read
                .iter()
                .any(|l| l.contains(what) && l.contains("defense_rating")),
            "{what}: {:?}",
            live.effects_not_read
        );
        // Not copied into the state either.
        assert!(
            live.state.buffs[1]
                .iter()
                .flatten()
                .all(|b| b.stat != StatKind::Dodge)
        );
    }
}

/// QA A2: resistance sub-types that no fixture shows never count as known.
#[test]
fn resistance_stats_without_fixture_evidence_are_not_observable() {
    let c = synthetic::supply_content();
    let snap = effects_snapshot(none4(), true);
    let live = battle_state(&c, &snap, 1).expect("builds");
    let known = live.item_state.library_buff_stats;
    for k in [
        StatKind::ResMove,
        StatKind::ResDeathblow,
        StatKind::ResDebuff,
        StatKind::ResDisease,
    ] {
        assert_eq!(known & k.bit(), 0, "{k:?}");
    }
    for k in [StatKind::ResStun, StatKind::ResBleed, StatKind::ResBlight] {
        assert_ne!(known & k.bit(), 0, "{k:?}");
    }
}

#[test]
fn an_unreadable_entry_withdraws_the_knowledge_it_touches_and_nothing_more() {
    let c = synthetic::supply_content();
    // Dodge entry with a duration type this crate does not read: dodge is
    // unknown, so holy water is excluded with the buffs reason.
    let bad_dodge = saved(2, "defense_rating", 0.1, 3, "someday", "", 0);
    let snap = effects_snapshot([vec![bad_dodge], Vec::new(), Vec::new(), Vec::new()], true);
    let live = battle_state(&c, &snap, 1).expect("builds");
    assert!(!offered(&c, &live, "holy_water"));
    let line = listed(&live, "holy_water").expect("listed");
    assert!(
        line.contains("buffs") && line.contains("excluded"),
        "{line}"
    );
    assert_eq!(
        live.item_state.library_buff_stats & StatKind::Dodge.bit(),
        0
    );
    assert_ne!(live.item_state.library_buff_stats & StatKind::Acc.bit(), 0);
    // An unreadable entry of another stat leaves dodge known.
    let bad_acc = saved(2, "attack_rating", f32::NAN, 3, "after_turn", "", 0);
    let snap = effects_snapshot([vec![bad_acc], Vec::new(), Vec::new(), Vec::new()], true);
    let live = battle_state(&c, &snap, 1).expect("builds");
    assert!(legal(&c, &live, "holy_water"));
    assert_eq!(live.item_state.library_buff_stats & StatKind::Acc.bit(), 0);
    // An entry without even a stat type: nothing about buffs is known.
    let mut nameless = holy_dodge(2);
    nameless.stat_type = None;
    let snap = effects_snapshot([vec![nameless], Vec::new(), Vec::new(), Vec::new()], true);
    let live = battle_state(&c, &snap, 1).expect("builds");
    assert_eq!(live.item_state.library_buff_stats, 0);
    assert!(!offered(&c, &live, "holy_water"));
    // One hero whose buff group is missing: unknown for everyone.
    let mut snap = effects_snapshot(none4(), true);
    snap.heroes[3].buffs_read = false;
    let live = battle_state(&c, &snap, 1).expect("builds");
    assert!(!offered(&c, &live, "holy_water"));
    assert!(
        live.effects_not_read
            .iter()
            .any(|l| l.contains("buff group missing"))
    );
    // Too many entries for the 12 buff slots: dropped ones make every buff
    // unknown (never "known" on a partial list).
    let many: Vec<SnapshotBuff> = (0..14)
        .map(|n| saved(2, "speed_rating", 1.0 + n as f32, 3, "after_turn", "", 0))
        .collect();
    let snap = effects_snapshot([many, Vec::new(), Vec::new(), Vec::new()], true);
    let live = battle_state(&c, &snap, 1).expect("builds");
    assert!(live.omitted.contains(&"buffs dropped (full buff slots)"));
    assert_eq!(live.item_state.library_buff_stats, 0);
    assert!(!offered(&c, &live, "holy_water"));
}

#[test]
fn hero_bleed_and_blight_stay_unread_until_the_entry_numbers_are_confirmed() {
    let c = synthetic::supply_content();
    // Flipping the switch is a reviewed change: this guard fails to compile.
    const { assert!(!dd_save::views::DOT_STAT_TYPES_CONFIRMED) };
    let snap = effects_snapshot(
        [
            Vec::new(),
            Vec::new(),
            vec![dot5(3.0, 2)],
            vec![dot4(2.0, 3)],
        ],
        true,
    );
    // The live path (confirmation switch as shipped): not read, not in the
    // state, cures excluded, listed.
    let live = battle_state(&c, &snap, 1).expect("builds");
    assert!(live.state.bleed[2].iter().all(|d| d.rounds == 0));
    assert!(live.state.blight[3].iter().all(|d| d.rounds == 0));
    assert!(!live.item_state.dots);
    assert!(!offered(&c, &live, "bandage") && !offered(&c, &live, "antivenom"));
    assert!(listed(&live, "bandage").is_some_and(|l| l.contains("bleed/blight")));
    assert!(live.omitted.contains(&"bleed/blight"));
    assert!(
        live.effects_not_read
            .iter()
            .any(|l| l.contains("damage over time, kind not confirmed"))
    );
}

#[test]
fn confirmed_dot_numbers_make_the_cures_legal_for_the_hero_who_needs_them() {
    let c = synthetic::supply_content();
    let snap = effects_snapshot(
        [
            Vec::new(),
            Vec::new(),
            vec![dot5(3.0, 2)],
            vec![dot4(2.0, 3)],
        ],
        true,
    );
    let live = battle_state_with_dot_mapping(&c, &snap, 1, false, true).expect("builds");
    // Stacks in the state: bleed on hero 2 (3 per tick, 2 ticks), blight on
    // hero 3.
    assert_eq!(
        live.state.bleed[2][0],
        Dot {
            amount: 3,
            rounds: 2
        }
    );
    assert_eq!(
        live.state.blight[3][0],
        Dot {
            amount: 2,
            rounds: 3
        }
    );
    assert!(live.state.bleed[3].iter().all(|d| d.rounds == 0));
    assert!(live.item_state.dots);
    // Bandage cures hero 2's bleed, antivenom hero 3's blight.
    assert!(offered(&c, &live, "bandage") && legal(&c, &live, "bandage"));
    assert!(offered(&c, &live, "antivenom") && legal(&c, &live, "antivenom"));
    assert_eq!(
        dd_sim::items::target_slot(&c, &live.state, kind(&c, "bandage")),
        Some(2)
    );
    assert_eq!(
        dd_sim::items::target_slot(&c, &live.state, kind(&c, "antivenom")),
        Some(3)
    );
    // Only the monsters' dots stay unread; debuff clears and stat-key buffs
    // still need every buff.
    assert!(live.omitted.contains(&"monster bleed/blight"));
    assert!(!live.omitted.contains(&"bleed/blight"));
    assert!(!offered(&c, &live, "dog_treats") && !offered(&c, &live, "medicinal_herbs"));
    // Nobody bleeds: the cure is still offered (known) but not legal.
    let clean = effects_snapshot(none4(), true);
    let live = battle_state_with_dot_mapping(&c, &clean, 1, false, true).expect("builds");
    assert!(offered(&c, &live, "bandage") && !legal(&c, &live, "bandage"));
    assert!(listed(&live, "bandage").is_none());
}

#[test]
fn a_dot_that_cannot_be_read_makes_every_cure_excluded_even_when_confirmed() {
    let c = synthetic::supply_content();
    let excluded = |snap: &BattleSnapshot| {
        let live = battle_state_with_dot_mapping(&c, snap, 1, false, true).expect("builds");
        assert!(!live.item_state.dots);
        assert!(!offered(&c, &live, "bandage") && !offered(&c, &live, "antivenom"));
        live
    };
    // A bleed-number entry in another shape (a mod's named buff, after_turn).
    let modded = saved(5, "", 2.0, 3, "after_turn", "KK Frog Bleed", 0);
    let live = excluded(&effects_snapshot(
        [vec![modded], Vec::new(), Vec::new(), Vec::new()],
        true,
    ));
    assert!(
        live.effects_not_read
            .iter()
            .any(|l| l.contains("outside the known shape"))
    );
    // More stacks than the state holds.
    let five: Vec<_> = (0..5).map(|_| dot5(2.0, 2)).collect();
    excluded(&effects_snapshot(
        [five, Vec::new(), Vec::new(), Vec::new()],
        true,
    ));
    // An amount of 0 or a duration it cannot read.
    excluded(&effects_snapshot(
        [vec![dot5(0.0, 2)], Vec::new(), Vec::new(), Vec::new()],
        true,
    ));
    excluded(&effects_snapshot(
        [vec![dot5(2.0, 0)], Vec::new(), Vec::new(), Vec::new()],
        true,
    ));
    // A missing buff group.
    excluded(&effects_snapshot(none4(), false));
}

#[test]
fn hero_effects_change_the_state_hash() {
    let plain = effects_snapshot(none4(), true);
    let with = effects_snapshot(
        [vec![holy_dodge(3)], Vec::new(), Vec::new(), Vec::new()],
        true,
    );
    assert_ne!(state_hash(&plain), state_hash(&with));
    let longer = effects_snapshot(
        [vec![holy_dodge(2)], Vec::new(), Vec::new(), Vec::new()],
        true,
    );
    assert_ne!(state_hash(&with), state_hash(&longer));
    assert_eq!(state_hash(&with), state_hash(&with.clone()));
    // The rule and the duration type are part of the hash too (QA A8).
    let mut ruled = with.clone();
    ruled.heroes[0].buffs[0].rule = Some(14);
    assert_ne!(state_hash(&with), state_hash(&ruled));
    let mut typed = with.clone();
    typed.heroes[0].buffs[0].duration_type = Some("round".into());
    assert_ne!(state_hash(&with), state_hash(&typed));
}

/// The real upstream fixture of build 21142+ (`otherFiles`, party = occultist
/// and houndmaster): what `read_hero_effects` takes from real entries. The
/// numbers were read off the fixture; their meaning in the game is as marked.
#[test]
fn real_fixture_buff_groups_are_read_into_stats_and_listed_when_not() {
    let snap = read_snapshot(&upstream("otherFiles")).expect("reads");
    assert_eq!(snap.heroes.len(), 2);
    // As shipped: damage-over-time entries are not read.
    let e: HeroEffects = read_hero_effects(&snap, false);
    assert!(!e.dots_known);
    assert!(e.bleed.iter().chain(&e.blight).all(Vec::is_empty));
    assert!(
        e.not_read
            .iter()
            .any(|l| l.contains("damage over time, kind not confirmed") && l.ends_with("x2")),
        "{:?}",
        e.not_read
    );
    // The houndmaster's timed debuffs and its district attack bonus are
    // stats of the state; the estate entries (food, library) are listed.
    let hound = &e.buffs[1];
    let has =
        |stat: StatKind, rounds: u8| hound.iter().any(|b| b.stat == stat && b.rounds == rounds);
    assert!(has(StatKind::Acc, PERMANENT), "district attack bonus");
    assert!(
        has(StatKind::ResBleed, 1),
        "jellyfish bleed resistance debuff"
    );
    assert!(has(StatKind::Dodge, 3) && has(StatKind::Dodge, 2) && has(StatKind::Dodge, 4));
    assert!(has(StatKind::Spd, 3) && has(StatKind::Spd, 4));
    assert_eq!(hound.len(), 7, "{hound:?}");
    assert!(
        e.buffs[0].is_empty(),
        "the occultist has estate entries only"
    );
    assert!(
        e.not_read
            .iter()
            .any(|l| l.contains("buff type 8 id districts_granary_1"))
    );
    assert!(e.not_read.iter().any(|l| l.contains("districts_library_2")));
    // Every observable stat is known: all groups present, nothing unreadable.
    assert_ne!(e.library_stats & StatKind::Dodge.bit(), 0);
    assert_ne!(e.library_stats & StatKind::ResBleed.bit(), 0);
    // With the DoT numbers confirmed (a test of the path, not a claim): the
    // houndmaster's two stacks of 4 for 2 ticks.
    let e = read_hero_effects(&snap, true);
    assert!(e.dots_known);
    assert_eq!(
        e.bleed[1],
        vec![
            Dot {
                amount: 4,
                rounds: 2
            };
            2
        ]
    );
    assert!(e.bleed[0].is_empty() && e.blight.iter().all(Vec::is_empty));
}
