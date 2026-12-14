//! Affliction and virtue behaviour (A7a): onset, act-outs, spacing,
//! counters and determinism. Every trait id, weight and act-out row below is
//! invented (the repo has no copy of the install's trait library); the
//! statistical tests check the sampled frequencies against the documented
//! formulas (`docs/research/rules-batch1-afflictions-light-food.md` sections
//! 1-3) with fixed seeds, so they cannot flake.

use dd_data::{Diagnostics, GameData};
use dd_sim::action;
use dd_sim::affliction::{self, AfflictionRules, TurnFlow};
use dd_sim::content::StatKind;
use dd_sim::rng::Streams;
use dd_sim::sim;
use dd_sim::state::{BattleState, NO_SLOT, Outcome, flag};
use dd_sim::{Content, Pcg32, Seed, SimRules, compile, random_legal, synthetic};

const BUFFS: &str = r#"{"buffs": [
 {"id": "t_dodge_down", "stat_type": "combat_stat_add", "stat_sub_type": "defense_rating", "amount": -0.1},
 {"id": "t_maxhp_down", "stat_type": "combat_stat_multiply", "stat_sub_type": "max_hp", "amount": -0.1},
 {"id": "t_acc_up", "stat_type": "combat_stat_add", "stat_sub_type": "attack_rating", "amount": 0.1},
 {"id": "t_maxhp_up", "stat_type": "combat_stat_multiply", "stat_sub_type": "max_hp", "amount": 0.5}
]}"#;

/// Three generated afflictions (a, b, c), one not generated, two generated
/// virtues, and single-purpose traits for the act-out tests.
const TRAITS: &str = r#"{"traits": [
 {"id": "aff_a", "overstress_type": "affliction", "buff_ids": [], "is_generated": true, "combat_start_turn_act_outs": [{"id": "nothing", "chance": 100}]},
 {"id": "aff_b", "overstress_type": "affliction", "buff_ids": [], "is_generated": true, "combat_start_turn_act_outs": [{"id": "nothing", "chance": 100}]},
 {"id": "aff_c", "overstress_type": "affliction", "buff_ids": [], "is_generated": true, "combat_start_turn_act_outs": [{"id": "nothing", "chance": 100}]},
 {"id": "aff_x", "overstress_type": "affliction", "buff_ids": [], "is_generated": false, "combat_start_turn_act_outs": [{"id": "nothing", "chance": 100}]},
 {"id": "vir_a", "overstress_type": "virtue", "buff_ids": [], "is_generated": true,
  "combat_start_turn_act_outs": [{"id": "heal_self", "chance": 25, "data": {"number_value": 10}}, {"id": "nothing", "chance": 75}]},
 {"id": "vir_b", "overstress_type": "virtue", "buff_ids": [], "is_generated": true, "combat_start_turn_act_outs": [{"id": "nothing", "chance": 100}]},
 {"id": "t_mark", "overstress_type": "affliction", "buff_ids": [], "is_generated": false,
  "combat_start_turn_act_outs": [{"id": "mark_self", "chance": 30}, {"id": "nothing", "chance": 70}]},
 {"id": "t_bark", "overstress_type": "affliction", "buff_ids": [], "is_generated": false,
  "combat_start_turn_act_outs": [{"id": "bark_stress", "chance": 100, "data": {"number_value": 6, "string_value": ""}}]},
 {"id": "t_bark_ally", "overstress_type": "affliction", "buff_ids": [], "is_generated": false,
  "combat_start_turn_act_outs": [{"id": "bark_stress", "chance": 100, "data": {"number_value": 6, "string_value": "ally"}}]},
 {"id": "t_pass", "overstress_type": "affliction", "buff_ids": [], "is_generated": false, "combat_start_turn_act_outs": [{"id": "pass_turn", "chance": 100}]},
 {"id": "t_skill", "overstress_type": "affliction", "buff_ids": [], "is_generated": false, "combat_start_turn_act_outs": [{"id": "random_skill", "chance": 100}]},
 {"id": "t_hurt", "overstress_type": "affliction", "buff_ids": [], "is_generated": false, "combat_start_turn_act_outs": [{"id": "hurt_self", "chance": 100}]},
 {"id": "t_move", "overstress_type": "affliction", "buff_ids": [], "is_generated": false, "combat_start_turn_act_outs": [{"id": "change_position", "chance": 100, "data": {"number_value": 1}}]},
 {"id": "t_unknown", "overstress_type": "affliction", "buff_ids": [], "is_generated": false,
  "combat_start_turn_act_outs": [{"id": "mystery", "chance": 50}, {"id": "attack_friendly", "chance": 50}],
  "reaction_act_outs": [{"id": "block_move", "chance": 0.33}]},
 {"id": "t_broken", "overstress_type": "affliction", "buff_ids": [], "is_generated": false,
  "combat_start_turn_act_outs": [{"id": "nothing", "chance": 50}, {"id": "mark_self"}]},
 {"id": "t_buffed", "overstress_type": "affliction", "buff_ids": ["t_dodge_down", "t_maxhp_down"], "is_generated": false, "combat_start_turn_act_outs": [{"id": "nothing", "chance": 100}]},
 {"id": "t_blessed", "overstress_type": "virtue", "buff_ids": ["t_acc_up"], "is_generated": false, "combat_start_turn_act_outs": [{"id": "nothing", "chance": 100}]}
]}"#;

