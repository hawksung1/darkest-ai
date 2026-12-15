//! Table-driven tests of the dungeon operations (one table per operation),
//! the refusal rows (every missing input names itself), the loot window and
//! the router path.

use super::*;
use crate::router::{dispatch, dispatch_loot};

// ---- fixtures -------------------------------------------------------------

pub(crate) const A: i32 = 1;
pub(crate) const H_AB: i32 = 2;
pub(crate) const B: i32 = 3;
pub(crate) const H_AC: i32 = 4;
pub(crate) const C: i32 = 5;

pub(crate) fn area(id: i32, name: &str, kind: AreaKind, k: i32, nb: &[i32]) -> MapArea {
    MapArea {
        id,
        name: name.into(),
        kind: Some(kind),
        knowledge: Some(k),
        tiles: Some(if kind == AreaKind::Room { 1 } else { 5 }),
        neighbors: nb.to_vec(),
        trap_present: Some(false),
    }
}

/// A (entrance, explored) - hAB - B (seen), A - hAC - C (seen); hallways seen.
/// The nearest unexplored visible area from A is the hallway `hAB`
/// (lowest id of the two equal-cost hallways).
pub(crate) fn tree_map() -> DungeonMap {
    use AreaKind::{Hallway as H, Room as R};
    DungeonMap {
        areas: vec![
            area(A, "rooA", R, 3, &[H_AB, H_AC]),
            area(H_AB, "coAB", H, 1, &[A, B]),
            area(B, "rooB", R, 1, &[H_AB]),
            area(H_AC, "coAC", H, 1, &[A, C]),
            area(C, "rooC", R, 1, &[H_AC]),
        ],
        entrance: Some(A),
        final_room: FinalRoom::NoBossRoom,
    }
}

/// Two equal routes from A to the unexplored room B: via hAB and via hAD.
pub(crate) fn tie_map() -> DungeonMap {
    use AreaKind::{Hallway as H, Room as R};
    DungeonMap {
        areas: vec![
            area(A, "rooA", R, 3, &[2, 4]),
            area(2, "coAB", H, 3, &[A, 3]),
            area(3, "rooB", R, 1, &[2, 4]),
            area(4, "coAD", H, 3, &[A, 3]),
        ],
        entrance: Some(A),
        final_room: FinalRoom::NoBossRoom,
    }
}

/// A - hAB - B - hBF - F (final, seen). The party is in hBF next to F.
pub(crate) fn boss_map() -> DungeonMap {
    use AreaKind::{Hallway as H, Room as R};
    DungeonMap {
        areas: vec![
            area(A, "rooA", R, 3, &[2]),
            area(2, "coAB", H, 3, &[A, 3]),
            area(3, "rooB", R, 3, &[2, 4]),
            area(4, "coBF", H, 3, &[3, 5]),
            area(5, "rooF", R, 1, &[4]),
        ],
        entrance: Some(A),
        final_room: FinalRoom::Room(5),
    }
}

pub(crate) fn world() -> WorldView {
    WorldView {
        raid_active: Some(true),
        map_rooms_known: Some(5),
        torch: Some(80),
        food: Some(8),
        data_loaded: Some(REQUIRED_DATA.iter().copied().collect()),
        ..WorldView::default()
    }
}

pub(crate) fn hero(id: &str, hp: u32, stress: u16) -> DungeonHero {
    DungeonHero {
        id: id.into(),
        hp: Some(hp),
        max_hp: Some(40),
        stress: Some(stress),
    }
}

pub(crate) fn stack(slot: u8, id: &str, n: u32) -> Stack {
    Stack {
        slot,
        id: Some(id.into()),
        amount: Some(n),
    }
}

pub(crate) fn absent() -> HereProps {
    HereProps {
        curio: Some(Prop::Absent),
        trap: Some(Prop::Absent),
        obstacle: Some(Prop::Absent),
    }
}

pub(crate) fn input() -> DungeonInput {
    DungeonInput {
        in_battle: Some(false),
        quest_type: Some("explore".into()),
        map: Some(tree_map()),
        here: Some(Position {
            area: A,
            tile: Some(0),
        }),
        props: Some(absent()),
        party: Some(vec![hero("1", 40, 10), hero("2", 40, 10)]),
        inventory: Some(vec![stack(0, "torch", 3), stack(1, "food", 8)]),
        curios: Some(BTreeMap::new()),
        traps: Some(BTreeMap::new()),
        retreat_allowed: Some(true),
    }
}

pub(crate) fn cfg() -> DungeonConfig {
    DungeonConfig {
        knowledge: Some(KnowledgeMap::observed_fixture()),
        ..DungeonConfig::default()
    }
}

pub(crate) fn module(i: DungeonInput) -> Dungeon {
    Dungeon::new(i, cfg())
}

pub(crate) fn run(w: &WorldView, i: &DungeonInput) -> Resolved<DungeonOutput> {
    let m = module(i.clone());
    let legal = m.candidate_actions(w)?;
    m.rank_labelled(w, &legal)
}

fn int_of(a: &Action, k: &str) -> i64 {
    match a.params.get(k) {
        Some(ParamValue::Int(n)) => *n,
        _ => -1,
    }
}

fn find(o: &DungeonOutput, kind: ActionKind) -> Option<&DungeonEntry> {
    o.entries
        .iter()
        .find(|e| e.task.action.typed_kind() == Some(kind))
}

fn skipped_has(o: &DungeonOutput, subject: &str, reason: Unresolved) -> bool {
    o.skipped
        .iter()
        .any(|s| s.subject == subject && s.reason == reason)
}

pub(crate) fn curio_rule(by_hand: f64, item: Option<&str>, with: f64, loot: f64) -> CurioRule {
    CurioRule {
        p_negative_by_hand: Some(by_hand),
        item: item.map(str::to_owned),
        p_negative_with_item: Some(with),
        loot_hint: Some(loot),
    }
}

fn assert_invariants(o: &DungeonOutput) {
    assert_eq!(o.decision.total_percent(), 100);
    assert_eq!(o.entries.iter().map(|e| e.percent).sum::<u32>(), 100);
    for e in &o.entries {
        assert_eq!(e.source, SOURCE_LABEL);
        assert!(e.uncalibrated);
        assert_eq!(e.task.module, ModuleId::Dungeon);
        assert_eq!(e.needs_confirm, needs_confirm(&e.task.action));
        assert!(!e.ends_turn, "no dungeon entry ends a hero turn");
        assert!(e.task.plan.next().is_some(), "{:?}", e.task.action);
    }
}

// ---- walk ---------------------------------------------------------------

#[test]
fn walk_table() {
    type Case = (
        &'static str,
        fn() -> DungeonInput,
        // (kind, target, rank, regular marker, percent of the top entry)
        (&'static str, &'static str, i64, bool, u32),
    );
    let cases: [Case; 3] = [
        (
            "nearest unexplored hallway, healthy party, clear tile: auto-tier marker",
            input,
            ("walk", "coAB", 1, true, 100),
        ),
        (
            "party health unread: the marker is withheld, the walk stays",
            || DungeonInput {
                party: None,
                ..input()
            },
            ("walk", "coAB", 1, false, 100),
        ),
        (
            "props unread: the marker is withheld",
            || DungeonInput {
                props: None,
                ..input()
            },
            ("walk", "coAB", 1, false, 100),
        ),
    ];
    for (name, make, (kind, target, rank, regular, pct)) in cases {
        let o = run(&world(), &make()).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_invariants(&o);
        let top = &o.entries[0];
        assert_eq!(top.task.action.kind, kind, "{name}");
        assert_eq!(top.target.as_deref(), Some(target), "{name}");
        assert_eq!(int_of(&top.task.action, "rank"), rank, "{name}");
        assert_eq!(
            top.task.action.params.contains_key("room"),
            regular,
            "{name}"
        );
        assert_eq!(top.percent, pct, "{name}");
        assert_eq!(top.reason, Reason::ExploreNearest, "{name}");
        assert_eq!(o.verdict, Verdict::Continue, "{name}");
        // Only a walk that carries the auto-tier marker skips the confirm.
        assert_eq!(top.needs_confirm, !regular, "{name}");
    }
}

#[test]
fn equal_routes_split_the_probability_evenly() {
    let mut i = input();
    i.map = Some(tie_map());
    let o = run(&world(), &i).unwrap();
    assert_invariants(&o);
    let walks: Vec<_> = o
        .entries
        .iter()
        .filter(|e| e.task.action.kind == "walk")
        .collect();
    assert_eq!(walks.len(), 2);
    assert!(walks.iter().all(|e| e.percent == 50), "{walks:?}");
    let mut names: Vec<_> = walks.iter().filter_map(|e| e.target.clone()).collect();
    names.sort();
    assert_eq!(names, ["coAB", "coAD"]);
}

