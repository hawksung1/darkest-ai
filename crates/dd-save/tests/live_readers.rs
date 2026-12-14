//! Readers added for the live planner inputs (quests, town stores, progression,
//! campaign log, camp reading, loot, tile curios). Every expected value was
//! read off the upstream fixture saves with an independent field dump; none is
//! a game-verified number. Fixtures: upstream test saves of robojumper's save
//! editor (MIT), see `tests/fixtures/upstream/ATTRIBUTION.md`; no user save.

mod common;

use dd_save::views::{
    CampReading, CampaignLogView, MapView, ProgressionView, QuestView, RaidView, TownView,
};
use dd_save::{Document, NameTable, name_hash};

const SETS_WITH_QUEST: [&str; 4] = ["profile1", "profileSwitch", "profileReddit", "modlimit"];

#[test]
fn quest_list_of_profile1() {
    let doc = common::fixture("profile1", "persist.quest.json");
    let view = QuestView::new(&doc).unwrap();
    assert!(view.has_quest_block());
    let quests = view.quests();
    assert_eq!(quests.len(), 8);

    let plot = &quests[0];
    assert_eq!(plot.id(), Some("plot_darkest_dungeon_1"));
    assert_eq!(plot.is_plot_quest(), Some(true));
    assert_eq!(plot.quest_type(), Some("kill_boss"));
    assert_eq!(plot.dungeon(), Some("darkestdungeon"));
    assert_eq!(plot.difficulty(), Some(6));
    assert_eq!(plot.goal_ids().unwrap(), ["kill_shuffler_D".to_owned()]);
    let reward = plot.reward().unwrap();
    assert_eq!(reward.resolve_xp(), Some(16));
    assert_eq!(reward.gold(), Some(15_000));
    assert_eq!(reward.heirloom("crest"), Some(18));
    assert_eq!(reward.heirloom("bust"), Some(0), "block present, no bust");

    let gen_ = &quests[2];
    assert_eq!(gen_.id(), Some("generated_0"));
    assert_eq!(gen_.dungeon(), Some("cove"));
    assert_eq!(gen_.quest_type(), Some("explore"));
    assert_eq!((gen_.difficulty(), gen_.length()), (Some(1), Some(1)));
    assert_eq!(gen_.is_plot_quest(), Some(false));
    let reward = gen_.reward().unwrap();
    assert_eq!(
        (reward.gold(), reward.heirloom("portrait")),
        (Some(3000), Some(2))
    );
    let items = reward.items();
    assert_eq!(items.len(), 3);
    assert_eq!(items[2].kind, Some("trinket"));
    assert_eq!(items[2].id, Some("slippery_boots"));
}

#[test]
fn every_fixture_quest_list_reads_without_a_missing_field() {
    for set in SETS_WITH_QUEST {
        let doc = common::fixture(set, "persist.quest.json");
        let view = QuestView::new(&doc).unwrap();
        assert!(view.has_quest_block(), "{set}");
        let quests = view.quests();
        assert!(!quests.is_empty(), "{set}");
        for q in quests {
            assert!(q.id().is_some(), "{set}");
            assert!(q.quest_type().is_some(), "{set} {:?}", q.id());
            assert!(q.dungeon().is_some() && q.difficulty().is_some(), "{set}");
            assert!(q.length().is_some() && q.goal_ids().is_some(), "{set}");
            let reward = q.reward().expect("completion_reward");
            assert!(
                reward.resolve_xp().is_some() && reward.has_items_block(),
                "{set}"
            );
            assert!(reward.gold().is_some(), "{set} {:?}", q.id());
        }
    }
}

#[test]
fn a_document_without_a_quest_block_reads_as_unreadable_not_empty() {
    let doc = Document::from_bytes(b"{\"version\": 1}").unwrap();
    let view = QuestView::new(&doc).unwrap();
    assert!(!view.has_quest_block());
    assert!(view.quests().is_empty());
}

