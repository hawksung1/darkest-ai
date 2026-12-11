//! Regression tests for the fixes of the 2026-12-11 QA review of PR #2
//! (`docs/reviews/2026-12-11-sim-real-fights-review.md`): guard skills
//! (B-1), unmodelled records (B-2), corpses (M-1), light bands (M-2),
//! performer/global effects on a miss (M-3) and the cheap minors. The
//! fixture shapes copy the real data's effect and record lines with invented
//! names and numbers (`synthetic::mechanics_*`).

use dd_data::{Diagnostics, GameData};
use dd_sim::content::{NONE16, Op, StatKind};
use dd_sim::sim;
use dd_sim::state::{BattleState, BuffInst, NO_SLOT, PERMANENT, TORCH_UNKNOWN, flag};
use dd_sim::{Content, Scenario, ScenarioError, Seed, SimRules, compile, synthetic};

fn content() -> Content {
    synthetic::mechanics_content()
}

fn content_with(edit: impl FnOnce(&mut GameData)) -> Content {
    let mut g = synthetic::mechanics_game_data();
    edit(&mut g);
    Content::from_game_data(&g, SimRules::fallback())
}

fn add_monster(g: &mut GameData, id: &str, text: &str) {
    let mut d = Diagnostics::new();
    let mut m = dd_data::monster::parse_monster(id, text, &mut d);
    m.family = Some(id.to_owned());
    g.monsters.insert(id.into(), m);
}

fn set_effect(g: &mut GameData, text: &str) {
    let mut d = Diagnostics::new();
    for e in dd_data::effects::parse_effects(text, &mut d).0 {
        g.effects.insert(e.name.clone(), e);
    }
}

fn effect(c: &Content, name: &str) -> u16 {
    c.effects
        .iter()
        .position(|e| e.name == name)
        .unwrap_or_else(|| panic!("effect {name}")) as u16
}

/// The mechanics party with the priest's `haste` swapped for `ward`.
fn scenario(monsters: &[&str], torch: Option<u8>) -> Scenario {
    let mut sc = synthetic::mechanics_scenarios().remove(0);
    sc.heroes[1].skills[3] = ("ward".into(), 0);
    sc.monsters = monsters.iter().map(|m| (*m).to_owned()).collect();
    sc.torch = torch;
    sc
}

fn state(c: &Content, monsters: &[&str]) -> BattleState {
    compile(c, &scenario(monsters, Some(60)), true)
        .expect("strict compile")
        .template
}

fn entry(c: &Content, s: &BattleState, slot: usize, id: &str) -> usize {
    (0..8)
        .find(|&e| {
            let k = s.skills[slot][e];
            k != NONE16 && c.skills[k as usize].id == id
        })
        .unwrap_or_else(|| panic!("skill {id}"))
}

fn rejected(c: &Content, sc: &Scenario) -> Vec<String> {
    match compile(c, sc, true) {
        Err(ScenarioError::Unsupported(w)) => w,
        other => panic!("expected a strict rejection, got {other:?}"),
    }
}

// ------------------------------------------------------------ B-1 guard ----

#[test]
fn guard_skill_effects_run_in_data_order_with_queued_ones_last() {
    let c = content();
    let w = c.monster("syn_warden").unwrap() as usize;
    let shelter = &c.skills[c.monsters[w].skills[0] as usize];
    let names: Vec<&str> = shelter.effects[..shelter.n_effects as usize]
        .iter()
        .map(|&e| c.effects[e as usize].name.as_str())
        .collect();
    // Real shape: clear performer, clear target, guard, queued self buff.
    assert_eq!(
        names,
        [
            "Syn Clear Guard Performer",
            "Syn Clear Guard Target",
            "Syn Ward",
            "Syn Ward Self"
        ]
    );
    let clear = &c.effects[effect(&c, "Syn Clear Guard Performer") as usize];
    assert_eq!(&clear.ops[..2], &[Op::ClearGuarding, Op::ClearGuarded]);
    assert!(clear.unsupported.is_empty(), "{:?}", clear.unsupported);
}

