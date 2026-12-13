//! Surprise and stall penalty inside the step loop (synthetic content only;
//! every number is invented, the mechanics are [unverified] readings, see the
//! `surprise` and `stall` module docs).

use dd_data::Diagnostics;
use dd_sim::action::{PASS, RETREAT};
use dd_sim::surprise::Surprise;
use dd_sim::{Content, DefaultReward, Seed, SimRules, compile, mask, step, synthetic};

const WALL: &str = r#"display: .size 1
enemy_type: .id synthetic
stats: .hp 900 .def 0% .prot 0 .spd 1 .stun_resist 50% .poison_resist 50% .bleed_resist 50% .debuff_resist 50% .move_resist 50%
skill: .id "idle" .type "melee" .atk 0% .dmg 0 0 .crit 0% .launch 1234 .target 1234
monster_brain: .id syn_wall_brain
initiative: .number_of_turns_per_round 1
battle_modifier: .does_count_towards_stall_penalty True
"#;

const WALL_BRAIN: &str = r#"{"monster_brains": [{"id": "syn_wall_brain", "skill_cooldowns": [],
  "skill_selection_desires": [{"type": "specific_skill", "data": {"combat_skill_id": "idle", "base_chance": 1}}],
  "target_selection_desires": [{"type": "random_target", "data": {"base_chance": 1}}]}]}"#;

const STALL: &str = r#"{
  "stall_enemy_size_threshold": 3, "stall_round_stress_effect_threshold": 2,
  "stall_round_summon_effect_threshold": 4, "stall_party_size_threshold": 2,
  "stall_number_of_invalidating_skills_threshold": 1,
  "stall_extra_round_size_threshold": 0, "stall_extra_round_size_amount": 0,
  "stall_round_reset_threshold": 0,
  "stall_round_accelerated_only_increment": 0,
  "stall_round_accelerated_only_consecutive_increment": 0
}"#;

fn content(stall: bool) -> Content {
    let mut g = synthetic::game_data();
    let mut d = Diagnostics::new();
    g.monsters.insert(
        "syn_wall".into(),
        dd_data::monster::parse_monster("syn_wall", WALL, &mut d),
    );
    for b in dd_data::brains::parse_brains(WALL_BRAIN, &mut d) {
        g.brains.insert(b.id.clone(), b);
    }
    let extra = dd_data::rules::parse_rules(STALL, &mut d).unwrap();
    g.rules.as_mut().unwrap().scalars.extend(extra.scalars);
    let mut c = Content::from_game_data(&g, SimRules::fallback());
    assert!(c.rules.stall.data_complete);
    assert!(!c.rules.stall.active, "off unless asked");
    if stall {
        c.rules.stall = c.rules.stall.with_model_enabled(Some(3)).unwrap();
    }
    c
}

fn wall_fight(c: &Content) -> dd_sim::CompiledScenario {
    let mut sc = synthetic::scenarios().remove(0);
    sc.monsters = vec!["syn_wall".into()];
    sc.torch = None;
    compile(c, &sc, true).expect("compiles")
}

fn party_stress(s: &dd_sim::BattleState) -> i32 {
    (0..4).map(|i| i32::from(s.stress[i])).sum()
}

fn pass_rounds(c: &Content, rounds: u16, seed: u64) -> dd_sim::BattleState {
    let sc = wall_fight(c);
    let mut s = sc.spawn(c, Seed::single(seed));
    while s.round <= rounds && !s.outcome.is_over() {
        step(c, &mut s, PASS, &DefaultReward::default()).unwrap();
    }
    s
}

#[test]
fn stall_stress_effect_is_opt_in_and_adds_party_stress() {
    let off = pass_rounds(&content(false), 6, 1);
    let on = pass_rounds(&content(true), 6, 1);
    assert_eq!(off.stall.stress_events, 0);
    assert_eq!(off.stall.counter, 0, "model off: nothing counted");
    assert!(on.stall.stress_events >= 3, "{:?}", on.stall);
    assert!(
        party_stress(&on) > party_stress(&off),
        "{} vs {}",
        party_stress(&on),
        party_stress(&off)
    );
    // The summon effect is only counted (no summon data).
    assert!(on.stall.summon_events >= 1);
    assert_eq!(on.active_count(1), 1, "no monster was summoned");
}

