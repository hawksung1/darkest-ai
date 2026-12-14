//! Table-driven tests: one row per operation (a decided case and a refusal
//! naming its reason), the catalogue pinned to the router's ownership table,
//! and the refused operations never emitted by any real module.

use std::collections::{BTreeMap, BTreeSet};

use dd_core::{Action, ActionKind, ParamValue};
use dd_data::outofcombat::OocDomain;

use super::*;
use crate::camp::{self, CampHeroState, CampInput};
use crate::campaign::Mode;
use crate::dungeon::tests as dt;
use crate::dungeon::{self, DungeonEntry, DungeonOutput, HereProps, LootInput, LootItem, Prop};
use crate::economy::{CostBracket, UpgradeOffer, UpgradeTree, wiki};
use crate::party::TrinketFact;
use crate::party::fixtures::{hero as phero, quest};
use crate::prep::{self, PrepConfig, PrepInput, Selection};
use crate::provision::fixtures::{policy, profiles, shop};
use crate::quirks::QuirkRules;
use crate::quirks::fixtures::book;
use crate::router::{Owner, owner_of};
use crate::town::{
    self, Activity, ActivityKind, Building, HeroStatus, RecruitOffer, SlotPool, TownConfig,
    TownHero, TownInput,
};
use crate::{Resolved, Unresolved, WorldView};

/// What an operation decided: its kind and target id.
type Decided = (ActionKind, Option<String>);

// ---- catalogue ----------------------------------------------------------------

#[test]
fn every_operation_has_exactly_one_row() {
    assert_eq!(Operation::ALL.len(), CATALOGUE.len());
    for (i, op) in Operation::ALL.iter().enumerate() {
        assert_eq!(op.index(), i, "{op:?}");
        assert_eq!(
            CATALOGUE.iter().filter(|r| r.op == *op).count(),
            1,
            "{op:?}"
        );
        assert_eq!(spec(*op).op, *op);
    }
    let names: BTreeSet<_> = CATALOGUE.iter().map(|r| r.name).collect();
    assert_eq!(names.len(), CATALOGUE.len(), "duplicate name");
    for r in CATALOGUE {
        assert!(!r.readiness.note().is_empty(), "{}", r.name);
    }
}

#[test]
fn the_catalogue_follows_the_router_ownership_table() {
    for r in CATALOGUE {
        assert_eq!(
            owner_of(r.kind),
            Some(Owner::Module(r.module)),
            "{}: {:?} is not owned by {:?}",
            r.name,
            r.kind,
            r.module
        );
        assert!(crate::router::allowed_kinds(r.module).contains(&r.kind));
    }
}

#[test]
fn every_planner_kind_has_an_operation() {
    let covered: BTreeSet<ActionKind> = CATALOGUE.iter().map(|r| r.kind).collect();
    for k in ActionKind::ALL {
        match owner_of(*k) {
            Some(Owner::CombatBrain) => assert!(!covered.contains(k), "{k:?} is combat"),
            Some(Owner::Module(_)) => assert!(covered.contains(k), "{k:?} has no operation"),
            None => panic!("{k:?} has no owner"),
        }
    }
}

#[test]
fn the_refused_operations_are_exactly_the_unmodelled_ones() {
    let names: Vec<&str> = refused().map(|r| r.name).collect();
    assert_eq!(
        names,
        [
            "discard_loot",
            "dungeon_panel",
            "prep_stage",
            "spend_gear",
            "sell_item"
        ]
    );
}