/// A generated affliction whose rows exercise every modelled act-out plus two
/// unsupported ones, and a generated virtue; used in whole random fights.
const ACTIVE_TRAITS: &str = r#"{"traits": [
 {"id": "act_aff", "overstress_type": "affliction", "buff_ids": ["t_dodge_down", "t_maxhp_down"], "is_generated": true,
  "combat_start_turn_act_outs": [
    {"id": "bark_stress", "chance": 10, "data": {"number_value": 6}},
    {"id": "random_skill", "chance": 10}, {"id": "pass_turn", "chance": 8},
    {"id": "hurt_self", "chance": 5}, {"id": "mark_self", "chance": 5},
    {"id": "change_position", "chance": 5, "data": {"number_value": -1}},
    {"id": "attack_friendly", "chance": 3}, {"id": "mystery", "chance": 3},
    {"id": "nothing", "chance": 51}]},
 {"id": "act_vir", "overstress_type": "virtue", "buff_ids": ["t_acc_up"], "is_generated": true,
  "combat_start_turn_act_outs": [{"id": "heal_self", "chance": 25, "data": {"number_value": 10}}, {"id": "nothing", "chance": 75}]}
]}"#;

fn game_data(traits: &str) -> GameData {
    let mut d = Diagnostics::new();
    let mut g = synthetic::game_data();
    for b in dd_data::buffs::parse_buffs(BUFFS, &mut d) {
        g.buffs.insert(b.id.clone(), b);
    }
    for t in dd_data::traits::parse_traits(traits, &mut d) {
        g.traits.insert(t.id.clone(), t);
    }
    g
}

fn content_from(traits: &str, enabled: bool) -> Content {
    let mut r = SimRules::fallback();
    if enabled {
        r.affliction = AfflictionRules::enabled();
    }
    Content::from_game_data(&game_data(traits), r)
}

fn content(enabled: bool) -> Content {
    content_from(TRAITS, enabled)
}

/// The first synthetic fight, hero stress 0, not yet advanced; the module's
/// baseline is taken by the first `sync`, as `advance` does.
fn fight(c: &Content) -> BattleState {
    let sc = synthetic::scenarios().remove(0);
    let mut s = compile(c, &sc, true).expect("strict compile").template;
    s.rng = Streams::from_seed(Seed::single(1));
    affliction::sync(c, &mut s);
    s
}

fn reseed(s: &mut BattleState, n: u64) {
    s.rng = Streams::from_seed(Seed::single(n));
}

/// `observed` of `n` against probability `p` within `sigmas` standard
/// deviations (plus half a count).
fn near(observed: usize, n: usize, p: f64, sigmas: f64) -> bool {
    let mean = n as f64 * p;
    let sd = (n as f64 * p * (1.0 - p)).sqrt();
    (observed as f64 - mean).abs() <= sigmas * sd + 0.5
}

// ------------------------------------------------------------ switch off ----

#[test]
fn the_module_is_off_by_default_and_changes_nothing() {
    assert!(!SimRules::fallback().affliction.enabled);
    let c = content(false);
    let mut s = fight(&c);
    s.flags[0] |= flag::AFFLICTED;
    let before = s;
    assert_eq!(affliction::before_turn(&c, &mut s, 0), TurnFlow::Proceed);
    assert_eq!(s, before, "a switched-off module touches nothing");
    let rep = affliction::report(&c);
    assert!(rep.approximated.is_empty());
    assert!(rep.unsupported.iter().any(|u| u.contains("switch off")));
}

// ----------------------------------------------------------------- onset ----