#[test]
fn a_monster_guard_skill_guards_and_redirects_the_next_attack() {
    let c = content();
    // Warden (slot 4) guards the ghost (slot 5).
    let mut s = state(&c, &["syn_warden", "syn_ghost"]);
    let shelter = entry(&c, &s, 4, "shelter");
    sim::use_skill(&c, &mut s, 4, shelter, 5);
    assert_eq!(s.guard_by[5], 4, "the guard holds after the clear effects");
    assert_eq!(s.guard_rounds[5], 2);
    // The queued self buff came after the guard.
    assert!((s.buff_sum(4, StatKind::Prot) - 0.20).abs() < 1e-6);
    // A hero's single-target attack aimed at the ghost hits the warden.
    let shot = s.skills[2][entry(&c, &s, 2, "shot")];
    let (t, n) = sim::targets(&c, &s, 2, shot, 5);
    assert_eq!(&t[..n], &[4]);
}

#[test]
fn a_hero_guard_skill_replaces_its_previous_guard() {
    let c = content();
    let mut s = state(&c, &["syn_warden", "syn_ghost"]);
    let ward = entry(&c, &s, 1, "ward");
    sim::use_skill(&c, &mut s, 1, ward, 3);
    assert_eq!(s.guard_by[3], 1);
    // Guarding another ally ends the first guard (clear performer), and
    // the new target's old guard by someone else is replaced (clear target).
    s.guard_by[2] = 0;
    s.guard_rounds[2] = 2;
    sim::use_skill(&c, &mut s, 1, ward, 2);
    assert_eq!(s.guard_by[2], 1);
    assert_eq!(s.guard_by[3], NO_SLOT);
    // A guarding unit that gets guarded loses its own guard first: the
    // target's `clearguarding` ends the guard the target gives.
    s.guard_by[3] = 2;
    s.guard_rounds[3] = 2;
    sim::use_skill(&c, &mut s, 1, ward, 2);
    assert_eq!(s.guard_by[3], NO_SLOT);
    assert_eq!(s.guard_by[2], 1);
}

#[test]
fn clear_guarded_only_ends_the_guard_received() {
    let c = content_with(|g| {
        set_effect(
            g,
            r#"effect: .name "Syn Ward Self" .target "target" .chance 100% .clearguarded 1 .on_hit true .on_miss true"#,
        );
    });
    let e = effect(&c, "Syn Ward Self");
    assert_eq!(&c.effects[e as usize].ops[..1], &[Op::ClearGuarded]);
    let mut s = state(&c, &["syn_warden", "syn_ghost"]);
    // 1 guards 2 and is guarded by 0.
    s.guard_by[2] = 1;
    s.guard_rounds[2] = 2;
    s.guard_by[1] = 0;
    s.guard_rounds[1] = 2;
    sim::apply_effect(&c, &mut s, 0, 1, e);
    assert_eq!(s.guard_by[1], NO_SLOT);
    assert_eq!(s.guard_by[2], 1, "the guard it gives stays");
}

#[test]
fn a_stun_ends_the_guard_of_the_stunned_unit() {
    let c = content();
    let mut s = state(&c, &["syn_warden", "syn_ghost"]);
    let shelter = entry(&c, &s, 4, "shelter");
    sim::use_skill(&c, &mut s, 4, shelter, 5);
    assert_eq!(s.guard_by[5], 4);
    let mut c2 = c.clone();
    let stun = effect(&c2, "Syn Stun") as usize;
    c2.effects[stun].chance = 5.0;
    sim::apply_effect(&c2, &mut s, 0, 4, stun as u16);
    assert!(s.has(4, flag::STUNNED));
    assert_eq!(s.guard_by[5], NO_SLOT);
}

// ---------------------------------------------- M-3 performer on a miss ----

#[test]
fn performer_and_global_effects_follow_hit_or_miss() {
    let mut c = content();
    c.rules.hit_floor = 0.0;
    let s0 = state(&c, &["syn_warden", "syn_ghost"]);
    let stab = entry(&c, &s0, 4, "stab");
    // A sure miss: no haste, no torch change (both `.on_miss false`).
    let mut s = s0;
    for st in s.stats.iter_mut().take(4) {
        st.dodge = 10.0;
    }
    sim::use_skill(&c, &mut s, 4, stab, 0);
    assert_eq!(s.torch, 60);
    assert_eq!(s.buff_sum(4, StatKind::Spd), 0.0);
    // A sure hit: both apply, once.
    let mut s = s0;
    for st in s.stats.iter_mut().take(4) {
        st.dodge = -10.0;
    }
    sim::use_skill(&c, &mut s, 4, stab, 0);
    assert_eq!(s.torch, 50);
    assert!((s.buff_sum(4, StatKind::Spd) - 2.0).abs() < 1e-6);
}

// ------------------------------------------------------------ M-1 corpse ----

