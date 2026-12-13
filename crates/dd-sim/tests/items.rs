//! Combat item use (D-071): the torch item through the action space, the
//! mask, the light model, and the exclusion of items whose rule is not
//! verified.

use dd_core::{Action, ActionKind};
use dd_sim::action::{self, ITEM_BASE, NUM_ACTIONS, SimAction};
use dd_sim::items::{self, InventoryEntry, MAX_ITEM_KINDS};
use dd_sim::state::{BattleState, TORCH_MAX, TORCH_UNKNOWN};
use dd_sim::{Content, Seed, compile, legal_core_actions, mask, sim, step, synthetic};

fn entry(slot: u32, id: &str, count: u32) -> InventoryEntry {
    InventoryEntry {
        slot,
        id: id.into(),
        count,
    }
}

fn fight(torch: Option<u8>, inv: &[InventoryEntry]) -> (Content, BattleState) {
    let c = synthetic::mechanics_content();
    let mut sc = synthetic::mechanics_scenarios().remove(0);
    sc.torch = torch;
    let compiled = compile(&c, &sc, false).expect("compile");
    let mut s = compiled.template;
    items::install(&c, &mut s, inv);
    s.rng = dd_sim::rng::Streams::from_seed(Seed::single(11));
    sim::advance(&c, &mut s);
    assert!(s.actor < 4, "a hero acts first");
    // Monsters that acted before the first hero may have moved the torch
    // (the fixture has torch skills): pin the level under test.
    s.torch = torch.unwrap_or(TORCH_UNKNOWN);
    (c, s)
}

fn c_items_fit() -> bool {
    synthetic::mechanics_content().items.len() <= MAX_ITEM_KINDS
}

#[test]
fn action_space_has_one_bit_per_item_kind_and_fits_the_mask() {
    assert_eq!(NUM_ACTIONS, 22 + MAX_ITEM_KINDS);
    assert!(c_items_fit());
    assert_eq!(synthetic::mechanics_content().items[0].id, "torch");
    assert_eq!(
        SimAction::decode(ITEM_BASE),
        Some(SimAction::UseItem { item: 0 })
    );
    assert_eq!(
        SimAction::decode(NUM_ACTIONS as u8 - 1),
        Some(SimAction::UseItem {
            item: MAX_ITEM_KINDS as u8 - 1
        })
    );
    assert_eq!(SimAction::decode(NUM_ACTIONS as u8), None);
}

#[test]
fn torch_is_legal_with_a_known_light_and_raises_it_by_25() {
    let (c, mut s) = fight(Some(40), &[entry(1, "torch", 3)]);
    let a = ITEM_BASE;
    assert_ne!(mask(&c, &s) & (1 << a), 0);
    let core = action::to_core_action(&c, &s, a);
    assert_eq!(core, Action::use_item("torch", 1));
    assert_eq!(core.typed_kind(), Some(ActionKind::UseItem));
    assert!(legal_core_actions(&c, &s).contains(&core));
    action::apply(&c, &mut s, a).unwrap();
    assert_eq!(s.torch, 65);
    assert_eq!(s.items[1].count, 2);
    // Kinds that are not in the catalog have no action.
    assert_eq!(mask(&c, &s) >> (ITEM_BASE + 1), 0);
    // The item is a separate action: the same hero still acts (user-stated,
    // not measured; the default of `SimRules::item_ends_turn`).
    assert_ne!(s.actor, dd_sim::state::NO_SLOT);
    let mut c2 = c.clone();
    c2.rules.item_ends_turn = true;
    let (_, mut s2) = fight(Some(40), &[entry(1, "torch", 3)]);
    action::apply(&c2, &mut s2, a).unwrap();
    assert_eq!(
        s2.actor,
        dd_sim::state::NO_SLOT,
        "switch on: the item ends the turn"
    );
}

/// A turn-keeping item: `env::step` does not advance past the hero, the
/// light applies immediately, and the hero then attacks in the same turn
/// (torch then attack versus attack alone).
#[test]
fn the_hero_acts_again_after_an_item_with_the_new_light_in_effect() {
    let r = dd_sim::DefaultReward::default();
    let (c, s0) = fight(Some(0), &[entry(0, "torch", 2)]);
    let hero = s0.actor;
    let round = s0.round;
    let mut s = s0;
    step(&c, &mut s, ITEM_BASE, &r).unwrap();
    assert_eq!(s.actor, hero, "same hero decides again");
    assert_eq!(s.round, round);
    assert_eq!(s.torch, 25);
    assert_eq!(s.items[0].count, 1);
    // The light is in effect for the attack that follows: the band of the
    // new level, not of the old one.
    let band_now = *sim::light(&c, &s).expect("band");
    let band_before = *sim::light(&c, &s0).expect("band");
    assert!(band_now.monster_acc < band_before.monster_acc);
    let attack = (0..16u8).find(|a| mask(&c, &s) & (1 << a) != 0).unwrap();
    step(&c, &mut s, attack, &r).unwrap();
    assert_ne!(s.actor, hero, "the attack ended the turn");
    // Attack alone: the item is still in the stack.
    let mut alone = s0;
    step(&c, &mut alone, attack, &r).unwrap();
    assert_eq!(items::consumed(&s0, &alone), 0);
    assert_eq!(items::consumed(&s0, &s), 1);
}