#[test]
fn the_readiness_labels_are_pinned() {
    let tag = |r: Readiness| match r {
        Readiness::Live(_) => "live",
        Readiness::Partial(_) => "partial",
        Readiness::NeedsData(_) => "needs_data",
        Readiness::NeedsReader(_) => "needs_reader",
        Readiness::Refused(_) => "refused",
    };
    let got: Vec<(&str, &str)> = CATALOGUE
        .iter()
        .map(|r| (r.name, tag(r.readiness)))
        .collect();
    let want = [
        ("walk_to_next_room", "live"),
        ("enter_boss", "needs_reader"),
        ("open_curio", "needs_data"),
        ("disarm_trap", "needs_data"),
        ("clear_obstacle", "needs_reader"),
        ("use_torch", "live"),
        ("make_camp", "needs_reader"),
        ("retreat", "partial"),
        ("pick_up_loot", "needs_reader"),
        ("discard_loot", "refused"),
        ("dungeon_panel", "refused"),
        ("camp_meal", "needs_reader"),
        ("camp_skill", "needs_reader"),
        ("end_camp", "needs_reader"),
        ("choose_quest", "needs_reader"),
        ("select_party", "needs_reader"),
        ("equip_trinket", "partial"),
        ("buy_provisions", "needs_reader"),
        ("embark", "needs_reader"),
        ("prep_stage", "refused"),
        ("upgrade_building", "needs_reader"),
        ("recruit", "needs_reader"),
        ("dismiss", "needs_reader"),
        ("treat", "needs_reader"),
        ("open_building", "partial"),
        ("spend_gear", "refused"),
        ("sell_item", "refused"),
    ];
    assert_eq!(got, want);
}

// ---- helpers ---------------------------------------------------------------------

fn kind_of(e: &DungeonEntry) -> Decided {
    (e.task.action.typed_kind().unwrap(), e.target.clone())
}

fn is_interact(e: &DungeonEntry, object: &str) -> bool {
    e.task.action.typed_kind() == Some(ActionKind::Interact)
        && matches!(e.task.action.params.get("object"), Some(ParamValue::Str(o)) if o == object)
}

/// The entry of an operation in a dungeon output, or the reason it is
/// missing: the `skipped` row with that subject prefix, else `fallback`.
fn dungeon_op(
    out: Resolved<DungeonOutput>,
    want: impl Fn(&DungeonEntry) -> bool,
    subject: &str,
    fallback: Unresolved,
) -> Resolved<Decided> {
    let o = out?;
    if let Some(e) = o.entries.iter().find(|e| want(e)) {
        assert_eq!(o.decision.total_percent(), 100);
        return Ok(kind_of(e));
    }
    Err(o
        .skipped
        .iter()
        .find(|s| s.subject.starts_with(subject))
        .map_or(fallback, |s| s.reason))
}

// ---- dungeon operations ---------------------------------------------------------

fn walk(i: dungeon::DungeonInput) -> Resolved<Decided> {
    dungeon_op(
        dt::run(&dt::world(), &i),
        |e| e.task.action.kind == "walk",
        "walk",
        Unresolved::Pending("no walk"),
    )
}

fn boss(party_unread: bool) -> Resolved<Decided> {
    let mut i = dt::input();
    i.map = Some(dt::boss_map());
    i.quest_type = Some("kill_monster".into());
    i.here = Some(dungeon::Position {
        area: 4,
        tile: Some(2),
    });
    if party_unread {
        i.party = None;
    }
    dungeon_op(
        dt::run(&dt::world(), &i),
        |e| e.task.action.kind == "enter_boss",
        "enter_boss",
        Unresolved::Pending("no boss"),
    )
}

fn curio(table_row: bool) -> Resolved<Decided> {
    let mut i = dt::input();
    i.props = Some(HereProps {
        curio: Some(Prop::Present("ornate_chest".into())),
        trap: Some(Prop::Absent),
        obstacle: Some(Prop::Absent),
    });
    i.inventory = Some(vec![
        dt::stack(0, "torch", 3),
        dt::stack(2, "skeleton_key", 1),
    ]);
    i.curios = Some(if table_row {
        BTreeMap::from([(
            "ornate_chest".to_string(),
            dt::curio_rule(0.5, Some("skeleton_key"), 0.05, 0.6),
        )])
    } else {
        BTreeMap::new()
    });
    dungeon_op(
        dt::run(&dt::world(), &i),
        |e| is_interact(e, "curio"),
        "curio",
        Unresolved::Pending("no curio"),
    )
}

fn trap(table_row: bool) -> Resolved<Decided> {
    let mut i = dt::input();
    i.props = Some(HereProps {
        curio: Some(Prop::Absent),
        trap: Some(Prop::Present("spike_trap".into())),
        obstacle: Some(Prop::Absent),
    });
    i.traps = Some(if table_row {
        BTreeMap::from([(
            "spike_trap".to_string(),
            dungeon::TrapRule {
                p_disarm: Some(0.8),
            },
        )])
    } else {
        BTreeMap::new()
    });
    dungeon_op(
        dt::run(&dt::world(), &i),
        |e| is_interact(e, "trap"),
        "trap",
        Unresolved::Pending("no trap"),
    )
}