#[test]
fn corpses_are_never_missed_decay_and_give_no_crit_relief() {
    let c = content();
    let mut s = state(&c, &["syn_warden", "syn_ghost"]);
    // A normal killing hit leaves the corpse, with its round limit.
    s.hp[4] = 1;
    sim::apply_damage(&c, &mut s, 4, 5, 0, sim::KillCause::Hit);
    assert!(s.has(4, flag::CORPSE));
    assert_eq!(c.monsters[s.class[4] as usize].id, "syn_husk");
    assert_eq!(s.life_rounds[4], 3);
    let strike = s.skills[0][entry(&c, &s, 0, "strike")];
    s.stats[4].dodge = 10.0;
    assert_eq!(sim::hit_chance(&c, &s, 0, strike, 4), 1.0);
    // A sure hero crit on the corpse: no stress relief, and no kill relief.
    let mut c2 = c.clone();
    c2.skills[strike as usize].crit = 5.0;
    s.stress[0] = 50;
    s.hp[4] = 999;
    let e = entry(&c2, &s, 0, "strike");
    sim::use_skill(&c2, &mut s, 0, e, 4);
    assert_eq!(s.stress[0], 50, "no crit relief from a corpse");
    // Against a living unit the same crit relieves stress.
    let mut t = state(&c2, &["syn_ghost", "syn_warden"]);
    t.stress[0] = 50;
    t.hp[4] = 999;
    t.stats[4].dodge = -10.0;
    sim::use_skill(&c2, &mut t, 0, e, 4);
    assert!(t.stress[0] < 50, "{}", t.stress[0]);
    // The corpse leaves after three round starts.
    for i in 0..3 {
        assert!(s.has(4, flag::CORPSE), "round start {i}");
        sim::start_round(&c, &mut s);
    }
    assert!(!s.occupied(4));
    assert_eq!(s.line[1][0], 5, "the ghost moved up");
}

#[test]
fn crit_and_dot_kills_follow_the_death_class_flags() {
    let c = content();
    let s0 = state(&c, &["syn_warden", "syn_ghost"]);
    let mut s = s0;
    s.hp[4] = 1;
    sim::apply_damage(&c, &mut s, 4, 5, 0, sim::KillCause::Crit);
    assert!(!s.occupied(4), "`.is_valid_on_crit False`: no corpse");
    let mut s = s0;
    s.hp[4] = 1;
    sim::apply_damage(&c, &mut s, 4, 5, NO_SLOT as usize, sim::KillCause::Dot);
    assert!(!s.occupied(4), "absent dot flags: no corpse [unverified]");
    let w = &c.monsters[c.monster("syn_warden").unwrap() as usize];
    assert!(
        w.approximated
            .iter()
            .any(|a| a.contains("is_valid_on_*_dot")),
        "{:?}",
        w.approximated
    );
}

#[test]
fn monster_ally_skills_never_target_corpses() {
    let c = content();
    let mut s = state(&c, &["syn_warden", "syn_ghost", "syn_warden"]);
    // Warden 6 (rank 3) dies into a corpse; warden 4's guard skill
    // (`@4321`) may no longer aim at that rank.
    s.hp[6] = 1;
    sim::apply_damage(&c, &mut s, 6, 5, 0, sim::KillCause::Hit);
    assert!(s.has(6, flag::CORPSE));
    let shelter = entry(&c, &s, 4, "shelter");
    let rank = s.rank_of(6);
    assert_eq!(
        sim::skill_target_mask(&c, &s, 4, shelter) & (1 << (rank - 1)),
        0
    );
}

#[test]
fn corpse_records_are_checked_and_reported() {
    let c = content();
    let cs = compile(&c, &scenario(&["syn_warden", "syn_ghost"], None), true).unwrap();
    let a = &cs.report.approximated;
    assert!(
        a.iter()
            .any(|x| x.starts_with("corpse syn_husk:") && x.contains("round starts")),
        "{a:?}"
    );
    // An unmodelled record on the corpse class rejects the fight.
    let c2 = content_with(|g| {
        let husk = g.monsters.get_mut("syn_husk").unwrap();
        let mut d = Diagnostics::new();
        let extra = dd_data::monster::parse_monster("x", "shared_health: .id blob\n", &mut d);
        husk.other_records.extend(extra.other_records);
    });
    let why = rejected(&c2, &scenario(&["syn_warden"], None));
    assert!(
        why.iter()
            .any(|w| w.contains("corpse syn_husk: record shared_health")),
        "{why:?}"
    );
}

