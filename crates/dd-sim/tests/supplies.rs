//! Supply items from effect data (D-077): bandage, antivenom, medicinal
//! herbs, holy water, dog treats. Every effect comes from the loaded
//! `effect:` records (synthetic records in the install's shape); an item
//! whose record has a field the compiler does not understand is excluded
//! and the reason is listed.

use dd_core::Action;
use dd_sim::action::{self, ITEM_BASE};
use dd_sim::content::{Content, StatKind};
use dd_sim::items::{self, InventoryEntry, ItemTarget, MAX_ITEM_KINDS, StateKnowledge};
use dd_sim::state::{BattleState, BuffInst, Dot, NO_SLOT, PERMANENT, TORCH_UNKNOWN};
use dd_sim::{DefaultReward, Seed, SimRules, compile, mask, sim, step, synthetic};

fn entry(slot: u32, id: &str, count: u32) -> InventoryEntry {
    InventoryEntry {
        slot,
        id: id.into(),
        count,
    }
}

fn kind_of(c: &Content, id: &str) -> u8 {
    c.items
        .iter()
        .position(|d| d.id == id)
        .unwrap_or_else(|| panic!("{id} not in the catalog {:?}", c.items)) as u8
}

fn bit(c: &Content, id: &str) -> u32 {
    1 << (u32::from(ITEM_BASE) + u32::from(kind_of(c, id)))
}

fn fight_with(c: &Content, inv: &[InventoryEntry]) -> BattleState {
    let mut sc = synthetic::mechanics_scenarios().remove(0);
    sc.torch = Some(60);
    let compiled = compile(c, &sc, false).expect("compile");
    let mut s = compiled.template;
    items::install(c, &mut s, inv);
    s.rng = dd_sim::rng::Streams::from_seed(Seed::single(11));
    sim::advance(c, &mut s);
    assert!(s.actor < 4, "a hero acts first");
    s.torch = 60;
    // Monsters that acted first may have left effects: start clean.
    for h in 0..8 {
        s.bleed[h] = [Dot::default(); 4];
        s.blight[h] = [Dot::default(); 4];
        s.buffs[h] = [None; dd_sim::state::MAX_BUFFS];
    }
    s
}

fn fight(inv: &[InventoryEntry]) -> (Content, BattleState) {
    let c = synthetic::supply_content();
    let s = fight_with(&c, inv);
    (c, s)
}

fn dot(amount: i16, rounds: u8) -> Dot {
    Dot { amount, rounds }
}

#[test]
fn the_catalog_is_built_from_the_effect_data() {
    let c = synthetic::supply_content();
    let ids: Vec<&str> = c.items.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "torch",
            "antivenom",
            "bandage",
            "dog_treats",
            "holy_water",
            "medicinal_herbs",
            "no_chance_salve",
            "own_tonic"
        ]
    );
    assert_eq!(c.item_ids(), ids, "checkpoint header order = kind order");
    assert!(c.items.len() <= MAX_ITEM_KINDS);
    assert!(c.items[0].is_torch());
    assert_eq!(c.items[0].target, ItemTarget::None);
    assert!(c.items[0].approximated[0].contains("+25"));
    let by = |id: &str| &c.items[kind_of(&c, id) as usize];
    assert_eq!(by("bandage").target, ItemTarget::Hero);
    assert_eq!(by("own_tonic").target, ItemTarget::User);
    // The mechanics fixture alone has no supply effect: only the torch.
    assert_eq!(synthetic::mechanics_content().items.len(), 1);
}