#[test]
fn a_quest_without_an_items_block_has_no_gold_total() {
    let doc = Document::from_bytes(
        br#"{"quests": {"0": {"id": "g", "completion_reward": {"resolve_xp": 2}}}}"#,
    )
    .unwrap();
    let q = &QuestView::new(&doc).unwrap().quests()[0];
    let r = q.reward().unwrap();
    assert_eq!(r.resolve_xp(), Some(2));
    assert!(!r.has_items_block());
    assert_eq!(r.gold(), None);
    assert_eq!(r.heirloom("crest"), None);
    assert_eq!(q.difficulty(), None);
}

#[test]
fn a_gold_entry_without_an_amount_makes_the_total_unreadable() {
    let doc = Document::from_bytes(
        br#"{"quests": {"0": {"completion_reward": {"items_definition": {"items": {
            "0": {"id": "", "type": "gold", "amount": 100},
            "1": {"id": "", "type": "gold"}}}}}}}"#,
    )
    .unwrap();
    let r = QuestView::new(&doc).unwrap().quests()[0].reward().unwrap();
    assert_eq!(r.gold(), None, "a partial sum would understate the reward");
}

#[test]
fn town_stage_coach_recruits_and_nomad_stock() {
    let doc = common::fixture("profile1", "persist.town.json");
    let town = TownView::new(&doc).unwrap();
    assert!(town.has_recruit_block());
    let recruits = town.stage_coach_recruits();
    let guids: Vec<u64> = recruits.iter().map(|r| r.hero.guid()).collect();
    assert_eq!(guids, [73, 74]);
    assert_eq!(recruits[0].hero.class_id(), Some("occultist"));
    assert_eq!(recruits[1].hero.class_id(), Some("shieldbreaker"));
    assert_eq!(recruits[0].hero.resolve_xp(), Some(0));
    assert_eq!(recruits[0].hero.current_hp(), Some(19.0));
    assert!(recruits[0].hero.quirks().iter().any(|q| q.id() == "calm"));
    assert_eq!(recruits[0].rescued, Some(false));

    assert!(town.has_nomad_stock_block());
    assert_eq!(
        town.nomad_wagon_trinket_ids(),
        ["vengeful_boots", "dodge_stone"]
    );
    let names = town.building_names();
    for b in [
        "abbey",
        "tavern",
        "sanitarium",
        "stage_coach",
        "nomad_wagon",
    ] {
        assert!(names.contains(&b), "{b}");
    }
}

#[test]
fn activity_slot_in_use_matches_a_nonzero_hero_in_every_fixture_town() {
    let mut seen_in_use = 0;
    for set in SETS_WITH_QUEST {
        let doc = common::fixture(set, "persist.town.json");
        let slots = TownView::new(&doc).unwrap().activity_slots();
        assert!(!slots.is_empty(), "{set}");
        for s in slots {
            let in_use = s.is_in_use().expect("visitsRemaining");
            assert_eq!(in_use, s.hero_guid().unwrap() != 0, "{set} {}", s.activity);
            seen_in_use += usize::from(in_use);
        }
    }
    assert!(seen_in_use >= 3);
    let doc = common::fixture("profile1", "persist.town.json");
    let slots = TownView::new(&doc).unwrap().activity_slots();
    let abbey_prayer: Vec<_> = slots
        .iter()
        .filter(|s| s.building == "abbey" && s.activity == "prayer")
        .collect();
    assert_eq!(abbey_prayer.len(), 3);
    assert_eq!(abbey_prayer[0].hero_guid(), Some(57));
    assert_eq!(abbey_prayer[0].is_side_effect_result(), Some(true));
}