#[test]
fn onset_picks_an_affliction_by_weight_with_history() {
    let mut c = content(true);
    c.rules.virtue_chance = 0.0;
    c.rules.virtue_chance_range = (0.0, 1.0);
    let mut base = fight(&c);
    // History: a twice, b once, c never -> weights 4+2*2, 4+2, 4 = 8, 6, 4;
    // the not-generated trait never appears.
    assert!(affliction::set_history(&c, &mut base, 0, "aff_a", 2));
    assert!(affliction::set_history(&c, &mut base, 0, "aff_b", 1));
    let w = affliction::onset_weights(&c, &base, 0, false);
    let ids: Vec<usize> = ["aff_a", "aff_b", "aff_c"]
        .iter()
        .map(|i| affliction::trait_index(&c, i).unwrap())
        .collect();
    assert_eq!(
        w,
        vec![(ids[0], 8.0), (ids[1], 6.0), (ids[2], 4.0)],
        "weights follow the wiki example (8 and 6 after two and one)"
    );
    let n = 20_000;
    let mut hits = [0usize; 3];
    for i in 0..n {
        let mut s = base;
        reseed(&mut s, i as u64);
        sim::add_stress(&c, &mut s, 0, 100);
        assert!(s.has(0, flag::AFFLICTED));
        affliction::sync(&c, &mut s);
        let t = s.affliction.trait_of(0).expect("a trait was picked");
        let k = ids.iter().position(|&x| x == t).expect("a generated one");
        hits[k] += 1;
        // The acquisition raises the history of the picked trait only.
        assert_eq!(
            s.affliction.history_of(0, t),
            base.affliction.history_of(0, t) + 1
        );
    }
    for (k, p) in [8.0 / 18.0, 6.0 / 18.0, 4.0 / 18.0].into_iter().enumerate() {
        assert!(
            near(hits[k], n, p, 4.5),
            "trait {k}: {} of {n}, p {p}",
            hits[k]
        );
    }
}

#[test]
fn onset_picks_a_virtue_by_weight_with_history() {
    let mut c = content(true);
    c.rules.virtue_chance = 1.0;
    c.rules.virtue_chance_range = (0.0, 1.0);
    let mut base = fight(&c);
    affliction::set_history(&c, &mut base, 1, "vir_a", 1);
    let (ia, ib) = (
        affliction::trait_index(&c, "vir_a").unwrap(),
        affliction::trait_index(&c, "vir_b").unwrap(),
    );
    let n = 20_000;
    let mut a = 0usize;
    for i in 0..n {
        let mut s = base;
        reseed(&mut s, 7_000 + i as u64);
        sim::add_stress(&c, &mut s, 1, 100);
        assert!(s.has(1, flag::VIRTUOUS));
        affliction::sync(&c, &mut s);
        match s.affliction.trait_of(1) {
            Some(t) if t == ia => a += 1,
            Some(t) => assert_eq!(t, ib),
            None => panic!("no virtue picked"),
        }
    }
    // Weights 4+1 and 4.
    assert!(near(a, n, 5.0 / 9.0, 4.5), "{a} of {n}");
}

#[test]
fn virtue_or_affliction_follows_the_documented_formula() {
    // (hero level, dungeon level, extra bonus) -> expected chance from the
    // wiki formula: 25 % - 5 % per level below the dungeon, + bonus, 1-95 %.
    let c = content(true);
    let cases: [(Option<u8>, Option<u8>, f32); 6] = [
        (Some(6), Some(6), 0.0),
        (Some(4), Some(6), 0.0),
        (Some(2), Some(6), 0.0),
        (Some(0), Some(6), 0.0),
        (Some(6), Some(6), 0.45),
        (Some(6), Some(6), 1.0),
    ];
    let expected = [0.25f32, 0.15, 0.05, 0.01, 0.70, 0.95];
    let base = fight(&c);
    for ((hero, dungeon, bonus), want) in cases.into_iter().zip(expected) {
        let p = affliction::virtue_chance(&c.rules, hero, dungeon, bonus).unwrap();
        assert!(
            (p - want).abs() < 1e-6,
            "formula {hero:?}/{dungeon:?}/{bonus}: {p}"
        );
        let n = 20_000;
        let mut virtues = 0usize;
        for i in 0..n {
            let mut s = base;
            reseed(&mut s, 31_000 + i as u64);
            assert!(affliction::apply_level_gap(&c, &mut s, 0, hero, dungeon));
            if bonus != 0.0 {
                sim::push_buff(
                    &mut s,
                    0,
                    dd_sim::state::BuffInst {
                        stat: StatKind::VirtueChance,
                        amount: bonus,
                        rounds: dd_sim::state::PERMANENT,
                        stress_above: i16::MIN,
                    },
                );
            }
            sim::add_stress(&c, &mut s, 0, 100);
            virtues += usize::from(s.has(0, flag::VIRTUOUS));
        }
        assert!(
            near(virtues, n, f64::from(want), 4.5),
            "{hero:?}/{dungeon:?}/{bonus}: {virtues} of {n} at {want}"
        );
    }
    // Unknown levels are never defaulted.
    assert_eq!(
        affliction::virtue_chance(&c.rules, None, Some(6), 0.0),
        None
    );
    assert_eq!(
        affliction::virtue_chance(&c.rules, Some(1), None, 0.0),
        None
    );
    let mut s = fight(&c);
    assert!(!affliction::apply_level_gap(&c, &mut s, 0, None, Some(3)));
    assert!(s.buffs[0].iter().all(Option::is_none));
}