#[test]
fn items_with_an_unmodelled_field_stay_excluded_with_the_reason() {
    let c = synthetic::supply_content();
    let why = |id: &str| {
        c.report
            .item_exclusions
            .get(id)
            .cloned()
            .unwrap_or_default()
    };
    assert!(
        why("laudanum").contains("effect key clear"),
        "{}",
        why("laudanum")
    );
    assert!(
        why("spice").contains("sequential_use_effects"),
        "{}",
        why("spice")
    );
    assert!(why("quinine").contains("chance below 100%"));
    assert!(why("mystery_salve").contains("mystery_key"));
    // A record without the item flag, and a district override, are not
    // items of their own.
    assert!(!c.report.item_exclusions.contains_key("not_an_item"));
    assert!(
        !c.report
            .item_exclusions
            .contains_key("district_bandage_override")
    );
    assert!(c.items.iter().all(|d| d.id != "not_an_item"));
    // The override is named in the base item's notes.
    let bandage = &c.items[kind_of(&c, "bandage") as usize];
    assert!(
        bandage
            .approximated
            .iter()
            .any(|n| n.contains("district_bandage_override") && n.contains("[unverified]"))
    );
    // Install reports excluded entries with the reason and the HUD flag.
    let mut s = fight_with(&c, &[]);
    let rep = items::install(
        &c,
        &mut s,
        &[
            entry(0, "laudanum", 2),
            entry(1, "spice", 1),
            entry(2, "mystery", 1),
        ],
    );
    assert_eq!(rep.omitted.len(), 3, "{:?}", rep.omitted);
    assert!(rep.omitted[0].contains("effect key clear") && rep.omitted[0].contains("slot 1"));
    assert!(rep.omitted[1].contains("sequential_use_effects"));
    assert!(rep.omitted[2].contains("not verified"));
    assert!(rep.combat_item_excluded);
    assert!(s.items.iter().all(|i| !i.is_some()));
}

#[test]
fn more_kinds_than_action_slots_are_excluded_not_squeezed() {
    let mut d = dd_data::Diagnostics::new();
    let mut g = synthetic::supply_game_data();
    let mut text = String::new();
    for i in 0..12 {
        text.push_str(&format!(
            "effect: .name \"zz_cure_{i:02}\" .target \"target\" .chance 100% .item true .cure_bleed true\n"
        ));
    }
    for e in dd_data::effects::parse_effects(&text, &mut d).0 {
        g.effects.insert(e.name.clone(), e);
    }
    let c = Content::from_game_data(&g, SimRules::fallback());
    assert_eq!(c.items.len(), MAX_ITEM_KINDS);
    let over = c
        .report
        .item_exclusions
        .values()
        .filter(|r| r.contains("no free action slot"))
        .count();
    assert!(over >= 10, "{over}");
    const { assert!(action::NUM_ACTIONS <= 32) };
}

#[test]
fn the_item_effect_follows_the_data_not_a_constant() {
    let mut g = synthetic::supply_game_data();
    // Same record, other numbers: duration 2, dodge +0.30.
    let mut d = dd_data::Diagnostics::new();
    for b in dd_data::buffs::parse_buffs(
        r#"{"buffs": [{"id": "syn_holy_dodge", "stat_type": "combat_stat_add", "stat_sub_type": "defense_rating", "amount": 0.3, "rule_type": "always"}]}"#,
        &mut d,
    ) {
        g.buffs.insert(b.id.clone(), b);
    }
    g.effects.get_mut("holy_water").unwrap().duration = Some(2);
    let c = Content::from_game_data(&g, SimRules::fallback());
    let mut s = fight_with(&c, &[entry(0, "holy_water", 2)]);
    items::use_item(&c, &mut s, kind_of(&c, "holy_water"));
    let got: Vec<BuffInst> = (0..4)
        .flat_map(|h| s.buffs[h].iter().flatten().copied())
        .filter(|b| b.stat == StatKind::Dodge)
        .collect();
    assert_eq!(got.len(), 1, "{got:?}");
    assert!((got[0].amount - 0.3).abs() < 1e-6 && got[0].rounds == 2);
}