#[test]
fn progression_and_campaign_log() {
    let doc = common::fixture("profile1", "persist.progression.json");
    let p = ProgressionView::new(&doc).unwrap();
    assert_eq!(p.dungeon_xp("crypts"), Some(6));
    assert_eq!(p.dungeon_xp("cove"), Some(2));
    assert_eq!(p.dungeon_xp("nowhere"), None);
    assert_eq!(p.dungeon_xps().len(), 4);
    assert_eq!(p.total_quests_finished(), Some(8));
    assert_eq!(p.total_successful_quests_finished(), Some(8));
    assert_eq!(p.total_recruited_stage_coach_heroes(), Some(9));
    assert_eq!(p.completed_plot_quest_count(), Some(2));
    assert_eq!(p.completed_plot_quest_ids(), [-378_081_950, -1_493_133_786]);

    let doc = common::fixture("profile1", "persist.campaign_log.json");
    let log = CampaignLogView::new(&doc).unwrap();
    assert_eq!(log.total_weeks(), Some(9));
    assert_eq!(log.chapter_count(), Some(9));
    // The counter is not the chapter count in every fixture: do not equate them.
    let doc = common::fixture("profileSwitch", "persist.campaign_log.json");
    let log = CampaignLogView::new(&doc).unwrap();
    assert_eq!(
        (log.total_weeks(), log.chapter_count()),
        (Some(0), Some(16))
    );
}

#[test]
fn camp_reading_from_a_fixture_run_with_a_map() {
    let raid_doc = common::fixture("profile1", "persist.raid.json");
    let map_doc = common::fixture("profile1", "persist.map.json");
    let raid = RaidView::new(&raid_doc).unwrap();
    let map = MapView::new(&map_doc).unwrap();
    let names = NameTable::builtin();
    let r = CampReading::new(&raid, Some(&map), names);
    assert_eq!(r.phase, Some(0));
    assert_eq!(r.camp_points, Some(0));
    // in_area is a hallway/room that is not the entrance in this save.
    assert_eq!(r.in_entrance_room, Some(false));
    assert_eq!(r.skill_uses, Some(Vec::new()));
    // Without the map the entrance question has no answer.
    assert_eq!(CampReading::new(&raid, None, names).in_entrance_room, None);
}

#[test]
fn camp_reading_resolves_skill_names_and_counts_stacks() {
    let doc = common::fixture("quirk_monster_class_ids", "persist.raid.json");
    let raid = RaidView::new(&doc).unwrap();
    let r = CampReading::new(&raid, None, NameTable::builtin());
    assert_eq!(r.camp_points, Some(1));
    let uses = r.skill_uses.unwrap();
    assert_eq!(uses.len(), 4);
    assert_eq!(uses[0].roster_id, Some(496));
    assert_eq!(uses[0].skill_id.as_deref(), Some("way_of_scales"));
    assert_eq!(uses[0].count, Some(1));
    // Inventory has no firewood and no provision stack: zero, not unread.
    assert_eq!((r.firewood, r.food), (Some(0), Some(0)));

    let doc = common::fixture("otherFiles", "persist.raid.json");
    let raid = RaidView::new(&doc).unwrap();
    let r = CampReading::new(&raid, None, NameTable::builtin());
    assert_eq!(r.firewood, Some(1));
    assert_eq!(r.food, Some(24), "two provision stacks of 12");

    // An empty name table leaves ids unresolved but keeps the hashes.
    let doc = common::fixture("quirk_monster_class_ids", "persist.raid.json");
    let raid = RaidView::new(&doc).unwrap();
    let r = CampReading::new(&raid, None, &NameTable::new());
    let first = &r.skill_uses.unwrap()[0];
    assert_eq!(first.skill_id, None);
    assert_eq!(first.skill_hash, Some(name_hash("way_of_scales")));
    assert!(!CampReading::UNREAD.is_empty());
}

#[test]
fn camp_reading_refuses_a_total_when_a_stack_is_unreadable() {
    let doc = Document::from_bytes(
        br#"{"party": {"inventory": {"items": {
            "0": {"id": "firewood", "type": "supply", "amount": 2},
            "1": 5}}}}"#,
    )
    .unwrap();
    let raid = RaidView::new(&doc).unwrap();
    let r = CampReading::new(&raid, None, NameTable::builtin());
    assert_eq!((r.firewood, r.food), (None, None));
    assert_eq!(r.skill_uses, None, "no camp block");
    assert_eq!(r.phase, None);
}