#[test]
fn summons_with_corpses_that_can_be_summon_ranks_are_rejected() {
    // The lord summons; give its pack a death class with the husk corpse.
    let c = content_with(|g| {
        let mut d = Diagnostics::new();
        let extra = dd_data::monster::parse_monster(
            "x",
            "death_class: .monster_class_id syn_husk .is_valid_on_crit False\n",
            &mut d,
        );
        g.monsters.get_mut("syn_imp").unwrap().death_class = extra.death_class;
    });
    let why = rejected(&c, &scenario(&["syn_lord"], None));
    assert!(
        why.iter().any(|w| w.contains("can_be_summon_rank")),
        "{why:?}"
    );
    // A summoned unit that prefers the front is a strict reason too.
    let c = content_with(|g| {
        g.monsters.get_mut("syn_imp").unwrap().wave_prefers_front = Some(true);
    });
    let why = rejected(&c, &scenario(&["syn_lord"], None));
    assert!(why.iter().any(|w| w.contains("prefers_front")), "{why:?}");
}

// ---------------------------------------------------------- B-2 records ----

#[test]
fn unmodelled_monster_records_are_strict_reasons() {
    let base = "display: .size 1\nenemy_type: .id syn_beast\nstats: .hp 25 .def 0% .prot 0 .spd 1 .stun_resist 50% .poison_resist 20% .bleed_resist 40% .debuff_resist 20% .move_resist 20%\nskill: .id \"hit\" .type \"melee\" .atk 80% .dmg 2 4 .crit 1% .launch 1234 .target 1234\ninitiative: .number_of_turns_per_round 1\n";
    for (extra, reason) in [
        // Formless Flesh shapes (B-2).
        ("shared_health: .id blob\n", "record shared_health"),
        (
            "shape_shifter: .monster_class_ids syn_ghost .monster_class_chances 1 .monster_class_valid_ranks 1234 .round_frequency 1\n",
            "record shape_shifter",
        ),
        ("companion: .monster_class syn_ghost\n", "record companion"),
        (
            "battle_modifier: .living_hero_buff_instance_ids disable_heal\n",
            "living_hero_buff_instance_ids",
        ),
        (
            "death_class: .monster_class_id syn_husk .can_die_from_damage False\n",
            "can_die_from_damage",
        ),
    ] {
        let c = content_with(|g| add_monster(g, "syn_blob", &format!("{base}{extra}")));
        let why = rejected(&c, &scenario(&["syn_blob"], None));
        assert!(why.iter().any(|w| w.contains(reason)), "{reason}: {why:?}");
    }
    // Benign records and an unknown `prefskill` compile; the latter is listed.
    let c = content_with(|g| {
        add_monster(
            g,
            "syn_blob",
            &format!("{base}personality: .prefskill 1\nbattle_backdrop: .background_name \"x\"\n"),
        )
    });
    let cs = compile(&c, &scenario(&["syn_blob"], None), true).unwrap();
    assert!(
        cs.report
            .approximated
            .iter()
            .any(|a| a.contains("prefskill")),
        "{:?}",
        cs.report.approximated
    );
}

#[test]
fn an_aura_buffs_the_other_living_monsters() {
    let c = content();
    assert!(c.has_auras);
    let mut s = state(&c, &["syn_ghost", "syn_warden"]);
    assert!((sim::stat_mod(&c, &s, 4, StatKind::DmgLow) - 0.25).abs() < 1e-6);
    assert_eq!(
        sim::stat_mod(&c, &s, 5, StatKind::DmgLow),
        0.0,
        "not itself"
    );
    s.hp[5] = 1;
    sim::apply_damage(&c, &mut s, 5, 5, 0, sim::KillCause::Hit);
    assert!(s.has(5, flag::CORPSE));
    assert_eq!(
        sim::stat_mod(&c, &s, 4, StatKind::DmgLow),
        0.0,
        "a corpse gives none"
    );
}

// ------------------------------------------------------------ M-2 light ----