#[test]
fn a_longer_route_is_listed_with_a_lower_share() {
    // B is unexplored; A-hAB-B (6) beats A-hAC-C-hCB-B (12).
    use AreaKind::{Hallway as H, Room as R};
    let mut i = input();
    i.map = Some(DungeonMap {
        areas: vec![
            area(A, "rooA", R, 3, &[2, 4]),
            area(2, "coAB", H, 3, &[A, 3]),
            area(3, "rooB", R, 1, &[2, 6]),
            area(4, "coAC", H, 3, &[A, 5]),
            area(5, "rooC", R, 3, &[4, 6]),
            area(6, "coCB", H, 3, &[5, 3]),
        ],
        entrance: Some(A),
        final_room: FinalRoom::NoBossRoom,
    });
    let o = run(&world(), &i).unwrap();
    assert_invariants(&o);
    assert_eq!(o.entries[0].target.as_deref(), Some("coAB"));
    assert_eq!(o.entries[0].percent, 100);
    let second = &o.entries[1];
    assert_eq!(second.target.as_deref(), Some("coAC"));
    assert_eq!(second.percent, 0);
    assert_eq!(int_of(&second.task.action, "rank"), 2);
}

#[test]
fn walk_refusals_name_themselves() {
    let none_left = {
        let mut i = input();
        i.map = Some({
            let mut m = tree_map();
            for a in &mut m.areas {
                a.knowledge = Some(3);
            }
            m
        });
        i
    };
    let no_tiles = {
        let mut i = input();
        i.map.as_mut().unwrap().areas[1].tiles = None;
        i
    };
    type Case = (&'static str, DungeonInput, WorldView, Unresolved);
    let mut no_torch = world();
    no_torch.torch = None;
    let mut no_raid = world();
    no_raid.raid_active = Some(false);
    let mut no_data = world();
    no_data.data_loaded = Some(Default::default());
    let cases: Vec<Case> = vec![
        (
            "battle running",
            DungeonInput {
                in_battle: Some(true),
                ..input()
            },
            world(),
            Unresolved::WrongPhase("a battle is running: the combat Brain decides"),
        ),
        (
            "battle unread",
            DungeonInput {
                in_battle: None,
                ..input()
            },
            world(),
            Unresolved::MissingInput("in_battle"),
        ),
        (
            "quest type unread",
            DungeonInput {
                quest_type: None,
                ..input()
            },
            world(),
            Unresolved::MissingInput("quest_type"),
        ),
        (
            "map unread",
            DungeonInput {
                map: None,
                ..input()
            },
            world(),
            Unresolved::MissingInput("map"),
        ),
        (
            "position unread",
            DungeonInput {
                here: None,
                ..input()
            },
            world(),
            Unresolved::MissingInput("here"),
        ),
        (
            "position names no area",
            DungeonInput {
                here: Some(Position {
                    area: 99,
                    tile: None,
                }),
                ..input()
            },
            world(),
            Unresolved::MissingInput("here_in_map"),
        ),
        (
            "tile count unread",
            no_tiles,
            world(),
            Unresolved::MissingInput("area_tiles"),
        ),
        (
            "everything explored",
            none_left,
            world(),
            Unresolved::Pending("no unexplored visible area to walk to"),
        ),
        (
            "torch unread",
            input(),
            no_torch,
            Unresolved::MissingInput("torch"),
        ),
        (
            "no raid",
            input(),
            no_raid,
            Unresolved::WrongPhase("no raid under way"),
        ),
        (
            "data not loaded",
            input(),
            no_data,
            Unresolved::MissingData(OocDomain::Dungeons),
        ),
    ];
    for (name, i, w, want) in cases {
        assert_eq!(run(&w, &i).unwrap_err(), want, "{name}");
    }
    // Knowledge numbers unmapped (M3): walking is refused by default.
    let m = Dungeon::new(input(), DungeonConfig::default());
    let legal = [walk_action(1, true)];
    assert_eq!(
        m.rank_labelled(&world(), &legal).unwrap_err(),
        Unresolved::Unsupported("area knowledge numbers not mapped (M3)")
    );
    // No module input at all.
    assert_eq!(
        Dungeon::default().rank(&world(), &[]).unwrap_err(),
        Unresolved::MissingInput("dungeon_input")
    );
}

// ---- boss door ----------------------------------------------------------

#[test]
fn enter_boss_table() {
    let at_door = |stress: u16| {
        let mut i = input();
        i.map = Some(boss_map());
        i.quest_type = Some("kill_monster".into());
        i.here = Some(Position {
            area: 4,
            tile: Some(2),
        });
        i.party = Some(vec![hero("1", 40, stress), hero("2", 40, stress)]);
        i
    };
    // Fit party next to the boss room: only the boss door, always confirm.
    let o = run(&world(), &at_door(10)).unwrap();
    assert_invariants(&o);
    assert_eq!(o.entries.len(), 1);
    let e = &o.entries[0];
    assert_eq!(e.task.action, enter_boss_action());
    assert_eq!(e.target.as_deref(), Some("rooF"));
    assert_eq!(e.reason, Reason::BossReady);
    assert!(e.needs_confirm, "enter_boss is irreversible");
    assert_eq!(e.percent, 100);
    // Tired party: no boss door; camp (firewood in the pack) is offered.
    let mut tired = at_door(70);
    tired
        .inventory
        .as_mut()
        .unwrap()
        .push(stack(2, "firewood", 1));
    let o = run(&world(), &tired).unwrap();
    assert!(find(&o, ActionKind::EnterBoss).is_none());
    assert!(skipped_has(
        &o,
        "enter_boss",
        Unresolved::Pending("party not ready for the boss")
    ));
    assert_eq!(o.verdict, Verdict::Camp);
    // Health unread: the boss door is refused by name.
    let mut blind = at_door(10);
    blind.party = None;
    assert_eq!(
        run(&world(), &blind).unwrap_err(),
        Unresolved::MissingInput("party")
    );
    // Away from the door the walk heads for the boss room, never into it.
    let mut far = at_door(10);
    far.here = Some(Position {
        area: 3,
        tile: Some(0),
    });
    let o = run(&world(), &far).unwrap();
    let top = &o.entries[0];
    assert_eq!(top.task.action.kind, "walk");
    assert_eq!(top.target.as_deref(), Some("coBF"));
    assert_eq!(top.reason, Reason::GoToBoss);
}

// ---- curio ----------------------------------------------------------------

#[test]
fn curio_table() {
    let with_curio = |rule: Option<CurioRule>, inv: Vec<Stack>| {
        let mut i = input();
        i.props = Some(HereProps {
            curio: Some(Prop::Present("ornate_chest".into())),
            ..absent()
        });
        i.inventory = Some(inv);
        i.curios = Some(match rule {
            Some(r) => BTreeMap::from([("ornate_chest".to_string(), r)]),
            None => BTreeMap::new(),
        });
        i
    };
    let pack = |extra: &[(u8, &str)]| {
        let mut v = vec![stack(0, "torch", 3)];
        v.extend(extra.iter().map(|(s, id)| stack(*s, id, 1)));
        v
    };
    // (name, input, expected top: (with, slot) and reason)
    let o = run(
        &world(),
        &with_curio(
            Some(curio_rule(0.5, Some("skeleton_key"), 0.05, 0.6)),
            pack(&[(2, "skeleton_key")]),
        ),
    )
    .unwrap();
    assert_invariants(&o);
    let top = &o.entries[0];
    assert_eq!(top.task.action, interact_action("curio", Some(2)));
    assert_eq!(top.target.as_deref(), Some("ornate_chest"));
    assert_eq!(top.reason, Reason::CurioWithItem);
    assert!(top.needs_confirm, "interact is irreversible");
    assert!(skipped_has(
        &o,
        "curio:ornate_chest/hand",
        Unresolved::Unsupported("curio too risky by hand")
    ));
    // The walk is pending: it must not outrank the curio.
    assert!(top.percent > 50, "{}", top.percent);

    // Acceptable by-hand risk, no matching item: by hand.
    let o = run(
        &world(),
        &with_curio(
            Some(curio_rule(0.1, Some("skeleton_key"), 0.05, 0.6)),
            pack(&[]),
        ),
    )
    .unwrap();
    assert_eq!(o.entries[0].task.action, interact_action("curio", None));
    assert_eq!(o.entries[0].reason, Reason::CurioByHand);

    // Risky by hand and no item: hazard-aware, no curio candidate, the
    // walk continues.
    let o = run(
        &world(),
        &with_curio(
            Some(curio_rule(0.5, Some("skeleton_key"), 0.05, 0.6)),
            pack(&[]),
        ),
    )
    .unwrap();
    assert!(find(&o, ActionKind::Interact).is_none());
    assert_eq!(o.entries[0].task.action.kind, "walk");
    assert!(skipped_has(
        &o,
        "curio:ornate_chest/hand",
        Unresolved::Unsupported("curio too risky by hand")
    ));

    // Table row missing / loot hint unread / risk unread / unresolved id.
    let o = run(&world(), &with_curio(None, pack(&[]))).unwrap();
    assert!(skipped_has(
        &o,
        "curio:ornate_chest",
        Unresolved::MissingData(OocDomain::Curios)
    ));
    let mut no_loot = curio_rule(0.1, None, 0.1, 0.5);
    no_loot.loot_hint = None;
    let o = run(&world(), &with_curio(Some(no_loot), pack(&[]))).unwrap();
    assert!(skipped_has(
        &o,
        "curio:ornate_chest",
        Unresolved::MissingInput("curio_loot_hint")
    ));
    let mut no_risk = curio_rule(0.1, None, 0.1, 0.5);
    no_risk.p_negative_by_hand = None;
    let o = run(&world(), &with_curio(Some(no_risk), pack(&[]))).unwrap();
    assert!(skipped_has(
        &o,
        "curio:ornate_chest/hand",
        Unresolved::MissingInput("curio_p_negative")
    ));
    let mut unknown = with_curio(None, pack(&[]));
    unknown.props = Some(HereProps {
        curio: Some(Prop::Unidentified),
        ..absent()
    });
    let o = run(&world(), &unknown).unwrap();
    assert!(skipped_has(
        &o,
        "curio",
        Unresolved::Unsupported("curio id not resolved from its name hash")
    ));
    // Curio read as unread: skipped by name.
    let mut unread = with_curio(None, pack(&[]));
    unread.props = Some(HereProps {
        curio: None,
        ..absent()
    });
    let o = run(&world(), &unread).unwrap();
    assert!(skipped_has(
        &o,
        "curio",
        Unresolved::MissingInput("here_curio")
    ));
}

// ---- trap -----------------------------------------------------------------

#[test]
fn trap_table() {
    let with_trap = |p: Option<f64>| {
        let mut i = input();
        i.props = Some(HereProps {
            trap: Some(Prop::Present("spike_trap".into())),
            ..absent()
        });
        i.traps = Some(BTreeMap::from([(
            "spike_trap".to_string(),
            TrapRule { p_disarm: p },
        )]));
        i
    };
    let o = run(&world(), &with_trap(Some(0.8))).unwrap();
    assert_invariants(&o);
    let top = &o.entries[0];
    assert_eq!(top.task.action, interact_action("trap", None));
    assert_eq!(top.target.as_deref(), Some("spike_trap"));
    assert_eq!(top.reason, Reason::TrapDisarm);
    assert!(top.needs_confirm);
    let o = run(&world(), &with_trap(None)).unwrap();
    assert!(skipped_has(
        &o,
        "trap:spike_trap",
        Unresolved::MissingInput("trap_p_disarm")
    ));
    let mut no_table = with_trap(Some(0.5));
    no_table.traps = None;
    let o = run(&world(), &no_table).unwrap();
    assert!(skipped_has(
        &o,
        "trap:spike_trap",
        Unresolved::MissingData(OocDomain::Traps)
    ));
}

// ---- obstacle ---------------------------------------------------------------

#[test]
fn obstacle_table() {
    let with_obstacle = |shovel: bool, hand: Option<f64>| {
        let mut i = input();
        i.props = Some(HereProps {
            obstacle: Some(Prop::Present("rubble".into())),
            ..absent()
        });
        let mut inv = vec![stack(0, "torch", 3)];
        if shovel {
            inv.push(stack(3, "shovel", 1));
        }
        i.inventory = Some(inv);
        (i, hand)
    };
    let run_with = |shovel: bool, hand: Option<f64>| {
        let (i, hand) = with_obstacle(shovel, hand);
        let mut c = cfg();
        c.rules.obstacle_hand_risk = hand;
        let m = Dungeon::new(i, c);
        let w = world();
        let legal = m.candidate_actions(&w).unwrap();
        m.rank_labelled(&w, &legal)
    };
    // Shovel only: clear with the shovel (slot 3).
    let o = run_with(true, None).unwrap();
    assert_invariants(&o);
    assert_eq!(
        o.entries[0].task.action,
        interact_action("obstacle", Some(3))
    );
    assert_eq!(o.entries[0].reason, Reason::ObstacleShovel);
    assert!(skipped_has(
        &o,
        "obstacle:rubble/hand",
        Unresolved::Pending("a shovel is owned: use it")
    ));
    // Hand only.
    let o = run_with(false, Some(0.2)).unwrap();
    assert_eq!(o.entries[0].task.action, interact_action("obstacle", None));
    assert_eq!(o.entries[0].reason, Reason::ObstacleByHand);
    // Both: research rule 11, the shovel is used; by hand is not offered.
    let o = run_with(true, Some(0.2)).unwrap();
    assert_eq!(o.entries[0].reason, Reason::ObstacleShovel);
    assert!(o.entries.iter().all(|e| e.reason != Reason::ObstacleByHand));
    assert!(skipped_has(
        &o,
        "obstacle:rubble/hand",
        Unresolved::Pending("a shovel is owned: use it")
    ));
    // Neither is possible: walking on is what is left, the skip is named.
    let o = run_with(false, None).unwrap();
    assert!(find(&o, ActionKind::Interact).is_none());
    assert!(skipped_has(
        &o,
        "obstacle:rubble/hand",
        Unresolved::MissingInput("obstacle_hand_risk")
    ));
}

// ---- items ------------------------------------------------------------------

#[test]
fn use_item_table() {
    let low = |torch: u8, inv: Option<Vec<Stack>>| {
        let mut w = world();
        w.torch = Some(torch);
        let mut i = input();
        i.inventory = inv;
        (w, i)
    };
    // Low light with a torch in the pack: use it; the hero turn does not
    // end, and the entry says so.
    let (w, i) = low(30, Some(vec![stack(4, "torch", 2)]));
    let o = run(&w, &i).unwrap();
    assert_invariants(&o);
    let e = find(&o, ActionKind::UseItem).expect("torch entry");
    assert_eq!(e.task.action, Action::use_item("torch", 4));
    assert_eq!(e.target.as_deref(), Some("torch"));
    assert_eq!(e.reason, Reason::TorchLow);
    assert!(!e.ends_turn);
    assert_eq!(o.entries[0].task.action, e.task.action);
    // The walk waits for the fix (it has a light penalty), it is not removed.
    assert!(find(&o, ActionKind::Walk).is_some());
    // Bright enough: no torch candidate.
    let (w, i) = low(80, Some(vec![stack(4, "torch", 2)]));
    assert!(find(&run(&w, &i).unwrap(), ActionKind::UseItem).is_none());
    // Would be partly wasted (torch + 25 > 100).
    let mut c = cfg();
    c.rules.torch_use_at_or_below = 90;
    let (w, i) = low(80, Some(vec![stack(4, "torch", 2)]));
    let m = Dungeon::new(i, c);
    let legal = m.candidate_actions(&w).unwrap();
    let o = m.rank_labelled(&w, &legal).unwrap();
    assert!(find(&o, ActionKind::UseItem).is_none());
    assert!(skipped_has(
        &o,
        "torch",
        Unresolved::Pending("a torch would be partly wasted")
    ));
    // No torch in the pack, inventory unread: named.
    let (w, i) = low(30, Some(vec![stack(1, "food", 8)]));
    let o = run(&w, &i).unwrap();
    assert!(skipped_has(
        &o,
        "torch",
        Unresolved::Pending("no torch in the pack")
    ));
    let (w, i) = low(30, None);
    let o = run(&w, &i).unwrap();
    assert!(skipped_has(
        &o,
        "torch",
        Unresolved::MissingInput("inventory")
    ));
}

#[test]
fn item_use_does_not_end_the_hero_turn() {
    // The module's constant is the dd-sim default (user-stated, E-ITEM).
    assert_eq!(
        ITEM_USE_ENDS_TURN,
        dd_sim::rules::SimRules::default().item_ends_turn
    );
    const { assert!(!ITEM_USE_ENDS_TURN) };
    // After a `use_item` the same decision point decides again: the next
    // observation (torch now 55 > 50) simply has no torch entry and keeps
    // walking; nothing in the output pauses or passes a turn.
    let mut w = world();
    w.torch = Some(55);
    let o = run(&w, &input()).unwrap();
    assert!(
        o.entries
            .iter()
            .all(|e| !matches!(e.task.action.typed_kind(), Some(ActionKind::Pass)))
    );
    assert!(find(&o, ActionKind::Walk).is_some());
}

// ---- camp and retreat ---------------------------------------------------------

pub(crate) fn tired(stress: u16, hp: u32) -> DungeonInput {
    let mut i = input();
    // Not in the entrance room (A), with firewood.
    i.here = Some(Position {
        area: B,
        tile: Some(0),
    });
    i.party = Some(vec![hero("1", hp, stress), hero("2", hp, stress)]);
    i.inventory.as_mut().unwrap().push(stack(2, "firewood", 1));
    i
}

#[test]
fn camp_table() {
    // Need 0.8 from stress, not severe: camp is the verdict.
    let o = run(&world(), &tired(80, 40)).unwrap();
    assert_invariants(&o);
    let top = &o.entries[0];
    assert_eq!(top.task.action, crate::camp::camp_action());
    assert_eq!(top.reason, Reason::CampRest);
    assert_eq!(o.verdict, Verdict::Camp);
    assert!(o.need.is_some_and(|n| (n - 0.8).abs() < 1e-9));
    // Rested party: no camp.
    let o = run(&world(), &tired(10, 40)).unwrap();
    assert!(find(&o, ActionKind::Camp).is_none());
    assert!(skipped_has(
        &o,
        "camp",
        Unresolved::Pending("no need to camp")
    ));
    // Entrance room: refused by the camp module's gate.
    let mut at_entrance = tired(80, 40);
    at_entrance.here = Some(Position {
        area: A,
        tile: Some(0),
    });
    let o = run(&world(), &at_entrance).unwrap();
    assert!(skipped_has(
        &o,
        "camp",
        Unresolved::WrongPhase("no camp in the entrance room")
    ));
    // No firewood: refused.
    let mut none = tired(80, 40);
    none.inventory.as_mut().unwrap().pop();
    let o = run(&world(), &none).unwrap();
    assert!(skipped_has(
        &o,
        "camp",
        Unresolved::WrongPhase("no firewood")
    ));
    // Inventory unread: named.
    let mut blind = tired(80, 40);
    blind.inventory = None;
    let o = run(&world(), &blind).unwrap();
    assert!(skipped_has(
        &o,
        "camp",
        Unresolved::MissingInput("inventory")
    ));
    // The caller's legal list wins: a list without `camp` drops it.
    let m = module(tired(80, 40));
    let legal: Vec<Action> = m
        .candidate_actions(&world())
        .unwrap()
        .into_iter()
        .filter(|a| a.kind != "camp")
        .collect();
    let o = m.rank_labelled(&world(), &legal).unwrap();
    assert!(find(&o, ActionKind::Camp).is_none());
}

#[test]
fn retreat_table() {
    // (name, input, world tweak, expected reason)
    type Case = (
        &'static str,
        DungeonInput,
        Option<fn(&mut WorldView)>,
        Reason,
    );
    let cases: Vec<Case> = vec![
        (
            "stress at the threshold",
            {
                let mut i = input();
                i.party = Some(vec![hero("1", 40, 95), hero("2", 40, 10)]);
                i
            },
            None,
            Reason::RetreatStress,
        ),
        (
            "a hero near death",
            {
                let mut i = input();
                i.party = Some(vec![hero("1", 5, 10), hero("2", 40, 10)]);
                i
            },
            None,
            Reason::RetreatHp,
        ),
        (
            "dark and no torch",
            {
                let mut i = input();
                i.inventory = Some(vec![stack(1, "food", 8)]);
                i
            },
            Some(|w: &mut WorldView| w.torch = Some(0)),
            Reason::RetreatLight,
        ),
        (
            "no food",
            input(),
            Some(|w: &mut WorldView| w.food = Some(0)),
            Reason::RetreatFood,
        ),
    ];
    for (name, i, tweak, reason) in cases {
        let mut w = world();
        if let Some(t) = tweak {
            t(&mut w);
        }
        let o = run(&w, &i).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_invariants(&o);
        let top = &o.entries[0];
        assert_eq!(top.task.action, abandon_action(), "{name}");
        assert_eq!(top.reason, reason, "{name}");
        assert!(top.needs_confirm, "{name}: abandon always confirms");
        assert_eq!(o.verdict, Verdict::Retreat, "{name}");
        assert_eq!(top.target, None);
    }
    // Retreat not allowed here (final dungeon, locked mode) or unknown:
    // never offered, the reason is named.
    let mut stressed = input();
    stressed.party = Some(vec![hero("1", 40, 95), hero("2", 40, 10)]);
    for (allowed, want) in [
        (
            Some(false),
            Unresolved::WrongPhase("retreat not allowed in this expedition"),
        ),
        (None, Unresolved::MissingInput("retreat_allowed")),
    ] {
        let mut i = stressed.clone();
        i.retreat_allowed = allowed;
        let o = run(&world(), &i).unwrap();
        assert!(find(&o, ActionKind::Abandon).is_none());
        assert!(skipped_has(&o, "abandon", want));
        assert_ne!(o.verdict, Verdict::Retreat);
    }
    // Health unread: neither camp nor abandon, both named.
    let mut blind = input();
    blind.party = Some(vec![DungeonHero {
        id: "1".into(),
        hp: Some(10),
        max_hp: None,
        stress: Some(0),
    }]);
    let o = run(&world(), &blind).unwrap();
    assert_eq!(o.need, None);
    assert!(skipped_has(
        &o,
        "camp",
        Unresolved::MissingInput("hero_max_hp")
    ));
    assert!(skipped_has(
        &o,
        "abandon",
        Unresolved::MissingInput("hero_max_hp")
    ));
    // ...but the light and food triggers need no health: a retreat is still
    // decided while the party's max HP is unread.
    let mut w = world();
    w.food = Some(0);
    let o = run(&w, &blind).unwrap();
    assert_eq!(o.need, None);
    assert_eq!(o.entries[0].task.action, abandon_action());
    assert_eq!(o.entries[0].reason, Reason::RetreatFood);
}

// ---- loot window ----------------------------------------------------------------

#[test]
fn loot_table() {
    let item = |slot: u8, id: &str, v: Option<f64>| LootItem {
        slot,
        id: id.into(),
        value: v,
    };
    let legal_all = |n: u8| -> Vec<Action> {
        let mut v = vec![take_all_action()];
        v.extend((0..n).map(take_item_action));
        v
    };
    // Everything fits: take all, one confirm-flagged entry.
    let fits = LootInput {
        items: Some(vec![
            item(0, "gold", Some(100.0)),
            item(1, "ruby", Some(1250.0)),
        ]),
        free_slots: Some(4),
    };
    let o = decide_loot(&fits, &legal_all(2)).unwrap();
    assert_eq!(o.entries.len(), 1);
    assert_eq!(o.entries[0].task.action, take_all_action());
    assert_eq!(o.entries[0].percent, 100);
    assert_eq!(o.entries[0].reason, Reason::LootAllFits);
    assert!(o.entries[0].needs_confirm);
    // Short of room: the best item first, the rest stay at 0.
    let short = LootInput {
        free_slots: Some(1),
        ..fits.clone()
    };
    let o = decide_loot(&short, &legal_all(2)).unwrap();
    assert_eq!(o.entries[0].task.action, take_item_action(1));
    assert_eq!(o.entries[0].target.as_deref(), Some("ruby"));
    assert_eq!(o.entries[0].percent, 100);
    assert_eq!(o.entries[1].percent, 0);
    assert_eq!(o.decision.total_percent(), 100);
    // Equal values share.
    let tie = LootInput {
        items: Some(vec![item(0, "a", Some(5.0)), item(1, "b", Some(5.0))]),
        free_slots: Some(1),
    };
    let o = decide_loot(&tie, &legal_all(2)).unwrap();
    assert_eq!(
        o.entries.iter().map(|e| e.percent).collect::<Vec<_>>(),
        [50, 50]
    );
    // Refusals.
    let na = |input: LootInput, want: Unresolved| {
        assert_eq!(decide_loot(&input, &legal_all(2)).unwrap_err(), want);
    };
    na(LootInput::default(), Unresolved::MissingInput("loot_items"));
    na(
        LootInput {
            items: fits.items.clone(),
            free_slots: None,
        },
        Unresolved::MissingInput("free_slots"),
    );
    na(
        LootInput {
            items: Some(vec![item(0, "gold", None), item(1, "ruby", Some(1.0))]),
            free_slots: Some(1),
        },
        Unresolved::MissingInput("loot_value"),
    );
    na(
        LootInput {
            items: Some(vec![]),
            free_slots: Some(1),
        },
        Unresolved::Pending("the loot window is empty"),
    );
    // Legality: a list without the action leaves nothing.
    assert_eq!(
        decide_loot(&fits, &[]).unwrap_err(),
        Unresolved::NoLegalAction
    );
    // Through the router: the same decision, clicks on the popup screen.
    let d = dispatch_loot(&fits, &legal_all(2)).unwrap();
    assert_eq!(d.entries()[0].task.action, take_all_action());
    assert_eq!(d.entries()[0].task.plan.steps[0].requires_screen, "popup");
    assert_eq!(
        dispatch_loot(&fits, &[]).unwrap_err(),
        Unresolved::NoLegalAction
    );
}

// ---- the router, legality, labels ------------------------------------------------

#[test]
fn dungeon_goes_through_the_router_and_enforce_legal() {
    let m = module(input());
    let w = world();
    let legal = m.candidate_actions(&w).unwrap();
    let refs: [&dyn PlanModule; 1] = [&m];
    let d = dispatch(Some(Screen::DungeonExplore), &refs, &w, &legal).unwrap();
    assert_eq!(d.total_percent(), 100);
    assert!(
        d.entries()
            .iter()
            .all(|e| e.task.module == ModuleId::Dungeon)
    );
    // A legal list that lacks every candidate leaves nothing: no bypass.
    let other = vec![Action::new("walk").with("rank", 7)];
    assert_eq!(
        dispatch(Some(Screen::DungeonExplore), &refs, &w, &other).unwrap_err(),
        Unresolved::NoLegalAction
    );
    // Not routed on other screens.
    assert!(matches!(
        dispatch(Some(Screen::Camp), &refs, &w, &legal),
        Err(Unresolved::Unsupported(_))
    ));
}

#[test]
fn nothing_outside_the_legal_list_is_ever_returned() {
    let m = module(tired(80, 40));
    let w = world();
    let all = m.candidate_actions(&w).unwrap();
    // Every subset that keeps at least one candidate returns only members.
    for skip_i in 0..all.len() {
        let legal: Vec<Action> = all
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != skip_i)
            .map(|(_, a)| a.clone())
            .collect();
        if legal.is_empty() {
            continue;
        }
        let o = m.rank_labelled(&w, &legal).unwrap();
        assert_invariants(&o);
        for e in &o.entries {
            assert!(legal.contains(&e.task.action));
        }
    }
}