/// Item uses are limited by the stack: a stack of 2 allows two uses in one
/// turn (light permitting) and then the action is gone.
#[test]
fn item_uses_in_one_turn_are_limited_by_the_stack_and_the_light() {
    let r = dd_sim::DefaultReward::default();
    let (c, mut s) = fight(Some(0), &[entry(0, "torch", 2)]);
    let hero = s.actor;
    step(&c, &mut s, ITEM_BASE, &r).unwrap();
    step(&c, &mut s, ITEM_BASE, &r).unwrap();
    assert_eq!((s.actor, s.torch), (hero, 50));
    assert_eq!(mask(&c, &s) >> ITEM_BASE, 0, "stack used up");
    assert_ne!(mask(&c, &s) & (1 << dd_sim::action::PASS), 0);
}

#[test]
fn light_is_capped_and_a_full_torch_makes_the_item_illegal() {
    let (c, mut s) = fight(Some(90), &[entry(0, "torch", 1)]);
    action::apply(&c, &mut s, ITEM_BASE).unwrap();
    assert_eq!(s.torch, TORCH_MAX);
    assert!(!s.items[0].is_some(), "the last item empties the slot");
    let (c, s) = fight(Some(TORCH_MAX), &[entry(0, "torch", 4)]);
    assert_eq!(mask(&c, &s) & (1 << ITEM_BASE), 0, "nothing to gain at 100");
}

#[test]
fn unknown_light_is_never_guessed_so_the_torch_is_not_legal() {
    let (c, s) = fight(None, &[entry(0, "torch", 4)]);
    assert_eq!(s.torch, TORCH_UNKNOWN);
    assert_eq!(mask(&c, &s) >> ITEM_BASE, 0);
}

#[test]
fn the_torch_feeds_the_light_bands() {
    use dd_sim::rules::LightBand;
    let (mut c, s) = fight(Some(40), &[entry(0, "torch", 1)]);
    // Two invented bands: dark (<= 50) helps the monsters, light does not.
    c.rules.light_bands[0] = LightBand {
        lower: 0.0,
        upper: 50.0,
        monster_acc: 0.10,
        hero_stress: 0.25,
        ..LightBand::default()
    };
    c.rules.light_bands[1] = LightBand {
        lower: 50.0,
        upper: 1000.0,
        ..LightBand::default()
    };
    c.rules.n_light_bands = 2;
    let before = sim::light(&c, &s).copied().expect("band at 40");
    assert_eq!(before.monster_acc, 0.10);
    let gain = items::light_gain(&c, &s, 0);
    assert!((gain - 0.35).abs() < 1e-6, "{gain}");
    let mut t = s;
    items::use_item(&c, &mut t, 0);
    assert_eq!(t.torch, 65);
    let after = sim::light(&c, &t).copied().expect("band at 65");
    assert_eq!(after.monster_acc, 0.0);
    assert_eq!(after.hero_stress, 0.0);
    // No gain when the torch is unknown or the slot is empty.
    assert_eq!(items::light_gain(&c, &t, 0), 0.0);
}

#[test]
fn equal_stacks_in_several_slots_are_one_action_on_the_first_slot() {
    let (c, mut s) = fight(Some(30), &[entry(4, "torch", 1), entry(9, "torch", 5)]);
    let m = mask(&c, &s);
    assert_eq!(m >> ITEM_BASE, 1, "one torch action");
    assert_eq!(
        action::to_core_action(&c, &s, ITEM_BASE),
        Action::use_item("torch", 4)
    );
    // After the first stack is used up, the action points at the next one.
    items::use_item(&c, &mut s, 0);
    assert!(!s.items[4].is_some());
    assert_eq!(
        action::to_core_action(&c, &s, ITEM_BASE),
        Action::use_item("torch", 9)
    );
    assert_eq!(s.items[9].count, 5);
}