#[test]
fn light_bands_come_from_the_darkness_table() {
    let c = content();
    let r = &c.rules;
    assert_eq!(r.n_light_bands, 3);
    assert!(r.light_lowest_excluded);
    // `(lower, upper]`: 50 is in the middle band, 51 in the top one, 0 in
    // the bottom one.
    assert!((r.light_band(50).unwrap().hero_crit - 0.02).abs() < 1e-6);
    assert!((r.light_band(51).unwrap().hero_dodge - 0.03).abs() < 1e-6);
    assert!((r.light_band(0).unwrap().hero_crit - 0.03).abs() < 1e-6);
    assert!((r.light_band(100).unwrap().hero_dodge - 0.03).abs() < 1e-6);
    let mut s = state(&c, &["syn_ghost"]);
    let wail = s.skills[4][0];
    let shot = s.skills[2][entry(&c, &s, 2, "shot")];
    let unknown = {
        let mut u = s;
        u.torch = TORCH_UNKNOWN;
        u
    };
    s.torch = 30;
    let d = sim::hit_chance(&c, &s, 4, wail, 0) - sim::hit_chance(&c, &unknown, 4, wail, 0);
    assert!((d - 0.10).abs() < 1e-5, "monster accuracy +10: {d}");
    let d = sim::crit_chance(&c, &s, 2, shot, 4) - sim::crit_chance(&c, &unknown, 2, shot, 4);
    assert!((d - 0.02).abs() < 1e-5, "hero crit +2: {d}");
    let (lo, hi) = sim::damage_range(&c, &s, 4, wail, 0).unwrap();
    let (lo0, hi0) = sim::damage_range(&c, &unknown, 4, wail, 0).unwrap();
    assert!((lo - lo0 * 1.2).abs() < 1e-4 && (hi - hi0 * 1.2).abs() < 1e-4);
    // Stress damage +25%.
    let mut a = s;
    a.stress[0] = 0;
    sim::add_stress(&c, &mut a, 0, 8);
    assert_eq!(a.stress[0], 10);
    // Reports: the unmodelled column is listed with a known torch.
    let cs = compile(&c, &scenario(&["syn_ghost"], Some(30)), true).unwrap();
    assert!(
        cs.report
            .approximated
            .iter()
            .any(|x| x.contains("stress_chance_increase")),
        "{:?}",
        cs.report.approximated
    );
    // A known torch without a table is a strict reason.
    let c2 = content_with(|g| g.rules.as_mut().unwrap().darkness_range_table.clear());
    let why = rejected(&c2, &scenario(&["syn_ghost"], Some(30)));
    assert!(
        why.iter().any(|w| w.contains("darkness.range_table")),
        "{why:?}"
    );
    assert!(compile(&c2, &scenario(&["syn_ghost"], None), true).is_ok());
}

// ---------------------------------------------------------------- minors ----

#[test]
fn virtue_chance_is_clamped_to_one_and_ninety_five_percent() {
    let c = content();
    assert_eq!(c.rules.virtue_chance_range, (0.01, 0.95));
    let mut virtues = 0;
    for seed in 0..2000u64 {
        let mut s = state(&c, &["syn_ghost"]);
        s.rng = dd_sim::rng::Streams::from_seed(Seed::single(seed));
        s.buffs[0][0] = Some(BuffInst {
            stat: StatKind::VirtueChance,
            amount: 1.0,
            rounds: PERMANENT,
            stress_above: i16::MIN,
        });
        sim::add_stress(&c, &mut s, 0, 100);
        virtues += usize::from(s.has(0, flag::VIRTUOUS));
    }
    assert!((1850..2000).contains(&virtues), "{virtues} of 2000 at 95%");
}

#[test]
fn a_disease_is_caught_once_and_stress_above_is_strict() {
    let c = content_with(|g| {
        set_effect(
            g,
            r#"effect: .name "Syn Sick" .target "target" .chance 500% .disease syn_ague .on_hit true"#,
        );
    });
    let mut s = state(&c, &["syn_ghost"]);
    let max0 = s.max_hp[0];
    let sick = effect(&c, "Syn Sick");
    sim::apply_effect(&c, &mut s, 4, 0, sick);
    sim::apply_effect(&c, &mut s, 4, 0, sick);
    assert_eq!(s.max_hp[0], (f32::from(max0) * 0.75).round() as i16);
    assert!((s.buff_sum(0, StatKind::DmgLow) + 0.10).abs() < 1e-6);
    // `stress_above 50` [unverified `>`]: off at 50, on at 51.
    s.buffs[1][0] = Some(BuffInst {
        stat: StatKind::Acc,
        amount: -0.2,
        rounds: PERMANENT,
        stress_above: 50,
    });
    s.stress[1] = 50;
    assert_eq!(s.buff_sum(1, StatKind::Acc), 0.0);
    s.stress[1] = 51;
    assert!((s.buff_sum(1, StatKind::Acc) + 0.2).abs() < 1e-6);
}