#[test]
fn trait_buffs_and_max_hp_apply_at_onset_and_a_broken_virtue_removes_them() {
    let single = r#"{"traits": [
     {"id": "only_aff", "overstress_type": "affliction", "buff_ids": ["t_dodge_down", "t_maxhp_down"], "is_generated": true, "combat_start_turn_act_outs": [{"id": "nothing", "chance": 1}]},
     {"id": "only_vir", "overstress_type": "virtue", "buff_ids": ["t_acc_up"], "is_generated": true, "combat_start_turn_act_outs": [{"id": "nothing", "chance": 1}]}
    ]}"#;
    let mut c = content_from(single, true);
    c.rules.virtue_chance_range = (0.0, 1.0);
    // Affliction: dodge -0.1 and max HP x 0.9 at once, hp capped.
    c.rules.virtue_chance = 0.0;
    let mut s = fight(&c);
    let max0 = s.max_hp[0];
    sim::add_stress(&c, &mut s, 0, 100);
    affliction::sync(&c, &mut s);
    assert_eq!(
        s.affliction.trait_of(0),
        affliction::trait_index(&c, "only_aff")
    );
    assert!((s.buff_sum(0, StatKind::Dodge) + 0.1).abs() < 1e-6);
    assert_eq!(s.max_hp[0], (f32::from(max0) * 0.9).round() as i16);
    assert!(s.hp[0] <= s.max_hp[0]);
    // Virtue: accuracy +0.1; at 200 stress it breaks, the buff goes.
    c.rules.virtue_chance = 1.0;
    let mut s = fight(&c);
    sim::add_stress(&c, &mut s, 1, 100);
    affliction::sync(&c, &mut s);
    assert!((s.buff_sum(1, StatKind::Acc) - 0.1).abs() < 1e-6);
    s.stress[1] = 190;
    sim::add_stress(&c, &mut s, 1, 30);
    assert!(!s.has(1, flag::VIRTUOUS));
    affliction::sync(&c, &mut s);
    assert_eq!(s.affliction.trait_of(1), None);
    assert!(
        s.buff_sum(1, StatKind::Acc).abs() < 1e-6,
        "the virtue's buff is gone"
    );
}

#[test]
fn a_hero_flagged_before_the_battle_is_not_rolled_again() {
    let c = content(true);
    let sc = synthetic::scenarios().remove(0);
    let mut t = compile(&c, &sc, true).unwrap().template;
    // The state builder of a live fight sets the flag (and applies the
    // buffs itself); the module must neither pick nor apply anything.
    t.flags[2] |= flag::AFFLICTED;
    t.rng = Streams::from_seed(Seed::single(5));
    affliction::sync(&c, &mut t);
    affliction::sync(&c, &mut t);
    assert_eq!(t.affliction.trait_of(2), None);
    assert_eq!(t.affliction.counters.onsets, 0);
    assert_eq!(affliction::before_turn(&c, &mut t, 2), TurnFlow::Proceed);
    assert_eq!(
        t.affliction.counters.unknown_trait_turns, 1,
        "counted, not guessed"
    );
    // With the identity set (no effects applied) the act-out table is used.
    affliction::set_trait(&c, &mut t, 2, "t_buffed", false).unwrap();
    assert!(
        t.buffs[2].iter().all(Option::is_none),
        "nothing applied twice"
    );
    assert_eq!(
        t.affliction.trait_of(2),
        affliction::trait_index(&c, "t_buffed")
    );
    assert!(matches!(
        affliction::set_trait(&c, &mut t, 6, "t_buffed", false),
        Err(affliction::SetTraitError::NotAHero(6))
    ));
    assert!(matches!(
        affliction::set_trait(&c, &mut t, 0, "nope", false),
        Err(affliction::SetTraitError::UnknownTrait(_))
    ));
    assert!(!affliction::set_history(&c, &mut t, 0, "nope", 1));
}

// ------------------------------------------------------------- act-outs ----

fn with_trait(c: &Content, slot: usize, id: &str) -> BattleState {
    let mut s = fight(c);
    affliction::set_trait(c, &mut s, slot, id, false).unwrap();
    s
}

