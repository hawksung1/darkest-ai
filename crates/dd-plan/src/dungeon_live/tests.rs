//! The live conversion: a full read is complete and drives the module end to
//! end; every field, blanked alone, is reported by name and makes the right
//! refusal; unusable values are `None`, never clamped.

use super::*;
use crate::dungeon::{Dungeon, DungeonConfig, FinalRoom, KnowledgeMap, REQUIRED_DATA};
use crate::{PlanModule, Unresolved, WorldView};

fn area(id: i32, name: &str, kind: i32, k: i32, tiles: usize, nb: &[i32]) -> AreaRead {
    AreaRead {
        id,
        name: name.into(),
        kind: Some(kind),
        knowledge: Some(k),
        tiles: Some(tiles),
        neighbors: nb.to_vec(),
        tile_traps: vec![Some(0); tiles],
    }
}

fn none_here() -> PropRead {
    PropRead {
        hash: Some(0),
        id: None,
    }
}

fn hero(id: &str) -> HeroLive {
    HeroLive {
        id: id.into(),
        hp: Some(40.0),
        max_hp: Some(40.0),
        stress: Some(10.0),
    }
}

fn full() -> DungeonRead {
    DungeonRead {
        in_battle: Some(false),
        quest_type: Some("explore".into()),
        areas: Some(vec![
            area(1, "rooA", 0, 3, 1, &[2]),
            area(2, "coAB", 1, 1, 5, &[1, 3]),
            area(3, "rooB", 0, 1, 1, &[2]),
        ]),
        entrance: Some(1),
        final_room: Some(None),
        here_area: Some(1),
        here_tile: Some(0),
        here_curio: Some(none_here()),
        here_trap: Some(none_here()),
        here_obstacle: Some(none_here()),
        party: Some(vec![hero("1"), hero("2")]),
        inventory: Some(vec![
            StackRead {
                slot: 0,
                id: Some("torch".into()),
                amount: Some(3),
            },
            StackRead {
                slot: 1,
                id: Some("food".into()),
                amount: Some(8),
            },
        ]),
    }
}

fn data() -> DungeonPlanData {
    DungeonPlanData {
        curios: Some(BTreeMap::new()),
        traps: Some(BTreeMap::new()),
        retreat_allowed: Some(true),
    }
}

fn world() -> WorldView {
    WorldView {
        raid_active: Some(true),
        map_rooms_known: Some(3),
        torch: Some(80),
        food: Some(8),
        data_loaded: Some(REQUIRED_DATA.iter().copied().collect()),
        ..WorldView::default()
    }
}

fn module(l: DungeonLive) -> Dungeon {
    Dungeon::new(
        l.input,
        DungeonConfig {
            knowledge: Some(KnowledgeMap::observed_fixture()),
            ..DungeonConfig::default()
        },
    )
}

#[test]
fn a_full_read_is_complete_and_decides() {
    let l = build(&full(), &data());
    assert!(l.report.is_complete(), "{:?}", l.report);
    let m = module(l);
    let w = world();
    let legal = m.candidate_actions(&w).unwrap();
    let o = m.rank_labelled(&w, &legal).unwrap();
    assert_eq!(o.entries[0].task.action.kind, "walk");
    assert_eq!(o.entries[0].target.as_deref(), Some("coAB"));
    assert_eq!(o.decision.total_percent(), 100);
    // The clear tile and read health let the auto-tier marker through.
    assert!(o.entries[0].task.action.params.contains_key("room"));
}

/// Blanks exactly one field; returns the subject the report must carry.
fn blank(f: DungeonField, r: &mut DungeonRead, d: &mut DungeonPlanData) -> Option<&'static str> {
    use DungeonField as F;
    match f {
        F::InBattle => r.in_battle = None,
        F::QuestType => r.quest_type = None,
        F::Map => r.areas = None,
        F::AreaKind => r.areas.as_mut().unwrap()[1].kind = None,
        F::AreaKnowledge => r.areas.as_mut().unwrap()[1].knowledge = None,
        F::AreaTiles => r.areas.as_mut().unwrap()[1].tiles = None,
        F::AreaTrap => r.areas.as_mut().unwrap()[1].tile_traps[2] = None,
        F::Entrance => r.entrance = None,
        F::FinalRoom => r.final_room = None,
        F::Position => r.here_area = None,
        F::HereCurio => r.here_curio = None,
        F::HereTrap => r.here_trap = None,
        F::HereObstacle => r.here_obstacle = None,
        F::Party => r.party = None,
        F::HeroHp => r.party.as_mut().unwrap()[0].hp = None,
        F::HeroMaxHp => r.party.as_mut().unwrap()[0].max_hp = None,
        F::HeroStress => r.party.as_mut().unwrap()[0].stress = None,
        F::Inventory => r.inventory = None,
        F::CurioTable => d.curios = None,
        F::TrapTable => d.traps = None,
        F::RetreatAllowed => d.retreat_allowed = None,
    }
    match f {
        F::AreaKind | F::AreaKnowledge | F::AreaTiles | F::AreaTrap => Some("coAB"),
        F::HeroHp | F::HeroMaxHp | F::HeroStress => Some("1"),
        _ => None,
    }
}