#[test]
fn a_buff_on_twelve_battle_long_buffs_is_dropped_and_counted() {
    let c = content();
    let mut s = state(&c, &["syn_ghost"]);
    let permanent = BuffInst {
        stat: StatKind::Dodge,
        amount: 0.01,
        rounds: PERMANENT,
        stress_above: i16::MIN,
    };
    s.buffs[4] = [Some(permanent); dd_sim::state::MAX_BUFFS];
    let mut c2 = c.clone();
    let i = effect(&c2, "Syn Acc Down") as usize;
    c2.effects[i].chance = 5.0;
    sim::apply_effect(&c2, &mut s, 1, 4, i as u16);
    assert_eq!(s.buffs_dropped, 1);
    assert!(s.buffs[4].iter().all(|b| *b == Some(permanent)));
}

#[test]
fn long_or_nan_summon_tables_and_missing_disease_resistance_are_rejected() {
    let ids = "syn_imp syn_grunt syn_ghost syn_lord syn_imp syn_grunt syn_ghost syn_lord syn_imp";
    let c = content_with(|g| {
        set_effect(
            g,
            &format!(
                r#"effect: .name "Syn Call Pack" .target "performer" .chance 100% .summon_count 1 .summon_monsters {ids} .summon_chances 1 1 1 1 1 1 1 1 1"#
            ),
        );
    });
    let e = &c.effects[effect(&c, "Syn Call Pack") as usize];
    assert!(
        e.unsupported
            .iter()
            .any(|w| w.contains("summon table of 9")),
        "{:?}",
        e.unsupported
    );
    let c = content_with(|g| {
        set_effect(
            g,
            r#"effect: .name "Syn Call Pack" .target "performer" .chance 100% .summon_count 1 .summon_monsters syn_imp syn_grunt .summon_chances nan 1.0"#,
        );
    });
    let e = &c.effects[effect(&c, "Syn Call Pack") as usize];
    assert!(!e.unsupported.is_empty(), "NaN weight must not pass");
    let c = content_with(|g| {
        let mut d = Diagnostics::new();
        let text = "resistances: .stun 30% .poison 30% .bleed 30% .move 20% .debuff 30% .death_blow 60%\nweapon: .name \"w\" .atk 0% .dmg 5 9 .crit 3% .spd 2\narmour: .name \"a\" .def 5% .prot 0 .hp 28 .spd 0\ncombat_skill: .id \"hallow\" .level 0 .type \"melee\" .atk 85% .dmg 0% .crit 2% .launch 123 .target 12\n";
        g.heroes.insert(
            "syn_priest".into(),
            dd_data::hero::parse_hero("syn_priest", text, &mut d),
        );
    });
    let h = &c.heroes[c.hero("syn_priest").unwrap() as usize];
    assert!(
        h.unsupported
            .iter()
            .any(|w| w.contains("resistance disease")),
        "{:?}",
        h.unsupported
    );
}

// ------------------------------- 2026-12-11 re-review (M-A, m-A..m-G) ----

fn add_buffs(g: &mut GameData, json: &str) {
    let mut d = Diagnostics::new();
    for b in dd_data::buffs::parse_buffs(json, &mut d) {
        g.buffs.insert(b.id.clone(), b);
    }
}

/// Effects are compiled only when a skill names them: a holder monster
/// names the test effects.
fn hold_effects(g: &mut GameData, names: &[&str]) {
    let list: Vec<String> = names.iter().map(|n| format!("\"{n}\"")).collect();
    add_monster(
        g,
        "syn_holder",
        &HOWLER
            .replace("~1234", "1234")
            .replace("\"Syn Once\"", &list.join(" ")),
    );
}

/// Shapes of the starter party's `PD Single Blight 1` and `Push 1A`
/// (`can_apply_on_death true`) and of `Clear Guard` (`false`).
const ON_DEATH: &str = r#"effect: .name "Syn Rot" .target "target" .chance 100% .dotPoison 3 .duration 3 .on_hit true .on_miss false .can_apply_on_death true
effect: .name "Syn Shove" .target "target" .push 1 .chance 100% .on_hit true .on_miss false .can_apply_on_death true
effect: .name "Syn Keep" .target "performer" .chance 100% .clearguarding 1 .on_hit true .on_miss true .can_apply_on_death false .queue false
effect: .name "Syn Odd" .target "target" .chance 100% .push 1 .on_hit true .can_apply_on_death 3"#;