#[test]
fn every_reason_has_a_unique_key_and_text() {
    let mut keys = BTreeSet::new();
    let mut texts = BTreeSet::new();
    for r in Reason::ALL {
        let (k, t) = r.message();
        assert!(k.starts_with("plan-dungeon-reason-"), "{k}");
        assert!(!t.is_empty());
        assert!(keys.insert(k), "dup key {k}");
        assert!(texts.insert(t), "dup text {t}");
    }
    assert_eq!(Reason::ALL.len(), 16);
}

#[test]
fn every_emitted_kind_is_owned_by_the_dungeon_module() {
    let owned = crate::router::allowed_kinds(ModuleId::Dungeon);
    for a in [
        walk_action(1, true),
        enter_boss_action(),
        interact_action("curio", Some(0)),
        interact_action("trap", None),
        interact_action("obstacle", None),
        Action::use_item("torch", 0),
        crate::camp::camp_action(),
        abandon_action(),
        take_all_action(),
        take_item_action(0),
    ] {
        assert!(
            a.typed_kind().is_some_and(|k| owned.contains(&k)),
            "{}",
            a.kind
        );
    }
}

#[test]
fn placeholder_weights_are_positive_ranges() {
    let w = DungeonWeights::placeholder();
    for r in w.ranges {
        assert!(r.lo > 0.0 && r.hi >= r.lo);
    }
    let draw = w.draw(&mut Pcg32::new(1, 2));
    for (x, s) in draw.iter().zip(SIGNS) {
        assert_eq!(x.signum(), s);
    }
}