#[test]
fn every_field_blanked_alone_is_reported_by_name() {
    assert_eq!(DungeonField::ALL.len(), 21);
    let mut names = BTreeSet::new();
    let mut keys = BTreeSet::new();
    for f in DungeonField::ALL {
        let (mut r, mut d) = (full(), data());
        let subject = blank(*f, &mut r, &mut d);
        let l = build(&r, &d);
        let want = DungeonUnread {
            field: *f,
            subject: subject.map(str::to_owned),
            cause: Cause::NotRead,
        };
        // A blank hero field leaves one more unread consequence nowhere: the
        // report is exactly the blanked field.
        assert_eq!(l.report.entries(), std::slice::from_ref(&want), "{f:?}");
        let (name, key, reason) = f.meta();
        assert!(names.insert(name), "dup name {name}");
        assert!(keys.insert(key), "dup key {key}");
        assert!(!reason.is_empty());
        assert_eq!(key, format!("plan-na-dungeon-{}", name.replace('_', "-")));
    }
}

#[test]
fn blank_inputs_make_the_module_refuse_by_name() {
    use DungeonField as F;
    // (field, what the module answers when only that field is blank)
    let cases: &[(F, Unresolved)] = &[
        (F::InBattle, Unresolved::MissingInput("in_battle")),
        (F::QuestType, Unresolved::MissingInput("quest_type")),
        (F::Map, Unresolved::MissingInput("map")),
        (F::AreaTiles, Unresolved::MissingInput("area_tiles")),
        (F::Position, Unresolved::MissingInput("here")),
    ];
    for (f, want) in cases {
        let (mut r, mut d) = (full(), data());
        blank(*f, &mut r, &mut d);
        let m = module(build(&r, &d));
        let w = world();
        let legal = [crate::dungeon::walk_action(1, true)];
        assert_eq!(m.rank_labelled(&w, &legal).unwrap_err(), *want, "{f:?}");
    }
    // Fields that only withdraw an optional candidate keep the walk alive.
    for f in [
        F::HeroMaxHp,
        F::HeroHp,
        F::HeroStress,
        F::Party,
        F::Inventory,
        F::CurioTable,
        F::TrapTable,
        F::RetreatAllowed,
        F::HereObstacle,
        F::AreaTrap,
    ] {
        let (mut r, mut d) = (full(), data());
        blank(f, &mut r, &mut d);
        let m = module(build(&r, &d));
        let w = world();
        let legal = m
            .candidate_actions(&w)
            .unwrap_or_else(|e| panic!("{f:?}: {e:?}"));
        let o = m.rank_labelled(&w, &legal).unwrap();
        assert_eq!(o.entries[0].task.action.kind, "walk", "{f:?}");
        // ...but never with the auto-tier marker when a hazard fact is
        // unread.
        if matches!(
            f,
            F::HeroMaxHp | F::HeroHp | F::HeroStress | F::Party | F::HereObstacle
        ) {
            assert!(
                !o.entries[0].task.action.params.contains_key("room"),
                "{f:?}"
            );
        }
    }
}