#[test]
fn bandage_cures_bleed_on_the_hero_who_needs_it_and_the_action_names_it() {
    let (c, mut s) = fight(&[entry(3, "bandage", 2)]);
    let a = ITEM_BASE + kind_of(&c, "bandage");
    assert_eq!(mask(&c, &s) & (1 << a), 0, "nobody bleeds: not legal");
    // Hero at slot 2 bleeds more than the one at slot 1; blight is not cured.
    s.bleed[1][0] = dot(2, 2);
    s.bleed[2][0] = dot(3, 4);
    s.blight[2][0] = dot(2, 3);
    assert_ne!(mask(&c, &s) & (1 << a), 0);
    let core = action::to_core_action(&c, &s, a);
    let rank = s.rank_of(2);
    assert_eq!(core, Action::use_item_on("bandage", 3, rank));
    assert_eq!(core.item_target(), Some(rank));
    assert!(action::legal_core_actions(&c, &s).contains(&core));
    let hero = s.actor;
    action::apply(&c, &mut s, a).unwrap();
    assert_eq!(s.bleed[2], [Dot::default(); 4], "cured");
    assert_eq!(s.blight[2][0], dot(2, 3), "bandage does not cure blight");
    assert_eq!(s.bleed[1][0], dot(2, 2), "other heroes untouched");
    assert_eq!(s.items[3].count, 1);
    assert_eq!(s.actor, hero, "the same hero acts again");
}

#[test]
fn equal_benefit_goes_to_the_frontmost_hero() {
    let (c, mut s) = fight(&[entry(0, "bandage", 1)]);
    for h in 0..4 {
        s.max_hp[h] = 30;
        s.bleed[h][0] = dot(2, 3);
    }
    let front = s.at_rank(0, 1) as usize;
    assert_eq!(
        items::target_slot(&c, &s, kind_of(&c, "bandage")),
        Some(front)
    );
    let core = action::to_core_action(&c, &s, ITEM_BASE + kind_of(&c, "bandage"));
    assert_eq!(core.item_target(), Some(1));
}

#[test]
fn antivenom_cures_blight_only() {
    let (c, mut s) = fight(&[entry(0, "antivenom", 1)]);
    let a = ITEM_BASE + kind_of(&c, "antivenom");
    s.bleed[0][0] = dot(2, 3);
    assert_eq!(mask(&c, &s) & (1 << a), 0, "a bleed alone is not its job");
    s.blight[0][0] = dot(2, 3);
    action::apply(&c, &mut s, a).unwrap();
    assert_eq!(s.blight[0], [Dot::default(); 4]);
    assert_eq!(s.bleed[0][0], dot(2, 3));
    assert_eq!(s.items[0].count, 0, "stack used up");
    assert_eq!(mask(&c, &s) & (1 << a), 0);
}

#[test]
fn medicinal_herbs_clear_timed_harmful_buffs_only() {
    let (c, mut s) = fight(&[entry(0, "medicinal_herbs", 3)]);
    let k = kind_of(&c, "medicinal_herbs");
    let a = ITEM_BASE + k;
    assert_eq!(mask(&c, &s) & (1 << a), 0, "no debuff: not legal");
    let b = |stat, amount, rounds| BuffInst {
        stat,
        amount,
        rounds,
        stress_above: i16::MIN,
    };
    let h = 1;
    s.buffs[h][0] = Some(b(StatKind::Acc, -0.1, 3)); // timed debuff
    s.buffs[h][1] = Some(b(StatKind::StressMult, 0.2, 2)); // timed debuff
    s.buffs[h][2] = Some(b(StatKind::Dodge, 0.1, 3)); // timed buff
    s.buffs[h][3] = Some(b(StatKind::Spd, -2.0, PERMANENT)); // battle-long
    assert_ne!(mask(&c, &s) & (1 << a), 0);
    assert_eq!(items::target_slot(&c, &s, k), Some(h));
    action::apply(&c, &mut s, a).unwrap();
    assert!(s.buffs[h][0].is_none() && s.buffs[h][1].is_none());
    assert!(s.buffs[h][2].is_some(), "a buff is not a debuff");
    assert!(s.buffs[h][3].is_some(), "battle-long changes stay");
    assert_eq!(mask(&c, &s) & (1 << a), 0, "nothing left to clear");
}

#[test]
fn the_clear_debuff_switch_excludes_herbs() {
    let mut rules = SimRules::fallback();
    rules.clear_debuff_timed = false;
    let c = Content::from_game_data(&synthetic::supply_game_data(), rules);
    assert!(c.items.iter().all(|d| d.id != "medicinal_herbs"));
    assert!(c.report.item_exclusions["medicinal_herbs"].contains("clear_debuff_timed"));
    // The others are unaffected.
    assert!(c.items.iter().any(|d| d.id == "bandage"));
}