#[test]
fn stall_without_an_amount_counts_but_changes_nothing() {
    let mut c = content(true);
    c.rules.stall.stress_amount = None;
    let counted = pass_rounds(&c, 6, 3);
    let off = pass_rounds(&content(false), 6, 3);
    assert!(counted.stall.stress_events > 0);
    assert_eq!(party_stress(&counted), party_stress(&off));
}

#[test]
fn incomplete_stall_data_cannot_enable_the_model() {
    let mut g = synthetic::game_data();
    let mut d = Diagnostics::new();
    let extra = dd_data::rules::parse_rules(
        &STALL.replace("\"stall_round_reset_threshold\": 0,", ""),
        &mut d,
    )
    .unwrap();
    g.rules.as_mut().unwrap().scalars.extend(extra.scalars);
    let c = Content::from_game_data(&g, SimRules::fallback());
    assert!(!c.rules.stall.data_complete);
    assert_eq!(c.rules.stall.with_model_enabled(Some(1)), None);
}

fn first_four(s: &dd_sim::BattleState) -> Vec<u8> {
    s.queue[..s.queue_len as usize].to_vec()
}

#[test]
fn surprised_monsters_act_after_every_hero_in_round_one_only() {
    let c = synthetic::content();
    let sc = compile(&c, &synthetic::scenarios()[0], true).unwrap();
    let mut normal_has_monster_first = false;
    for seed in 0..40 {
        let s = sc.spawn_surprised(&c, Seed::single(seed), Surprise::Monsters);
        let q = first_four(&s);
        let last_hero = q.iter().rposition(|&x| x < 4).unwrap();
        let first_monster = q.iter().position(|&x| x >= 4).unwrap();
        assert!(last_hero < first_monster, "seed {seed}: {q:?}");
        let n = sc.spawn(&c, Seed::single(seed));
        let q = first_four(&n);
        normal_has_monster_first |=
            q.iter().position(|&x| x >= 4).unwrap() < q.iter().rposition(|&x| x < 4).unwrap();
    }
    assert!(
        normal_has_monster_first,
        "without surprise the order is mixed"
    );
    // Round 2 is ordinary again.
    let mut s = sc.spawn_surprised(&c, Seed::single(5), Surprise::Monsters);
    let mut mixed_later = false;
    for _ in 0..30 {
        if s.outcome.is_over() {
            break;
        }
        let r = s.round;
        step(&c, &mut s, PASS, &DefaultReward::default()).unwrap();
        if s.round > r && s.round >= 2 {
            let q = first_four(&s);
            mixed_later |= q.iter().position(|&x| x >= 4).unwrap_or(9)
                < q.iter().rposition(|&x| x < 4).unwrap_or(0);
        }
    }
    assert!(mixed_later);
}

#[test]
fn surprised_party_is_shuffled_and_cannot_retreat_in_round_one() {
    let c = synthetic::content();
    let sc = compile(&c, &synthetic::scenarios()[0], true).unwrap();
    let base = sc.spawn(&c, Seed::single(1));
    assert_ne!(
        mask(&c, &base) & (1 << RETREAT),
        0,
        "retreat is legal normally"
    );
    let mut shuffled = false;
    for seed in 0..20 {
        let s = sc.spawn_surprised(&c, Seed::single(seed), Surprise::Party);
        let mut a = s.line[0];
        let mut b = sc.template.line[0];
        shuffled |= a != b;
        a.sort_unstable();
        b.sort_unstable();
        assert_eq!(a, b, "same heroes");
        assert_eq!(mask(&c, &s) & (1 << RETREAT), 0, "no retreat in round 1");
    }
    assert!(shuffled);
    // After round 1 the retreat is available again.
    let mut s = sc.spawn_surprised(&c, Seed::single(2), Surprise::Party);
    while s.round <= 1 && !s.outcome.is_over() {
        step(&c, &mut s, PASS, &DefaultReward::default()).unwrap();
    }
    if !s.outcome.is_over() {
        assert_ne!(mask(&c, &s) & (1 << RETREAT), 0);
    }
}

#[test]
fn surprise_none_is_the_plain_spawn() {
    let c = synthetic::content();
    let sc = compile(&c, &synthetic::scenarios()[1], true).unwrap();
    for seed in 0..5 {
        assert_eq!(
            sc.spawn(&c, Seed::single(seed)),
            sc.spawn_surprised(&c, Seed::single(seed), Surprise::None)
        );
    }
}