fn obstacle(decoded: bool) -> Resolved<Decided> {
    let mut i = dt::input();
    i.props = Some(HereProps {
        curio: Some(Prop::Absent),
        trap: Some(Prop::Absent),
        obstacle: if decoded {
            Some(Prop::Present("rubble".into()))
        } else {
            None
        },
    });
    i.inventory = Some(vec![dt::stack(0, "torch", 3), dt::stack(3, "shovel", 1)]);
    dungeon_op(
        dt::run(&dt::world(), &i),
        |e| is_interact(e, "obstacle"),
        "obstacle",
        Unresolved::MissingInput("here_obstacle"),
    )
}

fn torch(torch_level: u8, inventory_read: bool) -> Resolved<Decided> {
    let mut w = dt::world();
    w.torch = Some(torch_level);
    let mut i = dt::input();
    if !inventory_read {
        i.inventory = None;
    }
    dungeon_op(
        dt::run(&w, &i),
        |e| e.task.action.typed_kind() == Some(ActionKind::UseItem),
        "torch",
        Unresolved::Pending("light is fine"),
    )
}

fn camp_op(party_unread: bool) -> Resolved<Decided> {
    let mut i = dt::tired(80, 40);
    if party_unread {
        i.party = None;
    }
    dungeon_op(
        dt::run(&dt::world(), &i),
        |e| e.task.action.typed_kind() == Some(ActionKind::Camp),
        "camp",
        Unresolved::Pending("no camp"),
    )
}

fn retreat(allowed: Option<bool>) -> Resolved<Decided> {
    let mut i = dt::input();
    i.party = Some(vec![dt::hero("1", 40, 95), dt::hero("2", 40, 10)]);
    i.retreat_allowed = allowed;
    dungeon_op(
        dt::run(&dt::world(), &i),
        |e| e.task.action.typed_kind() == Some(ActionKind::Abandon),
        "abandon",
        Unresolved::Pending("no retreat"),
    )
}

fn loot(items_read: bool) -> Resolved<Decided> {
    let input = LootInput {
        items: items_read.then(|| {
            vec![LootItem {
                slot: 0,
                id: "ruby".into(),
                value: Some(1250.0),
            }]
        }),
        free_slots: Some(3),
    };
    let legal = [dungeon::take_all_action(), dungeon::take_item_action(0)];
    let d = crate::router::dispatch_loot(&input, &legal)?;
    assert_eq!(d.total_percent(), 100);
    Ok((d.entries()[0].task.action.typed_kind().unwrap(), None))
}

// ---- camp screen -------------------------------------------------------------------