#[test]
fn act_out_frequency_follows_the_weights_and_the_spacing_rule() {
    let n = 30_000;
    // Without spacing: 30 % of turns.
    let mut c = content(true);
    c.rules.affliction.act_out_spacing = false;
    let mut s = with_trait(&c, 0, "t_mark");
    for _ in 0..n {
        affliction::before_turn(&c, &mut s, 0);
    }
    let k = usize::from(s.affliction.counters.act_outs);
    assert_eq!(k, usize::from(s.affliction.counters.act_outs));
    assert!(near(k, n, 0.30, 4.5), "{k} of {n}");
    assert_eq!(s.affliction.counters.blocked_by_spacing, 0);
    // With spacing (a hero cannot act out twice in a row): the long-run share
    // f solves f = p (1 - f), so f = p / (1 + p) = 0.2308. The tolerance is
    // looser because consecutive turns are not independent.
    let c = content(true);
    let mut s = with_trait(&c, 0, "t_mark");
    for _ in 0..n {
        affliction::before_turn(&c, &mut s, 0);
    }
    let k = usize::from(s.affliction.counters.act_outs);
    let want = 0.30 / 1.30;
    assert!(near(k, n, want, 6.0), "{k} of {n} at {want}");
    assert!(s.affliction.counters.blocked_by_spacing > 0);
}

#[test]
fn two_heroes_never_act_out_on_consecutive_turns() {
    let c = content(true);
    let mut s = with_trait(&c, 0, "t_mark");
    affliction::set_trait(&c, &mut s, 1, "t_mark", false).unwrap();
    let mut last = false;
    let mut total = 0;
    for i in 0..10_000 {
        let before = s.affliction.counters.act_outs;
        affliction::before_turn(&c, &mut s, i % 2);
        let acted = s.affliction.counters.act_outs > before;
        assert!(!(acted && last), "back-to-back act-outs at turn {i}");
        last = acted;
        total += usize::from(acted);
    }
    assert!(
        total > 1_000,
        "{total} act-outs: the rule must not disable them"
    );
    // A healthy hero's turn resets the "previous turn" (hero 3 is not
    // afflicted, so hero 0 may act out right after hero 1's act-out).
    let c = content(true);
    let mut s = with_trait(&c, 0, "t_mark");
    let mut same_after_gap = 0;
    for i in 0..10_000 {
        let before = s.affliction.counters.act_outs;
        affliction::before_turn(&c, &mut s, 0);
        let a0 = s.affliction.counters.act_outs > before;
        affliction::before_turn(&c, &mut s, 3);
        if a0 {
            // The same hero acting out two turns of its own in a row is not
            // allowed even with another hero's turn between them.
            let before = s.affliction.counters.act_outs;
            affliction::before_turn(&c, &mut s, 0);
            same_after_gap += usize::from(s.affliction.counters.act_outs > before);
        }
        let _ = i;
    }
    assert_eq!(same_after_gap, 0);
}

#[test]
fn unsupported_and_broken_act_outs_are_counted_never_defaulted() {
    let c = content(true);
    let mut c2 = c.clone();
    c2.rules.affliction.act_out_spacing = false;
    let mut s = with_trait(&c2, 0, "t_unknown");
    for _ in 0..200 {
        assert_eq!(affliction::before_turn(&c2, &mut s, 0), TurnFlow::Proceed);
    }
    // Both rows are unsupported (an unmapped id and the ally attack).
    assert_eq!(s.affliction.counters.unsupported_act_outs, 200);
    // A bark with an unexplained `string_value` is not simulated either.
    let mut s = with_trait(&c2, 0, "t_bark_ally");
    let stress = s.stress;
    affliction::before_turn(&c2, &mut s, 0);
    assert_eq!(s.stress, stress);
    assert_eq!(s.affliction.counters.unsupported_act_outs, 1);
    // A row without a usable chance makes the whole table unusable.
    let mut s = with_trait(&c2, 0, "t_broken");
    for _ in 0..5 {
        affliction::before_turn(&c2, &mut s, 0);
    }
    assert_eq!(s.affliction.counters.unusable_table_turns, 5);
    assert_eq!(s.affliction.counters.act_outs, 0);
    let rep = affliction::report(&c);
    let has = |needle: &str| rep.unsupported.iter().any(|u| u.contains(needle));
    assert!(has("trait t_unknown: act-out mystery"), "{rep:?}");
    assert!(has("trait t_unknown: act-out attack_friendly"));
    assert!(has("trait t_unknown: 1 reaction"));
    assert!(has("trait t_broken: act-out mark_self: no usable chance"));
    assert!(has("trait t_bark_ally: act-out bark_stress"));
    assert!(!has("trait aff_a"));
}

#[test]
fn bark_stress_hits_the_rest_of_the_party() {
    let mut c = content(true);
    let mut s = with_trait(&c, 1, "t_bark");
    assert_eq!(affliction::before_turn(&c, &mut s, 1), TurnFlow::Proceed);
    assert_eq!(s.stress[..4], [6, 0, 6, 6]);
    c.rules.affliction.bark_hits_self = true;
    let mut s = with_trait(&c, 1, "t_bark");
    affliction::before_turn(&c, &mut s, 1);
    assert_eq!(s.stress[..4], [6, 6, 6, 6]);
}