#[test]
fn holy_water_and_dog_treats_apply_data_buffs_and_never_stack() {
    let (c, mut s) = fight(&[entry(0, "holy_water", 3), entry(1, "dog_treats", 3)]);
    let hw = kind_of(&c, "holy_water");
    let dt = kind_of(&c, "dog_treats");
    assert_ne!(mask(&c, &s) & (1 << (ITEM_BASE + hw)), 0);
    let target = items::target_slot(&c, &s, hw).expect("a hero");
    action::apply(&c, &mut s, ITEM_BASE + hw).unwrap();
    let held: Vec<_> = s.buffs[target].iter().flatten().collect();
    assert!(
        held.iter()
            .any(|b| b.stat == StatKind::Dodge && (b.amount - 0.1).abs() < 1e-6 && b.rounds == 4),
        "{held:?}"
    );
    // Not legal on the same hero again; legal on another one (frontmost
    // hero without the buff).
    let again = items::target_slot(&c, &s, hw);
    assert_ne!(again, Some(target));
    // Dog treats: accuracy and the two damage ends for 3 rounds.
    action::apply(&c, &mut s, ITEM_BASE + dt).unwrap();
    let t2 = (0..4)
        .find(|&h| s.buffs[h].iter().flatten().any(|b| b.stat == StatKind::Acc))
        .expect("treated hero");
    let stats: Vec<StatKind> = s.buffs[t2].iter().flatten().map(|b| b.stat).collect();
    for want in [StatKind::Acc, StatKind::DmgLow, StatKind::DmgHigh] {
        assert!(stats.contains(&want), "{want:?} in {stats:?}");
    }
    // Four heroes: the fifth use of a buff item finds nobody to benefit.
    for _ in 0..4 {
        if mask(&c, &s) & (1 << (ITEM_BASE + hw)) != 0 {
            action::apply(&c, &mut s, ITEM_BASE + hw).unwrap();
        }
    }
    assert_eq!(mask(&c, &s) & (1 << (ITEM_BASE + hw)), 0);
}

#[test]
fn a_performer_item_is_used_on_the_acting_hero_without_a_target_step() {
    let (c, mut s) = fight(&[entry(2, "own_tonic", 1)]);
    let a = ITEM_BASE + kind_of(&c, "own_tonic");
    let actor = s.actor as usize;
    // Blight on another hero does not make it legal.
    let other = (0..4).find(|&h| h != actor).unwrap();
    s.blight[other][0] = dot(2, 3);
    assert_eq!(mask(&c, &s) & (1 << a), 0);
    s.blight[actor][0] = dot(2, 3);
    let core = action::to_core_action(&c, &s, a);
    assert_eq!(core, Action::use_item("own_tonic", 2));
    assert_eq!(core.item_target(), None);
    action::apply(&c, &mut s, a).unwrap();
    assert_eq!(s.blight[actor], [Dot::default(); 4]);
    assert_eq!(s.blight[other][0], dot(2, 3));
}

#[test]
fn the_turn_cost_switch_applies_to_supplies_too() {
    let (mut c, mut s) = fight(&[entry(0, "bandage", 1)]);
    s.bleed[0][0] = dot(2, 3);
    let a = ITEM_BASE + kind_of(&c, "bandage");
    let mut keeps = s;
    action::apply(&c, &mut keeps, a).unwrap();
    assert_ne!(keeps.actor, NO_SLOT);
    c.rules.item_ends_turn = true;
    action::apply(&c, &mut s, a).unwrap();
    assert_eq!(s.actor, NO_SLOT, "switch on: the item ends the turn");
}