#[test]
fn unusable_values_are_none_never_clamped() {
    let mut r = full();
    r.areas.as_mut().unwrap()[1].kind = Some(7); // not a room or hallway
    r.areas.as_mut().unwrap()[2].tiles = Some(0);
    r.party.as_mut().unwrap()[0].hp = Some(39.5);
    r.party.as_mut().unwrap()[1].stress = Some(-1.0);
    r.party.as_mut().unwrap()[1].max_hp = Some(f32::NAN);
    let l = build(&r, &data());
    let map = l.input.map.as_ref().unwrap();
    assert_eq!(map.areas[1].kind, None);
    assert_eq!(map.areas[2].tiles, None);
    let p = l.input.party.as_ref().unwrap();
    assert_eq!((p[0].hp, p[1].stress, p[1].max_hp), (None, None, None));
    assert!(
        l.report
            .entries()
            .iter()
            .all(|u| u.cause == Cause::Unusable)
    );
    for f in [
        DungeonField::AreaKind,
        DungeonField::AreaTiles,
        DungeonField::HeroHp,
        DungeonField::HeroStress,
        DungeonField::HeroMaxHp,
    ] {
        assert!(l.report.has(f), "{f:?}");
    }
    // Duplicate ids, empty maps, duplicate slots and slots beyond a pack.
    let mut r = full();
    r.areas.as_mut().unwrap()[2].id = 1;
    assert!(build(&r, &data()).input.map.is_none());
    let mut r = full();
    r.areas = Some(vec![]);
    assert!(build(&r, &data()).input.map.is_none());
    let mut r = full();
    r.inventory.as_mut().unwrap()[1].slot = 0;
    assert!(build(&r, &data()).input.inventory.is_none());
    let mut r = full();
    r.inventory.as_mut().unwrap()[1].slot = 300;
    assert!(build(&r, &data()).input.inventory.is_none());
    let mut r = full();
    r.inventory.as_mut().unwrap()[1].amount = Some(-2);
    let l = build(&r, &data());
    assert_eq!(l.input.inventory.as_ref().unwrap()[1].amount, None);
    assert!(l.report.has(DungeonField::Inventory));
    let mut r = full();
    r.party.as_mut().unwrap()[1].id = "1".into();
    assert!(build(&r, &data()).input.party.is_none());
}

#[test]
fn props_follow_the_hash() {
    let mut r = full();
    r.here_curio = Some(PropRead {
        hash: Some(12345),
        id: Some("ornate_chest".into()),
    });
    r.here_trap = Some(PropRead {
        hash: Some(777),
        id: None,
    });
    let l = build(&r, &data());
    let p = l.input.props.unwrap();
    assert_eq!(p.curio, Some(Prop::Present("ornate_chest".into())));
    assert_eq!(p.trap, Some(Prop::Unidentified));
    assert_eq!(p.obstacle, Some(Prop::Absent));
    // A trap flag needs every tile's hash.
    let mut r = full();
    r.areas.as_mut().unwrap()[1].tile_traps[3] = Some(99);
    let l = build(&r, &data());
    assert_eq!(l.input.map.unwrap().areas[1].trap_present, Some(true));
    // No prop read at all: the block is unread.
    let mut r = full();
    (r.here_curio, r.here_trap, r.here_obstacle) = (None, None, None);
    assert!(build(&r, &data()).input.props.is_none());
}

#[test]
fn final_room_unread_is_kept_apart_from_no_boss_room() {
    // An explore quest stores a sentinel that names no area: a read fact.
    let l = build(&full(), &data());
    assert_eq!(l.input.map.unwrap().final_room, FinalRoom::NoBossRoom);
    assert!(l.report.is_complete());
    // Not read: reported, and the map says so.
    let mut r = full();
    r.final_room = None;
    let l = build(&r, &data());
    assert_eq!(l.input.map.unwrap().final_room, FinalRoom::Unread);
    assert!(
        l.report
            .entries()
            .iter()
            .any(|u| u.field == DungeonField::FinalRoom && u.cause == Cause::NotRead)
    );
    // A boss room that names an area.
    let mut r = full();
    r.final_room = Some(Some(r.areas.as_ref().unwrap()[1].id));
    let l = build(&r, &data());
    assert_eq!(
        l.input.map.unwrap().final_room,
        FinalRoom::Room(r.areas.as_ref().unwrap()[1].id)
    );
    // A boss room id that is not on the map is unusable, never trusted.
    let mut r = full();
    r.final_room = Some(Some(9999));
    let l = build(&r, &data());
    assert_eq!(l.input.map.unwrap().final_room, FinalRoom::Unread);
    assert!(
        l.report
            .entries()
            .iter()
            .any(|u| u.field == DungeonField::FinalRoom && u.cause == Cause::Unusable)
    );
}

#[test]
fn the_empty_read_reports_every_top_level_field() {
    let l = build(&DungeonRead::default(), &DungeonPlanData::default());
    for f in [
        DungeonField::InBattle,
        DungeonField::QuestType,
        DungeonField::Map,
        DungeonField::Position,
        DungeonField::HereCurio,
        DungeonField::HereTrap,
        DungeonField::HereObstacle,
        DungeonField::Party,
        DungeonField::Inventory,
        DungeonField::CurioTable,
        DungeonField::TrapTable,
        DungeonField::RetreatAllowed,
    ] {
        assert!(l.report.has(f), "{f:?}");
    }
    assert_eq!(l.input, DungeonInput::default());
    let m = Dungeon::new(l.input, DungeonConfig::default());
    assert!(matches!(
        m.rank(&world(), &[]),
        Err(Unresolved::MissingInput("in_battle"))
    ));
}