#[test]
fn pass_random_skill_hurt_mark_move_and_heal() {
    let c = content(true);
    // Pass: the turn is over.
    let mut s = with_trait(&c, 0, "t_pass");
    assert_eq!(affliction::before_turn(&c, &mut s, 0), TurnFlow::Done);
    assert_eq!(s.actor, NO_SLOT);
    // Random skill: a legal skill is used through the normal action path and
    // the turn is over.
    for seed in 0..50 {
        let mut s = with_trait(&c, 0, "t_skill");
        reseed(&mut s, seed);
        let before: u32 = s.uses[0].iter().map(|&u| u32::from(u)).sum();
        assert_eq!(affliction::before_turn(&c, &mut s, 0), TurnFlow::Done);
        let after: u32 = s.uses[0].iter().map(|&u| u32::from(u)).sum();
        assert_eq!(after, before + 1, "seed {seed}: exactly one skill used");
        assert_eq!(s.actor, NO_SLOT);
        assert_eq!(s.affliction.counters.no_legal_skill, 0);
    }
    // Hurt self: 10 % of max HP (rounded).
    let mut s = with_trait(&c, 0, "t_hurt");
    let (hp, max) = (s.hp[0], s.max_hp[0]);
    assert_eq!(affliction::before_turn(&c, &mut s, 0), TurnFlow::Proceed);
    assert_eq!(s.hp[0], hp - (f32::from(max) * 0.10).round() as i16);
    // Mark self: two rounds.
    let mut s = with_trait(&c, 0, "t_mark");
    let mut tries = 0;
    while s.mark[0] == 0 && tries < 100 {
        reseed(&mut s, tries);
        s.affliction = {
            let mut a = s.affliction;
            a.counters = Default::default();
            a
        };
        affliction::before_turn(&c, &mut s, 0);
        tries += 1;
    }
    assert_eq!(s.mark[0], c.rules.affliction.mark_self_rounds);
    // Move back one rank (positive = back [unverified]).
    let mut s = with_trait(&c, 0, "t_move");
    assert_eq!(s.rank_of(0), 1);
    affliction::before_turn(&c, &mut s, 0);
    assert_eq!(s.rank_of(0), 2);
    // Virtue: heal self 10 % of max HP on the 25 % roll.
    let base = with_trait(&c, 0, "vir_a");
    let mut healed = 0;
    for i in 0..400u64 {
        let mut t = base;
        t.hp[0] = 1;
        reseed(&mut t, 900 + i);
        affliction::before_turn(&c, &mut t, 0);
        if t.hp[0] > 1 {
            healed += 1;
            assert_eq!(
                t.hp[0],
                (1 + (f32::from(t.max_hp[0]) * 0.10).round() as i16).min(t.max_hp[0])
            );
        }
    }
    assert!(near(healed, 400, 0.25, 4.5), "{healed} of 400");
}

// ----------------------------------------------------------- determinism ----

fn episode(c: &Content, seed: u64, stress: i16) -> BattleState {
    let mut sc = synthetic::scenarios().remove(0);
    for h in &mut sc.heroes {
        h.stress = stress;
    }
    sc.max_rounds = Some(30);
    let cs = compile(c, &sc, true).expect("compiles");
    let mut s = cs.spawn(c, Seed::single(seed));
    let mut policy = Pcg32::new(seed, 99);
    while s.outcome == Outcome::Ongoing {
        let m = action::mask(c, &s);
        let a = random_legal(m, &mut policy).expect("a legal action");
        action::apply(c, &mut s, a).expect("legal");
        if s.actor == NO_SLOT {
            sim::advance(c, &mut s);
        }
    }
    s
}

#[test]
fn full_fights_are_deterministic_and_stay_in_bounds() {
    let mut c = content_from(ACTIVE_TRAITS, true);
    c.rules.virtue_chance = 0.5;
    let (mut onsets, mut act_outs, mut unsupported) = (0u32, 0u32, 0u32);
    for seed in 0..120u64 {
        let a = episode(&c, seed, 92);
        let b = episode(&c, seed, 92);
        assert_eq!(a, b, "seed {seed}: same seed, same fight");
        for h in 0..4 {
            assert!(a.hp[h] >= 0 && a.hp[h] <= a.max_hp[h].max(0), "seed {seed}");
            assert!((0..=200).contains(&a.stress[h]), "seed {seed}");
        }
        let k = a.affliction.counters;
        onsets += u32::from(k.onsets);
        act_outs += u32::from(k.act_outs);
        unsupported += u32::from(k.unsupported_act_outs);
    }
    assert!(onsets > 20, "onsets: {onsets}");
    assert!(act_outs > 20, "act-outs: {act_outs}");
    assert!(
        unsupported > 0,
        "unsupported act-outs are counted: {unsupported}"
    );
}