fn camp_screen(op: Operation, readable: bool) -> Resolved<Decided> {
    use dd_sim::camp::{MealRow, MealTable};
    let row = |k: &str, r: f32, h: f32, s: f32| MealRow {
        kind: k.into(),
        rations: r,
        healing: h,
        stress: s,
    };
    let heroes: Vec<CampHeroState> = ["a", "b"]
        .iter()
        .map(|id| CampHeroState {
            id: (*id).into(),
            class: Some("crusader".into()),
            alive: Some(true),
            // A healthy, calm party is when ending the camp is the best press.
            hp: Some(if op == O::EndCamp { 40 } else { 20 }),
            max_hp: Some(40),
            stress: Some(if op == O::EndCamp { 0 } else { 60 }),
            afflicted: Some(false),
            bleed: Some(false),
            blight: Some(false),
            disease: Some(false),
            worth: 1.0,
            skills: Some(vec!["encourage".into()]),
        })
        .collect();
    let input = CampInput {
        heroes,
        meals: Some(MealTable {
            rows: vec![row("half", 2.0, 0.0, 0.0), row("full", 4.0, 0.1, 0.0)],
            rejected: vec![],
        }),
        skills: Some(crate::camp_skills::shared_wiki_table()),
        meal_done: if readable {
            Some(op != O::CampMeal)
        } else {
            None
        },
        bonfire: Some(false),
        in_entrance_room: Some(false),
        firewood: Some(1),
    };
    let w = WorldView {
        raid_active: Some(true),
        camp_points: Some(12),
        food: Some(12),
        data_loaded: Some(camp::REQUIRED_DATA.iter().copied().collect()),
        ..WorldView::default()
    };
    let mut legal = vec![camp::end_action()];
    for r in &input.meals.as_ref().unwrap().rows {
        legal.push(camp::meal_action(&r.kind));
    }
    legal.push(camp::skill_action("a", "encourage", Some("b")));
    legal.push(camp::skill_action("b", "encourage", Some("a")));
    // `default_uses: Some(1)` is the caller's explicit assumption (E-CAMP
    // has not read the real uses per camp); without it the skill is skipped.
    let cfg = camp::CampConfig {
        default_uses: Some(1),
        ..camp::CampConfig::default()
    };
    let o = camp::plan(&w, &input, &cfg, &legal)?;
    assert_eq!(o.decision.total_percent(), 100);
    let want = spec(op).kind;
    o.entries
        .iter()
        .find(|e| e.task.action.typed_kind() == Some(want))
        .map(|_| (want, None))
        .ok_or(Unresolved::Pending("the plan did not reach this step"))
}

// ---- prep -----------------------------------------------------------------------------

fn prep_world(gold: u64) -> WorldView {
    WorldView {
        mode: Some(Mode::Stygian),
        gold: Some(gold),
        roster_size: Some(5),
        quests_on_offer: Some(vec!["q1".into()]),
        data_loaded: Some(prep::REQUIRED_DATA.iter().copied().collect()),
        ..WorldView::default()
    }
}

fn prep_input() -> PrepInput {
    let mut b = crate::party::TrinketBook::new();
    b.insert(
        "ring".into(),
        TrinketFact {
            classes: vec![],
            rating: Some(1.0),
        },
    );
    PrepInput {
        heroes: vec![
            phero("a", "crusader", 3, 10, &[0b0011, 0b0011, 0b1100, 0b1100]),
            phero("b", "vestal", 3, 20, &[0b1100, 0b1100, 0b1100, 0b0110]),
            phero("c", "highwayman", 3, 0, &[0b0011, 0b0111, 0b0001, 0b0011]),
            phero(
                "d",
                "plague_doctor",
                4,
                30,
                &[0b1100, 0b1000, 0b1110, 0b1100],
            ),
            phero("e", "leper", 3, 40, &[0b0001, 0b0011, 0b0010, 0b0001]),
        ],
        quests: vec![quest("q1", 3, 4)],
        book: b,
        trinket_stash: Some(vec!["ring".into()]),
        shop: Some(shop()),
        policy: Some(policy()),
        profiles: Some(profiles()),
        selection: Some(Selection::default()),
    }
}

/// Every action prep might emit, as the legal list.
fn prep_legal(i: &PrepInput) -> Vec<Action> {
    let mut v = vec![Action::new("embark")];
    for q in &i.quests {
        v.push(Action::new("choose_quest").with("quest", q.id.as_str()));
    }
    for h in &i.heroes {
        for slot in 1..=4i64 {
            v.push(
                Action::new("set_party")
                    .with("hero", h.id.as_str())
                    .with("slot", slot),
            );
        }
        for t in i.trinket_stash.iter().flatten() {
            v.push(
                Action::new("equip")
                    .with("hero", h.id.as_str())
                    .with("trinket", t.as_str()),
            );
        }
    }
    for n in 0..=100i64 {
        for item in ["torch", "food", "shovel"] {
            v.push(Action::new("provision").with("item", item).with("count", n));
        }
    }
    v
}

/// The prep stage a selection state stands at.
#[derive(Clone, Copy)]
enum Stage {
    Empty,
    QuestChosen,
    PartyChosen,
    Equipped,
    Provisioned,
}