#[test]
fn dead_or_absent_targets_are_never_chosen_and_no_effect_without_need() {
    let (c, mut s) = fight(&[entry(0, "bandage", 1)]);
    // The only bleeding hero is a corpse: nothing to cure.
    s.bleed[3][0] = dot(2, 3);
    s.flags[3] |= dd_sim::state::flag::CORPSE;
    assert_eq!(items::target_slot(&c, &s, kind_of(&c, "bandage")), None);
    assert_eq!(mask(&c, &s) >> ITEM_BASE, 0);
    // An unknown torch level does not affect supplies (they do not use it).
    s.flags[3] &= !dd_sim::state::flag::CORPSE;
    s.torch = TORCH_UNKNOWN;
    assert_ne!(mask(&c, &s) & bit(&c, "bandage"), 0);
}

#[test]
fn item_gain_prefers_the_bigger_cure_and_is_zero_when_unusable() {
    let (c, mut s) = fight(&[entry(0, "bandage", 1)]);
    let k = kind_of(&c, "bandage");
    assert_eq!(items::gain(&c, &s, k), 0.0);
    s.bleed[1][0] = dot(1, 1);
    let small = items::gain(&c, &s, k);
    s.bleed[1][0] = dot(4, 4);
    let big = items::gain(&c, &s, k);
    assert!(0.0 < small && small < big && big <= 0.1, "{small} {big}");
}

/// Items are part of random play and the trace is a function of the seed.
#[test]
fn episodes_with_supplies_are_deterministic() {
    let r = DefaultReward::default();
    let run = |seed: u64| {
        let c = synthetic::supply_content();
        let mut s = fight_with(
            &c,
            &[
                entry(0, "bandage", 3),
                entry(1, "antivenom", 2),
                entry(2, "holy_water", 2),
                entry(3, "dog_treats", 2),
            ],
        );
        for h in 0..4 {
            s.bleed[h][0] = dot(2, 5);
            s.blight[h][0] = dot(1, 5);
        }
        s.rng = dd_sim::rng::Streams::from_seed(Seed::single(seed));
        let mut pol = dd_sim::Pcg32::new(seed, 5);
        let mut trace = Vec::new();
        while !s.outcome.is_over() {
            let a = dd_sim::random_legal(mask(&c, &s), &mut pol).unwrap();
            step(&c, &mut s, a, &r).unwrap();
            trace.push((a, s.hp, s.items));
        }
        trace
    };
    assert_eq!(run(3), run(3));
    assert!(run(3).iter().any(|t| t.0 >= ITEM_BASE), "items were played");
}

#[test]
fn item_records_without_target_are_excluded_and_without_chance_labelled() {
    let c = synthetic::supply_content();
    assert!(c.report.item_exclusions["no_target_salve"].contains("no .target"));
    assert!(c.items.iter().all(|d| d.id != "no_target_salve"));
    let salve = &c.items[kind_of(&c, "no_chance_salve") as usize];
    assert!(
        salve
            .approximated
            .iter()
            .any(|n| n.contains("no .chance") && n.contains("[unverified"))
    );
}

/// The operation keys are read only for item effects: a skill that uses
/// them (here a monster's skills) stays unsupported, so dropping the
/// item-mode check would fail this.
#[test]
fn skill_effects_with_item_operation_keys_stay_unsupported() {
    let c = synthetic::supply_content();
    for (effect, key) in [
        ("Syn Skill Cure Bleed", "cure_bleed"),
        ("Syn Skill Cure Poison", "cure_poison"),
        ("Syn Skill Clear Debuff", "clear_debuff"),
    ] {
        let e = c
            .effects
            .iter()
            .find(|e| e.name == effect)
            .unwrap_or_else(|| panic!("{effect} compiled"));
        assert!(
            e.unsupported.iter().any(|u| u.contains(key)),
            "{effect}: {:?}",
            e.unsupported
        );
        assert_eq!(e.n_ops, 0, "no operation was compiled for {effect}");
    }
    // The same keys on an item record compile.
    let bandage = c.items.iter().find(|d| d.id == "bandage").unwrap();
    assert!(c.effects[bandage.effect as usize].unsupported.is_empty());
}