// ---- review fixes: route cost, boss-room marker, unread stacks, legality ---------

fn set_tiles(m: &mut DungeonMap, id: i32, tiles: u32) {
    m.areas.iter_mut().find(|a| a.id == id).unwrap().tiles = Some(tiles);
}

fn has_marker(e: &DungeonEntry) -> bool {
    e.task.action.params.contains_key("room")
}

fn walks(o: &DungeonOutput) -> Vec<&DungeonEntry> {
    o.entries
        .iter()
        .filter(|e| e.task.action.kind == "walk")
        .collect()
}

/// rooA - coH1 (5 tiles) - rooT, and rooA - coH2 (2) - rooX (1) - coH3 (3) -
/// rooT. rooT is seen, everything else explored. True costs from rooA:
/// 5 + 1 = 6 via coH1, 2 + 1 + 3 + 1 = 7 via coH2.
fn two_routes() -> DungeonMap {
    use AreaKind::{Hallway as H, Room as R};
    let mut m = DungeonMap {
        areas: vec![
            area(1, "rooA", R, 3, &[2, 4]),
            area(2, "coH1", H, 3, &[1, 6]),
            area(4, "coH2", H, 3, &[1, 5]),
            area(5, "rooX", R, 3, &[4, 7]),
            area(7, "coH3", H, 3, &[5, 6]),
            area(6, "rooT", R, 1, &[2, 7]),
        ],
        entrance: Some(1),
        final_room: FinalRoom::NoBossRoom,
    };
    for (id, t) in [(2, 5), (4, 2), (5, 1), (7, 3), (6, 1)] {
        set_tiles(&mut m, id, t);
    }
    m
}