#[test]
fn can_apply_on_death_is_reported_per_effect() {
    let c = content_with(|g| {
        set_effect(g, ON_DEATH);
        hold_effects(g, &["Syn Rot", "Syn Shove", "Syn Keep", "Syn Odd"]);
    });
    for name in ["Syn Rot", "Syn Shove"] {
        let e = &c.effects[effect(&c, name) as usize];
        assert!(e.unsupported.is_empty(), "{name}: {:?}", e.unsupported);
        assert!(
            e.approximated
                .iter()
                .any(|a| a.contains("can_apply_on_death") && a.contains("[unverified]")),
            "{name}: {:?}",
            e.approximated
        );
    }
    let keep = &c.effects[effect(&c, "Syn Keep") as usize];
    assert!(keep.unsupported.is_empty(), "{:?}", keep.unsupported);
    assert!(
        !keep
            .approximated
            .iter()
            .any(|a| a.contains("can_apply_on_death"))
    );
    let odd = &c.effects[effect(&c, "Syn Odd") as usize];
    assert!(
        odd.unsupported
            .iter()
            .any(|w| w.contains("can_apply_on_death")),
        "{:?}",
        odd.unsupported
    );
}

#[test]
fn a_killing_blow_drops_can_apply_on_death_effects() {
    // Kept behaviour [unverified]: the corpse left by the kill gets nothing.
    let mut c = content_with(|g| {
        set_effect(g, ON_DEATH);
        hold_effects(g, &["Syn Rot"]);
    });
    let rot = effect(&c, "Syn Rot");
    let s0 = state(&c, &["syn_warden", "syn_ghost"]);
    let e = entry(&c, &s0, 2, "shot");
    let shot = s0.skills[2][e] as usize;
    c.skills[shot].effects[0] = rot;
    c.skills[shot].n_effects = 1;
    c.skills[shot].crit_valid = false;
    let mut s = s0;
    s.hp[4] = 1;
    s.stats[4].dodge = -10.0;
    sim::use_skill(&c, &mut s, 2, e, 4);
    assert!(s.has(4, flag::CORPSE));
    assert!(s.blight[4].iter().all(|d| d.rounds == 0));
    // A living target takes it.
    let mut s = s0;
    s.hp[4] = 999;
    s.stats[4].dodge = -10.0;
    s.stats[4].resist = Default::default();
    sim::use_skill(&c, &mut s, 2, e, 4);
    assert!(s.blight[4].iter().any(|d| d.rounds > 0));
}

#[test]
fn dots_on_a_corpse_never_tick_and_are_reported() {
    let c = content_with(|g| {
        set_effect(g, ON_DEATH);
        hold_effects(g, &["Syn Rot"]);
    });
    let cs = compile(&c, &scenario(&["syn_warden", "syn_ghost"], None), true).unwrap();
    assert!(
        cs.report
            .approximated
            .iter()
            .any(|x| x.starts_with("corpse syn_husk:") && x.contains("never ticks")),
        "{:?}",
        cs.report.approximated
    );
    let mut s = state(&c, &["syn_warden", "syn_ghost"]);
    s.hp[4] = 1;
    sim::apply_damage(&c, &mut s, 4, 5, 0, sim::KillCause::Hit);
    assert!(s.has(4, flag::CORPSE));
    let mut c2 = c.clone();
    let rot = effect(&c2, "Syn Rot") as usize;
    c2.effects[rot].chance = 5.0;
    sim::apply_effect(&c2, &mut s, 1, 4, rot as u16);
    let (hp0, dots0) = (s.hp[4], s.blight[4]);
    assert!(dots0.iter().any(|d| d.rounds > 0), "corpses take blight");
    // Play one full round with passes: the corpse has no turn, so nothing
    // ticks.
    sim::advance(&c2, &mut s);
    let r0 = s.round;
    while !s.outcome.is_over() && s.round == r0 {
        dd_sim::step(
            &c2,
            &mut s,
            dd_sim::action::PASS,
            &dd_sim::DefaultReward::default(),
        )
        .unwrap();
    }
    assert!(s.has(4, flag::CORPSE));
    assert_eq!(s.hp[4], hp0);
    assert_eq!(s.blight[4], dots0);
}