/// A buff that is already on the hero is refreshed, never stacked, and a
/// partly expired one can be refreshed again.
#[test]
fn an_identical_buff_is_refreshed_not_stacked() {
    let (c, mut s) = fight(&[entry(0, "holy_water", 5)]);
    let k = kind_of(&c, "holy_water");
    let a = ITEM_BASE + k;
    // Only one hero can matter: treat the others as already covered.
    let dodge = |s: &BattleState, h: usize| -> Vec<BuffInst> {
        s.buffs[h]
            .iter()
            .flatten()
            .copied()
            .filter(|b| b.stat == StatKind::Dodge)
            .collect()
    };
    let first = items::target_slot(&c, &s, k).expect("a hero");
    action::apply(&c, &mut s, a).unwrap();
    assert_eq!(dodge(&s, first).len(), 1);
    assert_eq!(dodge(&s, first)[0].rounds, 4);
    // Cover the other heroes too, so the only possible target is `first`.
    for h in (0..4).filter(|&h| h != first) {
        s.buffs[h][0] = Some(BuffInst {
            stat: StatKind::Dodge,
            amount: 0.1,
            rounds: 4,
            stress_above: i16::MIN,
        });
    }
    assert_eq!(mask(&c, &s) & (1 << a), 0, "all four have full rounds left");
    // One round left on `first`: a use is legal again and refreshes it.
    for b in s.buffs[first].iter_mut().flatten() {
        b.rounds = 1;
    }
    assert_eq!(items::target_slot(&c, &s, k), Some(first));
    action::apply(&c, &mut s, a).unwrap();
    let after = dodge(&s, first);
    assert_eq!(after.len(), 1, "refreshed, not stacked: {after:?}");
    assert_eq!(after[0].rounds, 4);
    assert_eq!(mask(&c, &s) & (1 << a), 0);
    assert_eq!(s.items[0].count, 3, "two uses consumed");
}

#[test]
fn unread_hero_state_excludes_supplies_that_need_it() {
    let c = synthetic::supply_content();
    let mut s = fight_with(&c, &[]);
    let inv = [
        entry(0, "bandage", 2),
        entry(1, "holy_water", 1),
        entry(2, "medicinal_herbs", 1),
        entry(3, "torch", 2),
        entry(4, "own_tonic", 1),
    ];
    let rep = items::install_with(&c, &mut s, &inv, StateKnowledge::NONE);
    assert!(rep.state_unread_excluded);
    assert!(!rep.combat_item_excluded, "not a rules problem");
    assert_eq!(rep.omitted.len(), 4, "{:?}", rep.omitted);
    assert!(rep.omitted[0].contains("bandage") && rep.omitted[0].contains("bleed/blight"));
    assert!(rep.omitted[1].contains("holy_water") && rep.omitted[1].contains("buffs"));
    assert!(s.items[0].def == items::NO_ITEM && s.items[3].is_some());
    // No note about excluded items in the approximations either.
    assert!(rep.approximated.iter().all(|a| !a.contains("bandage")));
    assert!(rep.approximated.iter().all(|a| !a.contains("item target")));
    // Each knowledge bit lifts its own group.
    let mut s = fight_with(&c, &[]);
    let rep = items::install_with(
        &c,
        &mut s,
        &inv,
        StateKnowledge {
            dots: true,
            buffs: false,
            library_buff_stats: 0,
        },
    );
    assert!(s.items[0].is_some() && !s.items[1].is_some() && !s.items[2].is_some());
    assert_eq!(rep.omitted.len(), 2);
    let mut s = fight_with(&c, &[]);
    items::install_with(&c, &mut s, &inv, StateKnowledge::ALL);
    assert!(s.items[..5].iter().all(|i| i.is_some()));
}