#[test]
fn loot_block_of_a_fixture_is_present_and_empty() {
    let doc = common::fixture("quirk_monster_class_ids", "persist.raid.json");
    let raid = RaidView::new(&doc).unwrap();
    let loot = raid.loot().unwrap();
    assert_eq!(loot.queue_len(), Some(0));
    assert_eq!(loot.queue_items(), Some(Vec::new()));
    assert_eq!(loot.owned_items(), Some(Vec::new()));
}

#[test]
fn loot_items_read_with_the_inferred_inventory_layout() {
    // Synthetic: the layout of a non-empty loot block is not seen in any fixture.
    let doc = Document::from_bytes(
        br#"{"loot": {"queue": {}, "queue_items": {"items": {
            "0": {"id": "sapphire", "type": "gem", "amount": 2}}},
            "owned_items": {"items": {}}}}"#,
    )
    .unwrap();
    let raid = RaidView::new(&doc).unwrap();
    let q = raid.loot().unwrap().queue_items().unwrap();
    assert_eq!(q.len(), 1);
    assert_eq!(
        (q[0].id, q[0].kind, q[0].amount),
        (Some("sapphire"), Some("gem"), Some(2))
    );
    let none = Document::from_bytes(b"{\"version\": 1}").unwrap();
    assert!(RaidView::new(&none).unwrap().loot().is_none());
}

#[test]
fn tile_curio_ids_resolve_with_the_bundled_table_and_trap_ids_need_the_install() {
    let doc = common::fixture("profile1", "persist.map.json");
    let map = MapView::new(&doc).unwrap();
    let names = NameTable::builtin();
    let mut curios: Vec<&str> = Vec::new();
    let mut traps_total = 0;
    let mut traps_resolved = 0;
    let mut curio_hashes = 0;
    for tile in map.areas().iter().flat_map(|a| a.tiles()) {
        if tile.curio_prop().is_some_and(|h| h != 0) {
            curio_hashes += 1;
            curios.push(
                tile.curio_id(names)
                    .expect("known curio in the bundled table"),
            );
        } else {
            assert_eq!(tile.curio_id(names), None);
        }
        if tile.trap().is_some_and(|h| h != 0) {
            traps_total += 1;
            traps_resolved += usize::from(tile.trap_id(names).is_some());
        }
        assert_eq!(tile.obstacle(), Some(0), "all 54 fixture tiles");
    }
    assert_eq!(curio_hashes, 9);
    curios.sort_unstable();
    curios.dedup();
    assert_eq!(
        curios,
        [
            "crate",
            "occult_scrawlings",
            "pile_of_bones",
            "sack",
            "sconce",
            "stack_of_books"
        ]
    );
    assert_eq!(traps_total, 3);
    assert_eq!(
        traps_resolved, 0,
        "the trap name is not in the bundled list"
    );
}

#[test]
fn a_tile_trap_resolves_once_the_name_is_in_the_table() {
    // Synthetic map: only the dynamic part, which is what the reader needs.
    let id = name_hash("syn_trap");
    let json = format!(
        "{{\"map\": {{\"static_dynamic\": {{\"areas\": {{\"coAB\": {{\"tiles\": {{\"tile0\": \
         {{\"trap\": {id}, \"curio_prop\": 0, \"content\": 0}}, \"tile1\": {{\"trap\": 0}}}}}}}}}}}}}}"
    );
    let doc = Document::from_bytes(json.as_bytes()).unwrap();
    let map = MapView::new(&doc).unwrap();
    let tiles = map.areas()[0].tiles();
    let mut names = NameTable::new();
    assert_eq!(
        tiles[0].trap_id(&names),
        None,
        "unknown hash stays a number"
    );
    assert_eq!(tiles[0].trap(), Some(id));
    names.extend(["syn_trap"]);
    assert_eq!(tiles[0].trap_id(&names), Some("syn_trap"));
    assert_eq!(tiles[1].trap_id(&names), None, "hash 0 is no trap");
    assert_eq!(tiles[0].curio_id(&names), None);
}