#[test]
fn unverified_and_out_of_range_entries_are_excluded_and_reported() {
    let c = synthetic::mechanics_content();
    let mut s = compile(&c, &synthetic::mechanics_scenarios().remove(0), false)
        .unwrap()
        .template;
    let rep = items::install(
        &c,
        &mut s,
        &[
            entry(0, "holy_water", 2),
            entry(1, "antivenom", 1),
            entry(2, "torch", 2),
            entry(16, "torch", 1),
            entry(4, "torch", 0),
        ],
    );
    assert_eq!(rep.omitted.len(), 3, "{:?}", rep.omitted);
    assert!(rep.omitted[0].contains("holy_water") && rep.omitted[0].contains("not verified"));
    assert!(rep.omitted[2].contains("beyond"));
    assert!(!s.items[0].is_some() && !s.items[1].is_some() && s.items[2].is_some());
    assert!(!rep.approximated.is_empty(), "turn-cost note present");
    assert!(rep.approximated[0].contains("[unverified]"));
    assert!(rep.combat_item_excluded);
    // A shovel is excluded but is not a combat candidate (no HUD note).
    let rep = items::install(&c, &mut s, &[entry(0, "shovel", 1)]);
    assert_eq!(rep.omitted.len(), 1);
    assert!(!rep.combat_item_excluded && rep.approximated.is_empty());
}

#[test]
fn an_empty_inventory_changes_nothing() {
    let c = synthetic::mechanics_content();
    let sc = synthetic::mechanics_scenarios().remove(0);
    let compiled = compile(&c, &sc, false).unwrap();
    let s = compiled.spawn(&c, Seed::single(5));
    assert_eq!(mask(&c, &s) >> ITEM_BASE, 0);
    let rep = items::install(&c, &mut compiled.template.clone(), &[]);
    assert!(rep.omitted.is_empty() && rep.approximated.is_empty());
}

#[test]
fn consumed_counts_what_was_used() {
    let (c, s) = fight(Some(10), &[entry(0, "torch", 3)]);
    let mut t = s;
    let r = dd_sim::DefaultReward::default();
    step(&c, &mut t, ITEM_BASE, &r).unwrap();
    assert_eq!(items::consumed(&s, &t), 1);
    assert_eq!(items::consumed(&s, &s), 0);
}

#[test]
fn an_illegal_item_action_is_rejected() {
    let (c, mut s) = fight(Some(10), &[]);
    assert!(action::apply(&c, &mut s, ITEM_BASE).is_err());
}

/// Light gain at the ends of the meter with the real-format band table
/// (`darkness.range_table`, bands `(-inf, 0]`, `(0, 50]`, `(50, inf)`): the
/// level 0 is the lowest band, 100 has nothing to gain.
#[test]
fn light_gain_at_torch_0_and_100_uses_the_real_format_bands() {
    // 0 -> 25: band 0 to band 1: acc .15 -> .10, dmg .30 -> .20, crit .06
    // -> .04, hero crit .03 -> .02, stress .40 -> .25 (hero dodge 0 both).
    let (c, s) = fight(Some(0), &[entry(0, "torch", 1)]);
    assert_eq!(c.rules.n_light_bands, 3);
    let g = items::light_gain(&c, &s, 0);
    assert!((g - 0.31).abs() < 1e-4, "{g}");
    assert_ne!(mask(&c, &s) & (1 << ITEM_BASE), 0);
    // 40 -> 65 crosses into the top band.
    let (c, s) = fight(Some(40), &[entry(0, "torch", 1)]);
    let g = items::light_gain(&c, &s, 0);
    assert!((g - 0.60).abs() < 1e-4, "{g}");
    // 90 -> 100 stays in the top band: no gain, but legal (torch < 100).
    let (c, s) = fight(Some(90), &[entry(0, "torch", 1)]);
    assert_eq!(items::light_gain(&c, &s, 0), 0.0);
    // 100: nothing to gain, the action is not legal and the gain is 0.
    let (c, s) = fight(Some(100), &[entry(0, "torch", 1)]);
    assert_eq!(items::light_gain(&c, &s, 0), 0.0);
    assert_eq!(mask(&c, &s) & (1 << ITEM_BASE), 0);
}

/// A stack the state cannot hold is excluded and listed, never clamped.
#[test]
fn a_stack_over_255_is_excluded_not_clamped() {
    let c = synthetic::mechanics_content();
    let mut s = compile(&c, &synthetic::mechanics_scenarios().remove(0), false)
        .unwrap()
        .template;
    let rep = items::install(
        &c,
        &mut s,
        &[entry(0, "torch", 300), entry(1, "torch", 255)],
    );
    assert!(!s.items[0].is_some(), "no made-up count of 255");
    assert_eq!(s.items[1].count, 255);
    assert_eq!(rep.omitted.len(), 1);
    assert!(rep.omitted[0].contains("300") && rep.omitted[0].contains("excluded"));
    assert!(rep.combat_item_excluded);
}