/// Partial knowledge of buffs: an item whose buffs are buff-library entries
/// needs only the stats it buffs; stat-key buffs and debuff clears need
/// every buff.
#[test]
fn library_buff_items_need_only_their_own_stats_known() {
    let c = synthetic::supply_content();
    // Provenance: holy water's buff is a library entry, dog treats' are stat
    // keys, the torch and the cures have no buff.
    let lib = |id: &str| c.items[kind_of(&c, id) as usize].buffs_from_library;
    assert!(lib("holy_water"));
    assert!(!lib("dog_treats") && !lib("bandage") && !lib("torch"));
    let inv = [
        entry(0, "holy_water", 1),
        entry(1, "dog_treats", 1),
        entry(2, "medicinal_herbs", 1),
        entry(3, "bandage", 1),
    ];
    let known = |stats: u32| StateKnowledge {
        dots: false,
        buffs: false,
        library_buff_stats: stats,
    };
    // The stat holy water buffs (dodge) known: holy water is in, the rest
    // (stat keys, debuff clear, a cure that needs dots) stays out.
    let mut s = fight_with(&c, &[]);
    let rep = items::install_with(&c, &mut s, &inv, known(StatKind::Dodge.bit()));
    assert!(s.items[0].is_some(), "holy water");
    assert!(!s.items[1].is_some() && !s.items[2].is_some() && !s.items[3].is_some());
    assert_eq!(rep.omitted.len(), 3, "{:?}", rep.omitted);
    assert!(rep.omitted[0].contains("dog_treats") && rep.omitted[0].contains("buffs"));
    assert!(rep.omitted[1].contains("medicinal_herbs") && rep.omitted[1].contains("buffs"));
    assert!(rep.omitted[2].contains("bandage") && rep.omitted[2].contains("bleed/blight"));
    assert!(rep.state_unread_excluded);
    // Another stat known (or none): holy water is out again.
    for stats in [0, StatKind::Acc.bit(), StatKind::ResBleed.bit()] {
        let mut s = fight_with(&c, &[]);
        items::install_with(&c, &mut s, &inv, known(stats));
        assert!(!s.items[0].is_some(), "mask {stats:#x}");
    }
    // `buffs` set lifts everything about buffs whatever the mask says.
    let mut s = fight_with(&c, &[]);
    items::install_with(
        &c,
        &mut s,
        &inv,
        StateKnowledge {
            dots: false,
            buffs: true,
            library_buff_stats: 0,
        },
    );
    assert!(s.items[0].is_some() && s.items[1].is_some() && s.items[2].is_some());
    assert!(!s.items[3].is_some(), "the cure still needs dots");
}

#[test]
fn every_stat_has_its_own_mask_bit() {
    use std::collections::BTreeSet;
    let all = [
        StatKind::Acc,
        StatKind::Dodge,
        StatKind::Prot,
        StatKind::Spd,
        StatKind::Crit,
        StatKind::DmgLow,
        StatKind::DmgHigh,
        StatKind::StressMult,
        StatKind::CritReceived,
        StatKind::HealReceived,
        StatKind::ResStun,
        StatKind::ResBlight,
        StatKind::ResBleed,
        StatKind::ResDebuff,
        StatKind::ResMove,
        StatKind::ResDeathblow,
        StatKind::ResDisease,
        StatKind::VirtueChance,
        StatKind::MaxHp,
    ];
    let bits: BTreeSet<u32> = all.iter().map(|k| k.bit()).collect();
    assert_eq!(bits.len(), all.len());
    assert!(all.iter().all(|k| k.bit().count_ones() == 1));
}

/// The hero target is part of what `enforce_legal` checks.
#[test]
fn enforce_legal_rejects_a_wrong_or_missing_target_on_a_supply_use() {
    use dd_core::{RankedAction, enforce_legal};
    let (c, mut s) = fight(&[entry(3, "bandage", 2)]);
    s.bleed[2][0] = dot(3, 4);
    let legal = action::legal_core_actions(&c, &s);
    let rank = s.rank_of(2);
    let right = Action::use_item_on("bandage", 3, rank);
    assert!(legal.contains(&right));
    let wrong_rank = (1..=4u8).find(|&r| r != rank).unwrap();
    let ranked = vec![
        RankedAction::new(Action::use_item_on("bandage", 3, wrong_rank), 0.9),
        RankedAction::new(Action::use_item("bandage", 3), 0.8),
        RankedAction::new(right.clone(), 0.1),
    ];
    let out = enforce_legal(ranked, &legal);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].action, right);
}