#[test]
fn the_route_cost_counts_the_first_hallway_once() {
    let mut i = input();
    i.map = Some(two_routes());
    let o = run(&world(), &i).unwrap();
    assert_invariants(&o);
    let w = walks(&o);
    assert_eq!(w.len(), 2);
    assert_eq!(w[0].target.as_deref(), Some("coH1"), "6 tiles beats 7");
    assert_eq!(w[0].percent, 100);
    assert_eq!(int_of(&w[0].task.action, "rank"), 1);
    assert_eq!(w[1].target.as_deref(), Some("coH2"));
    assert_eq!(w[1].percent, 0);
    // Make the first hallway longer: now 8 vs 7 and the other one wins.
    let mut m = two_routes();
    set_tiles(&mut m, 2, 7);
    i.map = Some(m);
    let o = run(&world(), &i).unwrap();
    assert_eq!(walks(&o)[0].target.as_deref(), Some("coH2"));
    // Equal true costs tie (7 and 7): the two share the 100.
    let mut m = two_routes();
    set_tiles(&mut m, 2, 6);
    i.map = Some(m);
    let o = run(&world(), &i).unwrap();
    let w = walks(&o);
    assert_eq!(w[0].percent, 50, "{w:?}");
    assert_eq!(w[1].percent, 50);
}

/// rooA - coAH - rooH (here) - rooF (boss, seen), and rooH - coHT - rooT
/// (seen). The boss room is next to the party.
fn boss_beside() -> DungeonMap {
    use AreaKind::{Hallway as H, Room as R};
    DungeonMap {
        areas: vec![
            area(1, "rooA", R, 3, &[2]),
            area(2, "coAH", H, 3, &[1, 3]),
            area(3, "rooH", R, 3, &[2, 4, 6]),
            area(4, "rooF", R, 1, &[3]),
            area(6, "coHT", H, 3, &[3, 7]),
            area(7, "rooT", R, 1, &[6]),
        ],
        entrance: Some(1),
        final_room: FinalRoom::Room(4),
    }
}

fn at(area: i32, quest: &str, m: DungeonMap) -> DungeonInput {
    let mut i = input();
    i.quest_type = Some(quest.into());
    i.map = Some(m);
    i.here = Some(Position {
        area,
        tile: Some(0),
    });
    i
}

#[test]
fn the_regular_marker_is_withheld_next_to_the_boss_room() {
    // Control: two rooms away from the boss room the marker is on.
    let o = run(&world(), &at(6, "explore", boss_beside())).unwrap();
    let w = walks(&o);
    assert_eq!(w[0].target.as_deref(), Some("rooT"));
    assert!(
        has_marker(w[0]),
        "control: marker present away from the boss"
    );
    assert!(!w[0].needs_confirm);
    // In the room beside the boss room the walk away has no marker (it
    // asks). Deleting `!near_final` makes this fail.
    let o = run(&world(), &at(3, "explore", boss_beside())).unwrap();
    let w = walks(&o);
    assert_eq!(w.len(), 1, "{o:?}");
    assert_eq!(w[0].target.as_deref(), Some("coHT"));
    assert!(!has_marker(w[0]));
    assert!(w[0].needs_confirm);
    // Standing in the boss room itself: also no marker.
    let o = run(&world(), &at(4, "explore", boss_beside())).unwrap();
    assert!(walks(&o).iter().all(|e| !has_marker(e)), "{o:?}");
}