fn prep_step(stage: Stage) -> Resolved<Decided> {
    let mut i = prep_input();
    let w = prep_world(5000);
    let cfg = PrepConfig::default();
    let best = prep::plan(&w, &i, &cfg, &prep_legal(&i))?.plans[0].clone();
    let mut sel = Selection::default();
    if !matches!(stage, Stage::Empty) {
        sel.quest = Some("q1".into());
    }
    if matches!(
        stage,
        Stage::PartyChosen | Stage::Equipped | Stage::Provisioned
    ) {
        sel.party = [0, 1, 2, 3].map(|s| best.party.get(s).cloned());
    }
    if matches!(stage, Stage::Equipped | Stage::Provisioned) {
        i.trinket_stash = Some(vec![]);
    }
    if matches!(stage, Stage::Provisioned) {
        for l in &best.provision.lines {
            sel.provisions.insert(l.item.clone(), l.want);
        }
    }
    i.selection = Some(sel);
    let o = prep::plan(&w, &i, &cfg, &prep_legal(&i))?;
    assert_eq!(o.decision.total_percent(), 100);
    let e = &o.entries[0];
    assert_eq!(e.source, prep::SOURCE_LABEL);
    assert!(e.uncalibrated);
    assert_eq!(e.needs_confirm, prep::needs_confirm(&e.task.action));
    Ok((e.task.action.typed_kind().unwrap(), None))
}

// ---- town ---------------------------------------------------------------------------------

fn town_world(gold: u64, roster: u32) -> WorldView {
    WorldView {
        mode: Some(Mode::Stygian),
        gold: Some(gold),
        roster_size: Some(roster),
        data_loaded: Some(town::REQUIRED_DATA.iter().copied().collect()),
        ..WorldView::default()
    }
}

fn thero(id: &str, stress: u16, worth: f64, quirks: &[(&str, bool)]) -> TownHero {
    TownHero {
        id: id.into(),
        status: Some(HeroStatus::Idle),
        bracket: Some(CostBracket::Veteran),
        stress: Some(stress),
        worth: Some(worth),
        diseases: Some(vec![]),
        quirks: Some(
            quirks
                .iter()
                .map(|(q, l)| crate::quirks::fixtures::hq(q, *l))
                .collect(),
        ),
    }
}

fn abbey() -> Building {
    Building {
        id: "abbey".into(),
        pools: vec![SlotPool {
            id: "cloister".into(),
            total: Some(1),
            used: Some(0),
        }],
        activities: vec![Activity {
            id: "cloister".into(),
            pool: "cloister".into(),
            kind: ActivityKind::Stress,
            relief: Some(45),
            prices: wiki::abbey_prices(0, 0),
        }],
    }
}

fn tinput(heroes: Vec<TownHero>, ups: Vec<UpgradeOffer>) -> TownInput {
    let cap = heroes.len() as u32 + 3;
    TownInput {
        heroes,
        buildings: Some(vec![abbey()]),
        tree: Some(UpgradeTree {
            offers: ups,
            purchased: BTreeSet::new(),
        }),
        offers: Some(vec![]),
        quirk_book: book(),
        quirk_rules: Some(QuirkRules::wiki_unverified()),
        heirlooms: Some(BTreeMap::new()),
        roster_cap: Some(cap),
    }
}

fn up(id: &str, cost: u64, value: f64) -> UpgradeOffer {
    UpgradeOffer {
        id: id.into(),
        building: "abbey".into(),
        cost: Some(crate::economy::Cost::gold(cost)),
        value: Some(value),
        requires: Some(vec![]),
    }
}

/// Every action the town might emit, as the legal list.
fn town_legal(i: &TownInput) -> Vec<Action> {
    let mut v = vec![town::done_action()];
    for h in &i.heroes {
        v.push(town::dismiss_action(&h.id));
        for b in i.buildings.iter().flatten() {
            for a in &b.activities {
                v.push(town::treat_action(&b.id, &a.id, &h.id, 1, None));
            }
        }
    }
    for o in i.tree.iter().flat_map(|t| &t.offers) {
        v.push(town::upgrade_action(&o.building, &o.id));
    }
    for o in i.offers.iter().flatten() {
        v.push(town::recruit_action(&o.id));
    }
    v
}

