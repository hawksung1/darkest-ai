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
    items::install(&mut s, inv);
    s.rng = dd_sim::rng::Streams::from_seed(Seed::single(11));
    sim::advance(&c, &mut s);
    assert!(s.actor < 4, "a hero acts first");
    // Monsters that acted before the first hero may have moved the torch
    // (the fixture has torch skills): pin the level under test.
    s.torch = torch.unwrap_or(TORCH_UNKNOWN);
    (c, s)
}

#[test]
fn action_space_has_one_bit_per_item_kind_and_fits_the_mask() {
    assert_eq!(NUM_ACTIONS, 22 + MAX_ITEM_KINDS);
    assert!(items::VERIFIED.len() <= MAX_ITEM_KINDS);
    assert_eq!(items::VERIFIED[0].id, "torch");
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
    // The item ended the hero's turn (sim choice).
    assert_eq!(s.actor, dd_sim::state::NO_SLOT);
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
    items::use_item(&mut t, 0);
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
    items::use_item(&mut s, 0);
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
}

#[test]
fn an_empty_inventory_changes_nothing() {
    let c = synthetic::mechanics_content();
    let sc = synthetic::mechanics_scenarios().remove(0);
    let compiled = compile(&c, &sc, false).unwrap();
    let s = compiled.spawn(&c, Seed::single(5));
    assert_eq!(mask(&c, &s) >> ITEM_BASE, 0);
    let rep = items::install(&mut compiled.template.clone(), &[]);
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