#[test]
fn the_module_has_its_own_random_stream() {
    // Enabled with no usable trait (no trait library) versus disabled: the
    // hero decisions, hits, crits and stress are identical, because the module
    // never draws from the combat stream (it only reads a copy to seed
    // itself). The module's own bookkeeping is the only difference.
    let off = content_from(r#"{"traits": []}"#, false);
    let on = content_from(r#"{"traits": []}"#, true);
    let mut with_onset = 0;
    for seed in 0..120u64 {
        let mut a = episode(&off, seed, 92);
        let mut b = episode(&on, seed, 92);
        with_onset += usize::from((0..4).any(|h| a.has(h, flag::AFFLICTED | flag::VIRTUOUS)));
        assert!(
            b.affliction.counters.unresolved_onsets > 0
                || !(0..4).any(|h| b.has(h, flag::AFFLICTED | flag::VIRTUOUS))
        );
        a.affliction = Default::default();
        b.affliction = Default::default();
        assert_eq!(a, b, "seed {seed}");
    }
    assert!(
        with_onset > 20,
        "the comparison must include onsets: {with_onset}"
    );
}

#[test]
fn trait_records_that_the_install_check_prints_parse_and_sum() {
    let mut d = Diagnostics::new();
    let ts = dd_data::traits::parse_traits(TRAITS, &mut d);
    let t = ts.iter().find(|t| t.id == "vir_a").unwrap();
    assert!(t.is_virtue() && !t.is_affliction());
    assert_eq!(t.turn_start_weight_sum(), Some(100.0));
    let broken = ts.iter().find(|t| t.id == "t_broken").unwrap();
    assert_eq!(
        broken.turn_start_weight_sum(),
        None,
        "a row without a chance"
    );
    let map = ts.iter().map(|t| (t.id.clone(), t.clone())).collect();
    let text = dd_data::traits::act_out_census(&map);
    assert!(text.contains("vir_a"));
    assert!(text.contains("heal_self:25=10"));
    assert!(text.contains("mark_self:?"), "unusable weight shown as ?");
}

// ------------------------------------------- review fixes (PR #65 review) ----

#[test]
fn only_traits_with_is_generated_true_are_candidates() {
    // `is_generated` true, false and absent: the absent one is not generated
    // (None is never defaulted), so it is never weighted and never picked.
    let traits = r#"{"traits": [
     {"id": "g_yes", "overstress_type": "affliction", "buff_ids": [], "is_generated": true, "combat_start_turn_act_outs": [{"id": "nothing", "chance": 1}]},
     {"id": "g_no", "overstress_type": "affliction", "buff_ids": [], "is_generated": false, "combat_start_turn_act_outs": [{"id": "nothing", "chance": 1}]},
     {"id": "g_absent", "overstress_type": "affliction", "buff_ids": [], "combat_start_turn_act_outs": [{"id": "nothing", "chance": 1}]}
    ]}"#;
    let mut c = content_from(traits, true);
    c.rules.virtue_chance = 0.0;
    c.rules.virtue_chance_range = (0.0, 1.0);
    let base = fight(&c);
    let yes = affliction::trait_index(&c, "g_yes").unwrap();
    assert_eq!(
        affliction::onset_weights(&c, &base, 0, false),
        vec![(yes, 4.0)]
    );
    for i in 0..300u64 {
        let mut s = base;
        reseed(&mut s, i);
        sim::add_stress(&c, &mut s, 0, 100);
        affliction::sync(&c, &mut s);
        assert_eq!(s.affliction.trait_of(0), Some(yes), "seed {i}");
    }
}

#[test]
fn refracted_starts_at_three_and_grows_by_two() {
    let traits = r#"{"traits": [
     {"id": "refracted", "overstress_type": "affliction", "buff_ids": [], "is_generated": true, "combat_start_turn_act_outs": [{"id": "nothing", "chance": 1}]},
     {"id": "aff_a", "overstress_type": "affliction", "buff_ids": [], "is_generated": true, "combat_start_turn_act_outs": [{"id": "nothing", "chance": 1}]}
    ]}"#;
    let c = content_from(traits, true);
    let mut s = fight(&c);
    let (r, a) = (
        affliction::trait_index(&c, "refracted").unwrap(),
        affliction::trait_index(&c, "aff_a").unwrap(),
    );
    assert_eq!(
        affliction::onset_weights(&c, &s, 0, false),
        vec![(a, 4.0), (r, 3.0)]
    );
    assert!(affliction::set_history(&c, &mut s, 0, "refracted", 2));
    assert!(affliction::set_history(&c, &mut s, 0, "aff_a", 1));
    assert_eq!(
        affliction::onset_weights(&c, &s, 0, false),
        vec![(a, 6.0), (r, 7.0)],
        "Refracted 3 + 2n, others 4 + 2n"
    );
}