fn town_run(w: &WorldView, i: &TownInput) -> Resolved<town::TownOutput> {
    let o = town::plan(w, i, &TownConfig::default(), &town_legal(i))?;
    assert_eq!(o.decision.total_percent(), 100);
    for e in &o.entries {
        assert_eq!(e.source, town::SOURCE_LABEL);
        assert!(e.uncalibrated);
        assert_eq!(e.needs_confirm, town::needs_confirm(&e.task.action));
    }
    Ok(o)
}

fn town_op(o: &town::TownOutput, kind: ActionKind) -> Resolved<Decided> {
    o.entries
        .iter()
        .find(|e| e.task.action.typed_kind() == Some(kind))
        .map(|_| (kind, None))
        .ok_or(Unresolved::Pending("not in the plan"))
}

fn town_upgrade(unread: bool) -> Resolved<Decided> {
    let mut i = tinput(vec![thero("a", 0, 1.0, &[])], vec![up("u1", 3000, 3.0)]);
    if unread {
        i.tree = None;
    }
    town_op(&town_run(&town_world(3000, 1), &i)?, ActionKind::Upgrade)
}

fn town_recruit(unread: bool) -> Resolved<Decided> {
    let mut i = tinput(vec![thero("a", 0, 1.0, &[])], vec![]);
    i.offers = if unread {
        None
    } else {
        Some(vec![RecruitOffer {
            id: "strong".into(),
            class_need: Some(1.5),
            quirks: Some(vec![]),
        }])
    };
    i.roster_cap = Some(2);
    town_op(&town_run(&town_world(0, 1), &i)?, ActionKind::Recruit)
}

fn town_dismiss(unread: bool) -> Resolved<Decided> {
    let mut i = tinput(
        vec![
            thero("a", 0, 1.0, &[("awful", false)]),
            thero("b", 0, 1.0, &[]),
        ],
        vec![],
    );
    i.roster_cap = if unread { None } else { Some(2) };
    i.offers = Some(vec![RecruitOffer {
        id: "r1".into(),
        class_need: Some(2.0),
        quirks: Some(vec![]),
    }]);
    town_op(&town_run(&town_world(0, 2), &i)?, ActionKind::DismissHero)
}

fn town_treat(unread: bool) -> Resolved<Decided> {
    let mut i = tinput(vec![thero("a", 90, 2.0, &[])], vec![]);
    if unread {
        i.buildings = None;
    }
    town_op(&town_run(&town_world(3000, 1), &i)?, ActionKind::Treat)
}

fn town_open_building() -> Resolved<Decided> {
    let i = tinput(vec![thero("a", 0, 1.0, &[])], vec![]);
    town_op(&town_run(&town_world(0, 1), &i)?, ActionKind::Navigate)
}

// ---- the table ------------------------------------------------------------------------------

/// One row per operation with logic: the decided case and a refusal that
/// names its reason (`None`: the operation is decided from nothing the
/// reader could fail to supply in a way this module names).
struct Row {
    op: Operation,
    decided: fn() -> Resolved<Decided>,
    refused: fn() -> Resolved<Decided>,
    why: Unresolved,
}