#[test]
fn a_walk_never_targets_the_boss_room_for_any_quest() {
    for quest in ["explore", "gather", "kill_monster", "", "teleport"] {
        // Beside the boss room, and the rest of the map explored but rooT.
        let o = run(&world(), &at(3, quest, boss_beside()))
            .unwrap_or_else(|e| panic!("{quest}: {e:?}"));
        for e in walks(&o) {
            assert_ne!(e.target.as_deref(), Some("rooF"), "{quest}");
        }
        // Only `enter_boss` may enter it, and only for a kill quest.
        assert_eq!(
            find(&o, ActionKind::EnterBoss).is_some(),
            quest == "kill_monster",
            "{quest}"
        );
    }
    // Only the boss room is left to see: nothing to walk to, not a walk into
    // it.
    let mut m = boss_beside();
    for a in &mut m.areas {
        if a.id == 7 {
            a.knowledge = Some(3);
        }
    }
    let err = run(&world(), &at(3, "explore", m)).unwrap_err();
    assert_eq!(
        err,
        Unresolved::Pending("no unexplored visible area to walk to")
    );
    // The route never passes through the boss room.
    use AreaKind::{Hallway as H, Room as R};
    let mut m = DungeonMap {
        areas: vec![
            area(1, "rooA", R, 3, &[2, 4]),
            area(2, "coAF", H, 3, &[1, 3]),
            area(3, "rooF", R, 1, &[2, 5]),
            area(4, "coAG", H, 3, &[1, 6]),
            area(5, "coFT", H, 3, &[3, 7]),
            area(6, "rooG", R, 3, &[4, 8]),
            area(8, "coGT", H, 3, &[6, 7]),
            area(7, "rooT", R, 1, &[5, 8]),
        ],
        entrance: Some(1),
        final_room: FinalRoom::Room(3),
    };
    set_tiles(&mut m, 2, 1);
    set_tiles(&mut m, 5, 1);
    let o = run(&world(), &at(1, "explore", m)).unwrap();
    let w = walks(&o);
    assert_eq!(w.len(), 1, "{w:?}");
    assert_eq!(w[0].target.as_deref(), Some("coAG"));
}

#[test]
fn an_unread_boss_room_withholds_the_marker() {
    // kill_monster, the boss room unread, the party beside it: no marker.
    for quest in ["kill_monster", "explore"] {
        let mut m = boss_beside();
        m.final_room = FinalRoom::Unread;
        let o = run(&world(), &at(3, quest, m)).unwrap();
        let w = walks(&o);
        assert!(!w.is_empty(), "{quest}");
        for e in w {
            assert!(!has_marker(e), "{quest}: {e:?}");
            assert!(e.needs_confirm, "{quest}");
        }
        assert!(find(&o, ActionKind::EnterBoss).is_none(), "{quest}");
    }
    // A boss quest whose map names no boss room is inconsistent: no marker.
    let mut m = boss_beside();
    m.final_room = FinalRoom::NoBossRoom;
    let o = run(&world(), &at(6, "kill_monster", m)).unwrap();
    assert!(walks(&o).iter().all(|e| !has_marker(e)));
    // A boss room id that is not on the map: no marker either.
    let mut m = boss_beside();
    m.final_room = FinalRoom::Room(99);
    let o = run(&world(), &at(6, "explore", m)).unwrap();
    assert!(walks(&o).iter().all(|e| !has_marker(e)));
    // Read and absent for an explore quest: the control carries it.
    let mut m = boss_beside();
    m.final_room = FinalRoom::NoBossRoom;
    let o = run(&world(), &at(6, "explore", m)).unwrap();
    assert!(walks(&o).iter().all(|e| has_marker(e)));
    // Default map: unread.
    assert_eq!(DungeonMap::default().final_room, FinalRoom::Unread);
}

#[test]
fn the_marker_needs_every_hazard_fact_read_and_clear() {
    // Control.
    let o = run(&world(), &input()).unwrap();
    assert!(has_marker(walks(&o)[0]));
    // The next area's trap flag unread or set: withheld. Changing the test
    // `== Some(false)` into `!= Some(true)` makes the unread row fail.
    for t in [None, Some(true)] {
        let mut i = input();
        i.map.as_mut().unwrap().areas[1].trap_present = t;
        let o = run(&world(), &i).unwrap();
        let w = walks(&o);
        assert_eq!(w[0].target.as_deref(), Some("coAB"), "{t:?}");
        assert!(!has_marker(w[0]), "{t:?}");
    }
    // A prop on the tile: withheld (the walk waits behind the interaction).
    let mut i = input();
    i.props = Some(HereProps {
        trap: Some(Prop::Unidentified),
        ..absent()
    });
    let o = run(&world(), &i).unwrap();
    assert!(walks(&o).iter().all(|e| !has_marker(e)));
    // One prop slot unread: withheld.
    let mut i = input();
    i.props = Some(HereProps {
        obstacle: None,
        ..absent()
    });
    let o = run(&world(), &i).unwrap();
    assert!(walks(&o).iter().all(|e| !has_marker(e)));
}

fn unread_amount(slot: u8, id: &str) -> Stack {
    Stack {
        slot,
        id: Some(id.into()),
        amount: None,
    }
}

fn unread_id(slot: u8, amount: u32) -> Stack {
    Stack {
        slot,
        id: None,
        amount: Some(amount),
    }
}

#[test]
fn an_unread_stack_is_not_no_torch() {
    let dark = {
        let mut w = world();
        w.torch = Some(0);
        w
    };
    // Control: every stack read, no torch: retreat for light.
    let mut i = input();
    i.inventory = Some(vec![stack(1, "food", 8)]);
    let o = run(&dark, &i).unwrap();
    assert_eq!(o.entries[0].task.action, abandon_action());
    assert_eq!(o.entries[0].reason, Reason::RetreatLight);
    // The torch stack's amount unread, or a stack of unread id: never
    // "no torch", never a 100% abandon; the unread input is named.
    for unread in [unread_amount(0, "torch"), unread_id(0, 3)] {
        let mut i = input();
        i.inventory = Some(vec![unread.clone(), stack(1, "food", 8)]);
        let o = run(&dark, &i).unwrap_or_else(|e| panic!("{unread:?}: {e:?}"));
        assert!(find(&o, ActionKind::Abandon).is_none(), "{unread:?}");
        assert_ne!(o.verdict, Verdict::Retreat);
        assert!(skipped_has(
            &o,
            "abandon",
            Unresolved::MissingInput("inventory_stack")
        ));
        assert!(skipped_has(
            &o,
            "torch",
            Unresolved::MissingInput("inventory_stack")
        ));
    }
    // A readable torch elsewhere in the pack wins over an unread other stack.
    let mut i = input();
    i.inventory = Some(vec![unread_amount(0, "rope"), stack(1, "torch", 2)]);
    let o = run(&dark, &i).unwrap();
    assert!(find(&o, ActionKind::Abandon).is_none());
    assert!(find(&o, ActionKind::UseItem).is_some());
    // The whole pack unread while it is dark: named, no abandon.
    let mut i = input();
    i.inventory = None;
    let o = run(&dark, &i).unwrap();
    assert!(find(&o, ActionKind::Abandon).is_none());
    assert!(skipped_has(
        &o,
        "abandon",
        Unresolved::MissingInput("inventory")
    ));
    // Light left: no trigger and nothing is skipped on its account.
    let mut i = input();
    i.inventory = Some(vec![unread_amount(0, "torch")]);
    let o = run(&world(), &i).unwrap();
    assert!(!skipped_has(
        &o,
        "abandon",
        Unresolved::MissingInput("inventory_stack")
    ));
}

#[test]
fn stack_state_tells_absent_from_unread() {
    let inv = [stack(0, "food", 2), stack(1, "torch", 0)];
    assert_eq!(
        stack_state(&inv, "torch"),
        Ok(None),
        "an empty stack is none"
    );
    assert_eq!(
        stack_state(&inv, "food").map(|s| s.map(|s| s.slot)),
        Ok(Some(0))
    );
    assert_eq!(
        stack_state(&[unread_amount(0, "torch")], "torch"),
        Err("inventory_stack")
    );
    assert_eq!(stack_state(&[unread_amount(0, "food")], "torch"), Ok(None));
    assert_eq!(
        stack_state(&[unread_id(0, 1)], "torch"),
        Err("inventory_stack")
    );
    assert_eq!(
        stack_state(&[unread_amount(0, "torch"), stack(1, "torch", 1)], "torch")
            .map(|s| s.map(|s| s.slot)),
        Ok(Some(1))
    );
}