#[test]
fn library_buff_durations_are_read_or_reported() {
    let c = content_with(|g| {
        add_buffs(
            g,
            r#"{"buffs": [
 {"id": "syn_doom_battle", "stat_type": "stress_dmg_received_percent", "stat_sub_type": "", "amount": 1, "duration_type": "combat_end", "duration": 1, "rule_type": "always"},
 {"id": "syn_two", "stat_type": "combat_stat_add", "stat_sub_type": "attack_rating", "amount": 0.1, "duration": 2, "rule_type": "always"}
]}"#,
        );
        set_effect(
            g,
            r#"effect: .name "Syn Weak" .target "performer" .chance 100% .buff_ids "syn_doom_battle" .on_hit true .on_miss true .queue true
effect: .name "Syn Two" .target "performer" .chance 100% .buff_ids "syn_two" .duration 3 .on_hit true"#,
        );
        hold_effects(g, &["Syn Weak", "Syn Two"]);
    });
    // Jester `Mortal Weakness Stress` shape: no `.duration`, library
    // `combat_end` -> battle-long, not "3 rounds [wiki]".
    let w = &c.effects[effect(&c, "Syn Weak") as usize];
    assert!(matches!(
        w.ops[0],
        Op::Buff {
            rounds: PERMANENT,
            ..
        }
    ));
    assert!(
        w.approximated.iter().any(|a| a.contains("combat_end")),
        "{:?}",
        w.approximated
    );
    assert!(!w.approximated.iter().any(|a| a.contains("[wiki]")));
    let t = &c.effects[effect(&c, "Syn Two") as usize];
    assert!(matches!(t.ops[0], Op::Buff { rounds: 3, .. }));
    assert!(
        t.approximated
            .iter()
            .any(|a| a.contains("syn_two: library duration") && a.contains("not read")),
        "{:?}",
        t.approximated
    );
}

#[test]
fn a_light_band_missing_a_column_is_not_read_as_zero() {
    let c = content_with(|g| {
        g.rules.as_mut().unwrap().darkness_range_table[1]
            .values
            .remove("monster_attack_increase");
    });
    assert_eq!(c.rules.n_light_bands, 0);
    assert!(
        c.rules
            .light_unmodelled
            .contains(&"band missing a combat column")
    );
    let why = rejected(&c, &scenario(&["syn_ghost"], Some(30)));
    assert!(
        why.iter().any(|w| w.contains("darkness.range_table")),
        "{why:?}"
    );
    assert!(compile(&c, &scenario(&["syn_ghost"], None), true).is_ok());
}

const HOWLER: &str = r#"display: .size 1
enemy_type: .id syn_beast
stats: .hp 14 .def 15% .prot 0 .spd 4 .stun_resist 20% .poison_resist 20% .bleed_resist 20% .debuff_resist 20% .move_resist 20%
skill: .id "howl" .type "ranged" .atk 85% .dmg 1 3 .crit 0% .launch 1234 .target ~1234 .is_crit_valid False .effect "Syn Once"
initiative: .number_of_turns_per_round 1
"#;

#[test]
fn apply_once_target_effects_need_a_single_target_skill() {
    let once = r#"effect: .name "Syn Once" .target "target" .chance 100% .stress 5 .on_hit true .on_miss false .queue true .apply_once true"#;
    // Area skill: strict reason.
    let c = content_with(|g| {
        set_effect(g, once);
        add_monster(g, "syn_howler", HOWLER);
    });
    let why = rejected(&c, &scenario(&["syn_howler"], None));
    assert!(why.iter().any(|w| w.contains("apply_once")), "{why:?}");
    // Single-target skill (real `Blood Punishment Stress` shape): fine.
    let c = content_with(|g| {
        set_effect(g, once);
        add_monster(g, "syn_howler", &HOWLER.replace("~1234", "1234"));
    });
    let cs = compile(&c, &scenario(&["syn_howler"], None), false).unwrap();
    assert!(
        !cs.report
            .unsupported
            .iter()
            .any(|w| w.contains("apply_once")),
        "{:?}",
        cs.report.unsupported
    );
}

#[test]
fn an_area_attack_is_not_redirected_by_a_guard() {
    let c = content();
    // Warden (slot 6, rank 3) guards the ghost behind it (slot 7, rank 4).
    let mut s = state(&c, &["syn_ghost", "syn_ghost", "syn_warden", "syn_ghost"]);
    let shelter = entry(&c, &s, 6, "shelter");
    sim::use_skill(&c, &mut s, 6, shelter, 7);
    assert_eq!(s.guard_by[7], 6);
    let volley = s.skills[2][entry(&c, &s, 2, "volley")];
    let (t, n) = sim::targets(&c, &s, 2, volley, 7);
    let mut hit = t[..n].to_vec();
    hit.sort_unstable();
    assert_eq!(hit, vec![6, 7], "S22: area skills ignore guards");
    let shot = s.skills[2][entry(&c, &s, 2, "shot")];
    let (t, n) = sim::targets(&c, &s, 2, shot, 7);
    assert_eq!(&t[..n], &[6]);
}