fn rows() -> Vec<Row> {
    use Unresolved as U;
    vec![
        Row {
            op: O::WalkToNextRoom,
            decided: || walk(dt::input()),
            refused: || {
                walk(dungeon::DungeonInput {
                    in_battle: None,
                    ..dt::input()
                })
            },
            why: U::MissingInput("in_battle"),
        },
        Row {
            op: O::EnterBoss,
            decided: || boss(false),
            refused: || boss(true),
            why: U::MissingInput("party"),
        },
        Row {
            op: O::OpenCurio,
            decided: || curio(true),
            refused: || curio(false),
            why: U::MissingData(OocDomain::Curios),
        },
        Row {
            op: O::DisarmTrap,
            decided: || trap(true),
            refused: || trap(false),
            why: U::MissingInput("trap_p_disarm"),
        },
        Row {
            op: O::ClearObstacle,
            decided: || obstacle(true),
            refused: || obstacle(false),
            why: U::MissingInput("here_obstacle"),
        },
        Row {
            op: O::UseTorch,
            decided: || torch(30, true),
            refused: || torch(30, false),
            why: U::MissingInput("inventory"),
        },
        Row {
            op: O::MakeCamp,
            decided: || camp_op(false),
            refused: || camp_op(true),
            why: U::MissingInput("party"),
        },
        Row {
            op: O::Retreat,
            decided: || retreat(Some(true)),
            refused: || retreat(None),
            why: U::MissingInput("retreat_allowed"),
        },
        Row {
            op: O::PickUpLoot,
            decided: || loot(true),
            refused: || loot(false),
            why: U::MissingInput("loot_items"),
        },
        Row {
            op: O::CampMeal,
            decided: || camp_screen(O::CampMeal, true),
            refused: || camp_screen(O::CampMeal, false),
            why: U::MissingInput("meal_done"),
        },
        Row {
            op: O::CampSkill,
            decided: || camp_screen(O::CampSkill, true),
            refused: || camp_screen(O::CampSkill, false),
            why: U::MissingInput("meal_done"),
        },
        Row {
            op: O::EndCamp,
            decided: || camp_screen(O::EndCamp, true),
            refused: || camp_screen(O::EndCamp, false),
            why: U::MissingInput("meal_done"),
        },
        Row {
            op: O::ChooseQuest,
            decided: || prep_step(Stage::Empty),
            refused: || {
                let mut i = prep_input();
                i.selection = None;
                prep::plan(
                    &prep_world(5000),
                    &i,
                    &PrepConfig::default(),
                    &prep_legal(&i),
                )
                .map(|_| (ActionKind::ChooseQuest, None))
            },
            why: U::MissingInput("selection"),
        },
        Row {
            op: O::SelectParty,
            decided: || prep_step(Stage::QuestChosen),
            refused: || {
                let mut i = prep_input();
                for h in &mut i.heroes {
                    h.level = None;
                }
                prep::plan(
                    &prep_world(5000),
                    &i,
                    &PrepConfig::default(),
                    &prep_legal(&i),
                )
                .map(|_| (ActionKind::SetParty, None))
            },
            why: U::MissingInput("hero.level"),
        },
        Row {
            op: O::EquipTrinket,
            decided: || prep_step(Stage::PartyChosen),
            refused: || {
                let mut i = prep_input();
                i.trinket_stash = None;
                let o = prep::plan(
                    &prep_world(5000),
                    &i,
                    &PrepConfig::default(),
                    &prep_legal(&i),
                )?;
                // The stash is unread: trinkets are n/a, never guessed.
                o.trinkets.map(|()| (ActionKind::Equip, None))
            },
            why: U::MissingInput("trinket_stash"),
        },
        Row {
            op: O::BuyProvisions,
            decided: || prep_step(Stage::Equipped),
            refused: || {
                let mut i = prep_input();
                i.shop = None;
                prep::plan(
                    &prep_world(5000),
                    &i,
                    &PrepConfig::default(),
                    &prep_legal(&i),
                )
                .map(|_| (ActionKind::Provision, None))
            },
            why: U::MissingInput("shop"),
        },
        Row {
            op: O::Embark,
            decided: || prep_step(Stage::Provisioned),
            refused: || {
                let mut w = prep_world(5000);
                w.gold = None;
                let i = prep_input();
                prep::plan(&w, &i, &PrepConfig::default(), &prep_legal(&i))
                    .map(|_| (ActionKind::Embark, None))
            },
            why: U::MissingInput("gold"),
        },
        Row {
            op: O::UpgradeBuilding,
            decided: || town_upgrade(false),
            refused: || town_upgrade(true),
            why: U::MissingInput("upgrade_tree"),
        },
        Row {
            op: O::Recruit,
            decided: || town_recruit(false),
            refused: || town_recruit(true),
            why: U::MissingInput("recruit_offers"),
        },
        Row {
            op: O::Dismiss,
            decided: || town_dismiss(false),
            refused: || town_dismiss(true),
            why: U::MissingInput("roster_cap"),
        },
        Row {
            op: O::Treat,
            decided: || town_treat(false),
            refused: || town_treat(true),
            why: U::MissingInput("buildings"),
        },
        Row {
            op: O::OpenBuilding,
            decided: town_open_building,
            refused: || {
                let i = tinput(vec![thero("a", 0, 1.0, &[])], vec![]);
                let mut w = town_world(0, 1);
                w.roster_size = None;
                town_op(&town_run(&w, &i)?, ActionKind::Navigate)
            },
            why: U::MissingInput("roster_size"),
        },
    ]
}