#[test]
fn unread_shovel_item_and_firewood_stacks_are_refused_by_name() {
    // Obstacle: an unread shovel stack means no by-hand guess.
    let mut i = input();
    i.props = Some(HereProps {
        obstacle: Some(Prop::Present("rubble".into())),
        ..absent()
    });
    let mut r = cfg();
    r.rules.obstacle_hand_risk = Some(0.1);
    i.inventory = Some(vec![unread_amount(1, "shovel")]);
    let m = Dungeon::new(i.clone(), r.clone());
    let legal = m.candidate_actions(&world()).unwrap();
    let o = m.rank_labelled(&world(), &legal).unwrap();
    assert!(
        !o.entries
            .iter()
            .any(|e| e.task.action == interact_action("obstacle", None))
    );
    assert!(skipped_has(
        &o,
        "obstacle:rubble/hand",
        Unresolved::MissingInput("inventory_stack")
    ));
    // Control: a fully read pack without a shovel allows the by-hand option.
    i.inventory = Some(vec![stack(0, "torch", 3)]);
    let m = Dungeon::new(i, r);
    let legal = m.candidate_actions(&world()).unwrap();
    let o = m.rank_labelled(&world(), &legal).unwrap();
    assert!(
        o.entries
            .iter()
            .any(|e| e.task.action == interact_action("obstacle", None))
    );
    // Curio item: an unread key stack is named, by hand stays.
    let mut i = input();
    i.props = Some(HereProps {
        curio: Some(Prop::Present("ornate_chest".into())),
        ..absent()
    });
    i.curios = Some(BTreeMap::from([(
        "ornate_chest".to_string(),
        curio_rule(0.1, Some("skeleton_key"), 0.0, 0.5),
    )]));
    i.inventory = Some(vec![unread_amount(2, "skeleton_key")]);
    let o = run(&world(), &i).unwrap();
    assert!(skipped_has(
        &o,
        "curio:ornate_chest/item",
        Unresolved::MissingInput("inventory_stack")
    ));
    // Firewood: an unread stack of unknown id could be firewood.
    let mut t = tired(80, 40);
    t.inventory = Some(vec![stack(0, "torch", 3), unread_id(2, 1)]);
    let o = run(&world(), &t).unwrap();
    assert!(find(&o, ActionKind::Camp).is_none());
    assert!(skipped_has(
        &o,
        "camp",
        Unresolved::MissingInput("inventory_stack")
    ));
    let mut t = tired(80, 40);
    t.inventory = Some(vec![stack(0, "torch", 3), unread_amount(2, "firewood")]);
    let o = run(&world(), &t).unwrap();
    assert!(skipped_has(
        &o,
        "camp",
        Unresolved::MissingInput("firewood")
    ));
}

#[test]
fn loot_chooses_the_best_among_the_legal_items() {
    let item = |slot: u8, id: &str, v: f64| LootItem {
        slot,
        id: id.into(),
        value: Some(v),
    };
    let items = Some(vec![
        item(0, "ruby", 100.0),
        item(1, "gold", 50.0),
        item(2, "bone", 1.0),
    ]);
    let short = LootInput {
        items: items.clone(),
        free_slots: Some(1),
    };
    // Only slots 1 and 2 are legal: the 50 item takes the whole 100.
    let legal = [take_item_action(1), take_item_action(2)];
    let o = decide_loot(&short, &legal).unwrap();
    assert_eq!(o.entries.len(), 2);
    assert_eq!(o.entries[0].task.action, take_item_action(1));
    assert_eq!(o.entries[0].percent, 100);
    assert_eq!(o.entries[1].percent, 0);
    assert_eq!(o.decision.total_percent(), 100);
    // An unread value of an item that cannot be taken does not matter.
    let blind = LootInput {
        items: Some(vec![
            LootItem {
                slot: 0,
                id: "ruby".into(),
                value: None,
            },
            item(1, "gold", 50.0),
        ]),
        free_slots: Some(1),
    };
    let o = decide_loot(&blind, &[take_item_action(1)]).unwrap();
    assert_eq!(o.entries[0].percent, 100);
    // Nothing takeable: refused.
    assert_eq!(
        decide_loot(&short, &[take_item_action(7)]).unwrap_err(),
        Unresolved::NoLegalAction
    );
    // Everything fits but take_all is not legal: item by item.
    let roomy = LootInput {
        items,
        free_slots: Some(3),
    };
    let o = decide_loot(&roomy, &[take_item_action(1), take_item_action(2)]).unwrap();
    assert_eq!(o.entries[0].task.action, take_item_action(1));
    assert_eq!(o.entries[0].percent, 100);
}

#[test]
fn every_entry_confirms_unless_it_is_in_the_reversible_auto_tier() {
    // A walk with the marker is the one dungeon action that does not ask.
    assert!(!needs_confirm(&walk_action(1, true)));
    assert!(needs_confirm(&walk_action(1, false)));
    assert!(needs_confirm(&crate::camp::camp_action()));
    assert!(needs_confirm(&Action::use_item("torch", 0)));
    assert!(needs_confirm(&abandon_action()));
    assert!(needs_confirm(&enter_boss_action()));
    assert!(needs_confirm(&interact_action("curio", None)));
    assert!(needs_confirm(&Action::new("sneaky")));
    // Camp and torch entries of real outputs carry it.
    let o = run(&world(), &tired(80, 40)).unwrap();
    assert!(find(&o, ActionKind::Camp).unwrap().needs_confirm);
    let mut w = world();
    w.torch = Some(30);
    let o = run(&w, &input()).unwrap();
    assert!(find(&o, ActionKind::UseItem).unwrap().needs_confirm);
    for e in &o.entries {
        assert_eq!(
            e.needs_confirm,
            !e.task.action.reversible_auto_eligible(Phase::Dungeon)
        );
    }
}

// ---- boundary rows (one per comparison) ------------------------------------------

fn with_rules(f: impl Fn(&mut DungeonRules)) -> DungeonConfig {
    let mut c = cfg();
    f(&mut c.rules);
    c
}

fn run_cfg(w: &WorldView, i: &DungeonInput, c: &DungeonConfig) -> Resolved<DungeonOutput> {
    let m = Dungeon::new(i.clone(), c.clone());
    let legal = m.candidate_actions(w)?;
    m.rank_labelled(w, &legal)
}

fn party(hp: u32, stress: u16) -> Option<Vec<DungeonHero>> {
    Some(vec![hero("1", hp, stress), hero("2", 40, 0)])
}

#[test]
fn retreat_boundaries() {
    // HP fraction `<` the threshold: 10/40 = 0.25 stays, 9/40 retreats.
    for (hp, retreat) in [(10, false), (9, true), (11, false)] {
        let mut i = input();
        i.party = party(hp, 0);
        let o = run(&world(), &i).unwrap();
        assert_eq!(find(&o, ActionKind::Abandon).is_some(), retreat, "hp {hp}");
    }
    // Stress `>=` the threshold.
    for (stress, retreat) in [(89, false), (90, true), (91, true)] {
        let mut i = input();
        i.party = party(40, stress);
        let o = run(&world(), &i).unwrap();
        assert_eq!(
            find(&o, ActionKind::Abandon).is_some(),
            retreat,
            "stress {stress}"
        );
    }
    // HP above max HP is an unusable read: health refused by name.
    let mut i = input();
    i.party = party(41, 0);
    let o = run(&world(), &i).unwrap();
    assert_eq!(o.need, None);
    assert!(skipped_has(
        &o,
        "camp",
        Unresolved::MissingInput("hero_max_hp")
    ));
    let mut i = input();
    i.party = party(40, 0);
    assert!(run(&world(), &i).unwrap().need.is_some());
}

#[test]
fn camp_and_boss_boundaries() {
    // Camp when the need is `>=` camp_min_need: stress 25 camps, 24 does not.
    for (stress, camps) in [(24, false), (25, true), (26, true)] {
        let o = run(&world(), &tired(stress, 40)).unwrap();
        assert_eq!(
            find(&o, ActionKind::Camp).is_some(),
            camps,
            "stress {stress}"
        );
    }
    // The boss door opens when the need is `<` boss_ready_need: 49 yes, 50 no.
    let at_door = |stress: u16| {
        let mut i = input();
        i.map = Some(boss_map());
        i.quest_type = Some("kill_monster".into());
        i.here = Some(Position {
            area: 4,
            tile: Some(2),
        });
        i.party = Some(vec![hero("1", 40, stress), hero("2", 40, stress)]);
        // Firewood, so a not-ready party can still camp.
        i.inventory.as_mut().unwrap().push(stack(2, "firewood", 1));
        i
    };
    for (stress, ready) in [(49, true), (50, false), (51, false)] {
        let o = run(&world(), &at_door(stress)).unwrap();
        assert_eq!(
            find(&o, ActionKind::EnterBoss).is_some(),
            ready,
            "stress {stress}"
        );
    }
}