#[test]
fn a_virtue_turn_resets_the_back_to_back_rule() {
    // [unverified] design choice (see `before_turn`): hero 0 acts out, hero 1
    // (virtuous) takes a turn, hero 2 may act out right after.
    let c = content(true);
    let mut s = with_trait(&c, 0, "t_bark");
    affliction::set_trait(&c, &mut s, 1, "vir_b", false).unwrap();
    affliction::set_trait(&c, &mut s, 2, "t_bark", false).unwrap();
    affliction::before_turn(&c, &mut s, 0);
    assert_eq!(s.affliction.counters.act_outs, 1);
    affliction::before_turn(&c, &mut s, 1);
    affliction::before_turn(&c, &mut s, 2);
    assert_eq!(s.affliction.counters.act_outs, 2, "not blocked");
    assert_eq!(s.affliction.counters.blocked_by_spacing, 0);
    // Without the virtue turn in between, the second act-out is blocked.
    let mut s = with_trait(&c, 0, "t_bark");
    affliction::set_trait(&c, &mut s, 2, "t_bark", false).unwrap();
    affliction::before_turn(&c, &mut s, 0);
    affliction::before_turn(&c, &mut s, 2);
    assert_eq!(s.affliction.counters.act_outs, 1);
    assert_eq!(s.affliction.counters.blocked_by_spacing, 1);
}

#[test]
fn a_broken_virtue_restores_max_hp_and_caps_current_hp() {
    let traits = r#"{"traits": [
     {"id": "tough_vir", "overstress_type": "virtue", "buff_ids": ["t_maxhp_up"], "is_generated": true, "combat_start_turn_act_outs": [{"id": "nothing", "chance": 1}]}
    ]}"#;
    let mut c = content_from(traits, true);
    c.rules.virtue_chance = 1.0;
    c.rules.virtue_chance_range = (0.0, 1.0);
    let mut s = fight(&c);
    let max0 = s.max_hp[1];
    sim::add_stress(&c, &mut s, 1, 100);
    affliction::sync(&c, &mut s);
    assert!(s.max_hp[1] > max0, "virtue raised max HP");
    s.hp[1] = s.max_hp[1];
    s.stress[1] = 190;
    sim::add_stress(&c, &mut s, 1, 30);
    affliction::sync(&c, &mut s);
    assert_eq!(s.max_hp[1], max0);
    assert!(s.hp[1] <= s.max_hp[1], "hp {} max {}", s.hp[1], s.max_hp[1]);
}

#[test]
fn act_out_kind_table_and_match_arms_agree() {
    // Every id in the table compiles to a supported kind with usable data;
    // an id outside the table is unsupported even with the same data.
    for (id, _) in affliction::ACT_OUT_IDS {
        let t = format!(
            r#"{{"traits": [{{"id": "x", "overstress_type": "affliction", "buff_ids": [], "combat_start_turn_act_outs":
              [{{"id": "{id}", "chance": 10, "data": {{"number_value": 1, "string_value": ""}}}}]}}]}}"#
        );
        let mut d = Diagnostics::new();
        let t = dd_data::traits::parse_traits(&t, &mut d).remove(0);
        let b = affliction::compile_behaviour(&t);
        assert_ne!(
            b.act_outs[0].kind,
            affliction::ActOutKind::Unsupported,
            "table id {id} has no match arm"
        );
    }
    let t = r#"{"traits": [{"id": "x", "overstress_type": "affliction", "buff_ids": [], "combat_start_turn_act_outs":
              [{"id": "not_in_table", "chance": 10, "data": {"number_value": 1}}]}]}"#;
    let mut d = Diagnostics::new();
    let t = dd_data::traits::parse_traits(t, &mut d).remove(0);
    assert_eq!(
        affliction::compile_behaviour(&t).act_outs[0].kind,
        affliction::ActOutKind::Unsupported
    );
}

#[test]
fn the_report_lists_recalled_and_fixture_act_out_ids_as_approximated() {
    let c = content(true);
    let rep = affliction::report(&c);
    assert!(
        rep.approximated
            .iter()
            .any(|l| l.contains("trait t_move: act-out change_position [recalled id]")),
        "{:?}",
        rep.approximated
    );
    assert!(
        rep.approximated
            .iter()
            .any(|l| l.contains("trait vir_a: act-out heal_self [fixture id]"))
    );
    assert!(
        rep.approximated
            .iter()
            .any(|l| l.contains("class- and DLC-gated"))
    );
    assert!(
        !rep.approximated
            .iter()
            .any(|l| l.contains("[wiki page example]"))
    );
}