#[test]
fn every_operation_with_logic_is_decided_and_refuses_by_name() {
    let rows = rows();
    let logic: BTreeSet<Operation> = CATALOGUE
        .iter()
        .filter(|r| r.readiness.has_logic())
        .map(|r| r.op)
        .collect();
    let have: BTreeSet<Operation> = rows.iter().map(|r| r.op).collect();
    assert_eq!(have, logic, "a row per operation with logic, no more");
    assert_eq!(rows.len(), have.len(), "one row per operation");
    for r in rows {
        let name = spec(r.op).name;
        let (kind, _target) =
            (r.decided)().unwrap_or_else(|e| panic!("{name}: decided case refused: {e:?}"));
        assert_eq!(kind, spec(r.op).kind, "{name}");
        assert_eq!((r.refused)().unwrap_err(), r.why, "{name}");
    }
}

#[test]
fn decided_targets_are_game_ids() {
    // The dungeon entries carry the game id they act on.
    assert_eq!(walk(dt::input()).unwrap().1.as_deref(), Some("coAB"));
    assert_eq!(curio(true).unwrap().1.as_deref(), Some("ornate_chest"));
    assert_eq!(trap(true).unwrap().1.as_deref(), Some("spike_trap"));
    assert_eq!(obstacle(true).unwrap().1.as_deref(), Some("rubble"));
    assert_eq!(torch(30, true).unwrap().1.as_deref(), Some("torch"));
    assert_eq!(boss(false).unwrap().1.as_deref(), Some("rooF"));
}

#[test]
fn the_refused_operations_are_never_emitted_by_a_module() {
    // Town: rich fixtures never produce spend, sell_item or a dungeon panel
    // switch; prep never produces navigate; the dungeon never produces
    // discard_item or navigate.
    let towns = [
        (
            tinput(
                vec![thero("a", 90, 2.0, &[("awful", false)])],
                vec![up("u1", 100, 3.0)],
            ),
            town_world(5000, 1),
        ),
        (
            {
                let mut i = tinput(
                    vec![thero("a", 0, 1.0, &[]), thero("b", 0, 1.0, &[])],
                    vec![],
                );
                i.roster_cap = Some(2);
                i.offers = Some(vec![RecruitOffer {
                    id: "r".into(),
                    class_need: Some(2.0),
                    quirks: Some(vec![]),
                }]);
                i
            },
            town_world(0, 2),
        ),
    ];
    for (i, w) in &towns {
        let o = town_run(w, i).unwrap();
        for e in &o.entries {
            let k = e.task.action.typed_kind().unwrap();
            assert!(
                !matches!(k, ActionKind::Spend | ActionKind::SellItem)
                    && (k != ActionKind::Navigate || e.task.action == town::done_action()),
                "{k:?}"
            );
        }
    }
    let i = prep_input();
    let o = prep::plan(
        &prep_world(5000),
        &i,
        &PrepConfig::default(),
        &prep_legal(&i),
    )
    .unwrap();
    assert!(
        o.entries
            .iter()
            .all(|e| e.task.action.typed_kind() != Some(ActionKind::Navigate))
    );
    for scenario in [dt::input(), dt::tired(80, 40), {
        let mut s = dt::input();
        s.party = Some(vec![dt::hero("1", 40, 95), dt::hero("2", 40, 10)]);
        s
    }] {
        let o = dt::run(&dt::world(), &scenario).unwrap();
        assert!(o.entries.iter().all(|e| !matches!(
            e.task.action.typed_kind(),
            Some(ActionKind::DiscardItem | ActionKind::Navigate | ActionKind::Spend)
        )));
    }
}

#[test]
fn every_decision_is_whole_percents_summing_to_100() {
    // A sample across the dungeon module's decisions (the other modules
    // assert it in `town_run`, `prep_step` and `camp_screen`).
    for i in [dt::input(), dt::tired(80, 40), dt::tired(95, 40)] {
        let o = dt::run(&dt::world(), &i).unwrap();
        assert_eq!(o.entries.iter().map(|e| e.percent).sum::<u32>(), 100);
    }
}