#[test]
fn curio_and_torch_boundaries() {
    // By hand only when the risk is not above max_hand_risk (0.25).
    let with_risk = |p: f64| {
        let mut i = input();
        i.props = Some(HereProps {
            curio: Some(Prop::Present("ornate_chest".into())),
            ..absent()
        });
        i.curios = Some(BTreeMap::from([(
            "ornate_chest".to_string(),
            curio_rule(p, None, 0.0, 0.5),
        )]));
        i
    };
    for (p, allowed) in [(0.25, true), (0.26, false), (0.0, true)] {
        let o = run(&world(), &with_risk(p)).unwrap();
        assert_eq!(
            o.entries
                .iter()
                .any(|e| e.task.action == interact_action("curio", None)),
            allowed,
            "p {p}"
        );
    }
    // A torch is used at or below torch_use_at_or_below (50), and not when
    // it would be partly wasted (level + gain > 100).
    for (level, used) in [(49, true), (50, true), (51, false)] {
        let mut w = world();
        w.torch = Some(level);
        let o = run(&w, &input()).unwrap();
        assert_eq!(
            find(&o, ActionKind::UseItem).is_some(),
            used,
            "torch {level}"
        );
    }
    for (gain, used) in [(50, true), (51, false)] {
        let mut w = world();
        w.torch = Some(50);
        let c = with_rules(|r| r.torch_gain = gain);
        let o = run_cfg(&w, &input(), &c).unwrap();
        assert_eq!(find(&o, ActionKind::UseItem).is_some(), used, "gain {gain}");
        if !used {
            assert!(skipped_has(
                &o,
                "torch",
                Unresolved::Pending("a torch would be partly wasted")
            ));
        }
    }
}

#[test]
fn loot_room_boundary_is_at_or_below_the_free_slots() {
    let item = |slot: u8| LootItem {
        slot,
        id: format!("i{slot}"),
        value: Some(f64::from(slot) + 1.0),
    };
    let legal: Vec<Action> = std::iter::once(take_all_action())
        .chain((0..3).map(take_item_action))
        .collect();
    for (free, all) in [(2, false), (3, true), (4, true)] {
        let input = LootInput {
            items: Some(vec![item(0), item(1), item(2)]),
            free_slots: Some(free),
        };
        let o = decide_loot(&input, &legal).unwrap();
        assert_eq!(
            o.entries[0].task.action == take_all_action(),
            all,
            "free {free}"
        );
    }
}

#[test]
fn only_three_walk_ranks_exist() {
    // Four hallways from rooA, all leading to the seen rooT; lengths 1..4.
    use AreaKind::{Hallway as H, Room as R};
    let mut m = DungeonMap {
        areas: vec![
            area(1, "rooA", R, 3, &[2, 3, 4, 5]),
            area(2, "coH1", H, 3, &[1, 9]),
            area(3, "coH2", H, 3, &[1, 9]),
            area(4, "coH3", H, 3, &[1, 9]),
            area(5, "coH4", H, 3, &[1, 9]),
            area(9, "rooT", R, 1, &[2, 3, 4, 5]),
        ],
        entrance: Some(1),
        final_room: FinalRoom::NoBossRoom,
    };
    for (id, t) in [(2, 1), (3, 2), (4, 3), (5, 4)] {
        set_tiles(&mut m, id, t);
    }
    let mut i = input();
    i.map = Some(m);
    let o = run(&world(), &i).unwrap();
    let w = walks(&o);
    assert_eq!(w.len(), 3);
    let ranks: Vec<i64> = w.iter().map(|e| int_of(&e.task.action, "rank")).collect();
    assert_eq!(ranks, [1, 2, 3]);
    assert_eq!(w[0].target.as_deref(), Some("coH1"));
    assert!(skipped_has(
        &o,
        "walk:coH4",
        Unresolved::Unsupported("more than three walk targets (rank 1..=3 only)")
    ));
    assert_eq!(MAX_WALK_RANK, 3);
}

// ---- walk marker and retreat triggers; neighbour and forward-search guards ----

#[test]
fn the_regular_marker_needs_the_retreat_triggers_decidable_and_clear() {
    let dark = {
        let mut w = world();
        w.torch = Some(0);
        w
    };
    let no_marker = |o: &DungeonOutput, what: &str| {
        let w = walks(o);
        assert!(!w.is_empty(), "{what}");
        for e in w {
            assert!(!has_marker(e), "{what}: {e:?}");
            assert!(e.needs_confirm, "{what}");
        }
    };
    // Dark with an unread torch stack: the abandon is skipped (undecidable)
    // and the walk carries no marker.
    let mut i = input();
    i.inventory = Some(vec![unread_amount(0, "torch"), stack(1, "food", 8)]);
    let o = run(&dark, &i).unwrap();
    assert!(skipped_has(
        &o,
        "abandon",
        Unresolved::MissingInput("inventory_stack")
    ));
    no_marker(&o, "unread torch stack");
    // The whole pack unread while dark.
    let mut i = input();
    i.inventory = None;
    let o = run(&dark, &i).unwrap();
    no_marker(&o, "unread pack");
    // Control: light left and a read pack keep the marker.
    let o = run(&world(), &input()).unwrap();
    assert!(walks(&o).iter().all(|e| has_marker(e)));
    // Torch or food reading missing: the light/food trigger is undecidable.
    for f in [
        (|w: &mut WorldView| w.torch = None) as fn(&mut WorldView),
        |w: &mut WorldView| w.food = None,
    ] {
        let mut w = world();
        f(&mut w);
        if let Ok(o) = run(&w, &input()) {
            no_marker(&o, "unread torch/food");
        }
    }
    // A hero below the HP threshold, or at the stress threshold: no marker.
    for (hp, stress) in [(2, 10), (40, 100)] {
        let mut i = input();
        i.party = Some(vec![hero("1", hp, stress), hero("2", 40, 10)]);
        let o = run(&world(), &i).unwrap();
        assert!(find(&o, ActionKind::Abandon).is_some(), "{hp}/{stress}");
        no_marker(&o, "hp/stress trigger");
    }
    // Food out (a trigger that needs no health read).
    let mut w = world();
    w.food = Some(0);
    let o = run(&w, &input()).unwrap();
    no_marker(&o, "no food");
}

#[test]
fn an_unread_party_omits_the_rest_term_and_says_so() {
    let mut i = input();
    i.party = None;
    let o = run(&world(), &i).unwrap();
    assert!(skipped_has(
        &o,
        "walk:rest",
        Unresolved::Pending("rest term omitted: health unread")
    ));
    assert!(walks(&o).iter().all(|e| !has_marker(e)));
}

/// rooA - coAF (here) - rooF (boss, seen) and rooF - rooT (seen); a second
/// way to rooT: rooA - coAG - rooG - coGT - rooT.
fn boss_neighbour_of_target() -> DungeonMap {
    use AreaKind::{Hallway as H, Room as R};
    DungeonMap {
        areas: vec![
            area(1, "rooA", R, 3, &[2, 4]),
            area(2, "coAF", H, 3, &[1, 3]),
            area(3, "rooF", R, 1, &[2, 7]),
            area(4, "coAG", H, 3, &[1, 6]),
            area(6, "rooG", R, 3, &[4, 8]),
            area(8, "coGT", H, 3, &[6, 7]),
            area(7, "rooT", R, 1, &[3, 8]),
        ],
        entrance: Some(1),
        final_room: FinalRoom::Room(3),
    }
}

#[test]
fn the_boss_room_is_never_the_first_step_even_when_it_links_to_the_target() {
    // Kills the mutant that drops the `Some(nid) == final_id` neighbour guard:
    // rooF is a short way to rooT and would show up as a walk.
    for quest in ["explore", "kill_monster"] {
        let o = run(&world(), &at(2, quest, boss_neighbour_of_target())).unwrap();
        let w = walks(&o);
        assert!(!w.is_empty(), "{quest}");
        for e in &w {
            assert_ne!(e.target.as_deref(), Some("rooF"), "{quest}: {w:?}");
        }
        assert_eq!(w.len(), 1, "{quest}: {w:?}");
        assert_eq!(w[0].target.as_deref(), Some("rooA"), "{quest}");
    }
}

#[test]
fn the_forward_search_is_blocked_at_the_boss_room() {
    // Kills the mutant that lets the forward search run through the boss
    // room: rooX is seen but reachable only through rooF, so it is no target.
    use AreaKind::{Hallway as H, Room as R};
    let m = DungeonMap {
        areas: vec![
            area(1, "rooA", R, 3, &[2]),
            area(2, "coAF", H, 3, &[1, 3]),
            area(3, "rooF", R, 1, &[2, 5]),
            area(5, "coFX", H, 3, &[3, 7]),
            area(7, "rooX", R, 1, &[5]),
        ],
        entrance: Some(1),
        final_room: FinalRoom::Room(3),
    };
    let err = run(&world(), &at(1, "explore", m)).unwrap_err();
    assert_eq!(
        err,
        Unresolved::Pending("no unexplored visible area to walk to")
    );
}
