//! Regression tests for what the real build 28385 saves taught us: unread raid
//! fields, implausible map bounds, the tutorial's two dungeon names, and the
//! `BattleSnapshot`. Real saves are not in the repository. Inputs are the
//! upstream fixtures, or documents generated here in the *shape* of the real
//! ones with invented values (no names, no ids).

mod common;

use dd_save::Document;
use dd_save::views::{
    BattleSnapshot, BoundsReading, GameView, GridBounds, MapView, RaidView, RosterView, RunContext,
    SnapshotIssue, SnapshotStatus, UnitKey,
};

fn raid_fixtures() -> Vec<(std::path::PathBuf, Document)> {
    common::all_fixture_files()
        .into_iter()
        .filter(|p| p.file_name().unwrap() == "persist.raid.json")
        .map(|p| {
            let d = Document::read(&p).unwrap();
            (p, d)
        })
        .collect()
}

// ---------------------------------------------------------------- raid fields

#[test]
fn every_top_level_raid_field_is_modelled_or_explicitly_listed_as_unmodelled() {
    let fixtures = raid_fixtures();
    assert_eq!(fixtures.len(), 6);
    for (path, doc) in &fixtures {
        let raid = RaidView::new(doc).unwrap();
        assert_eq!(
            raid.unlisted_top_level_fields(),
            Vec::<&str>::new(),
            "{path:?}: a raid field is neither modelled nor listed; add it"
        );
        if let Some(battle) = raid.battle() {
            assert_eq!(
                battle.unlisted_fields(),
                Vec::<&str>::new(),
                "{path:?}: a battle field is neither modelled nor listed"
            );
        }
    }
    // The two lists must not overlap, or "unmodelled" would be a lie.
    for f in RaidView::UNMODELLED_TOP_LEVEL_FIELDS {
        assert!(!RaidView::MODELLED_TOP_LEVEL_FIELDS.contains(f), "{f}");
    }
}

#[test]
fn a_new_top_level_field_shows_up_as_unlisted() {
    let doc = Document::from_bytes(
        b"{\"inbattle\": false, \"brand_new_field\": 1, \"loot\": {}, \"version\": 3}",
    )
    .unwrap();
    let raid = RaidView::new(&doc).unwrap();
    assert_eq!(raid.unlisted_top_level_fields(), ["brand_new_field"]);
}

#[test]
fn the_formerly_unread_raid_fields_have_typed_accessors() {
    let doc = common::fixture("profile1", "persist.raid.json");
    let raid = RaidView::new(&doc).unwrap();
    assert!(raid.version().is_some());
    assert!(raid.start_elapsed_time().is_some());
    assert_eq!(raid.teleported(), Some(false));
    assert_eq!(raid.ambush_start_torchlight(), Some(0.0));
    assert_eq!(raid.shard_consume_percent(), None, "absent in this build");
    assert!(raid.last_room_id().is_some());
    let doorway = raid.in_doorway().expect("in_doorway");
    assert!(doorway.area_to.is_some() && doorway.implied.is_some());
    assert!(raid.has_mash_data().is_some());
    assert!(raid.mash_valid_additional_entry_indexes().is_some());
    assert!(raid.boss_last_blow_hero_guid().is_some());
    assert!(raid.ancestor_narration_index().is_some());
    assert!(raid.number_of_flashbacks().is_some());
    assert!(raid.raid_finish_quirk_monster_class_ids().is_some());
    let camp = raid.camp().expect("camp");
    assert!(camp.phase().is_some() && camp.camping_skill_points().is_some());
    // Added by a later build: absent here, so None rather than a default.
    assert_eq!(camp.camp_finish_flashback_class_id(), None);
    // Unmodelled blocks stay reachable.
    assert!(raid.raw().object("stat_database").is_some());
    assert!(raid.raw().object("loot").is_some());

    let battle = raid.battle().unwrap();
    assert!(battle.monster_actor_guid_offset().is_some());
    assert!(battle.previous_stall_accelerated().is_some());
    assert!(battle.flashback_class_id().is_some());
    assert!(battle.consecutive_monster_crits().is_some());
    assert!(battle.consecutive_monster_dodges().is_some());
    assert!(battle.current_hero_consecutive_miss_acc_buff().is_some());
}

#[test]
fn wave_logic_is_listed_and_the_shard_percent_reads_where_present() {
    let doc = common::fixture("quirk_monster_class_ids", "persist.raid.json");
    let raid = RaidView::new(&doc).unwrap();
    assert!(raid.raw().get("wave_logic").is_some());
    assert_eq!(raid.shard_consume_percent(), Some(0.4));
    assert!(raid.unlisted_top_level_fields().is_empty());
}

#[test]
fn mistyped_raid_fields_read_as_none() {
    let doc = Document::from_bytes(
        b"{\"teleported\": 5, \"camp\": 3, \"in_doorway\": \"x\", \"last_room_id\": true}",
    )
    .unwrap();
    let raid = RaidView::new(&doc).unwrap();
    assert_eq!(raid.teleported(), None);
    assert!(raid.camp().is_none());
    assert!(raid.in_doorway().is_none());
    assert_eq!(raid.last_room_id(), None);
}

// ------------------------------------------------------------------ map bounds

#[test]
fn valid_bounds_are_returned_and_equal_the_tile_extent() {
    let doc = common::fixture("profile1", "persist.map.json");
    let map = MapView::new(&doc).unwrap();
    let expected = GridBounds {
        min_x: -9,
        max_x: 9,
        min_y: -6,
        max_y: 7,
    };
    assert_eq!(map.bounds_reading(), BoundsReading::Valid(expected));
    assert_eq!(map.grid_bounds(), Some(expected));
    assert_eq!((expected.width(), expected.height()), (19, 14));
    // The stored bounds are exactly the extent of the tile positions.
    assert_eq!(map.tile_extent(), Some(expected));
}

/// The real tutorial map of build 28385 stores 16 bytes of ASCII text in
/// `map.bounds`. Reproduce that in a copy of an upstream fixture by overwriting
/// the four floats in memory (same length, so every offset stays valid).
fn map_with_text_in_bounds() -> Vec<u8> {
    let mut bytes = std::fs::read(common::fixture_path("profile1", "persist.map.json")).unwrap();
    let mut pattern = Vec::new();
    for f in [-9.0f32, 9.0, -6.0, 7.0] {
        pattern.extend_from_slice(&f.to_le_bytes());
    }
    let at = bytes
        .windows(pattern.len())
        .position(|w| w == pattern.as_slice())
        .expect("bounds bytes in the fixture");
    assert_eq!(
        bytes
            .windows(pattern.len())
            .filter(|w| *w == pattern.as_slice())
            .count(),
        1,
        "pattern must be unique"
    );
    bytes[at..at + 16].copy_from_slice(b",,\r\n,,Item Inter");
    bytes
}

#[test]
fn text_bytes_in_the_bounds_decode_faithfully_but_are_not_valid_bounds() {
    let doc = Document::from_bytes(&map_with_text_in_bounds()).unwrap();
    let map = MapView::new(&doc).unwrap();
    // The decoder is faithful: four floats made of the text bytes.
    let raw = map.bounds().expect("four decoded floats");
    assert_eq!(raw.len(), 4);
    assert_eq!(raw[0].to_bits(), u32::from_le_bytes(*b",,\r\n"));
    // ... which are not plausible grid bounds, and are reported as such.
    assert_eq!(map.bounds_reading(), BoundsReading::Implausible);
    assert_eq!(map.grid_bounds(), None);
    // The tiles still give the extent.
    assert!(map.tile_extent().is_some());
}

#[test]
fn the_dump_never_prints_garbage_bounds() {
    let bytes = map_with_text_in_bounds();
    let doc = Document::from_bytes(&bytes).unwrap();
    let summary =
        dd_save::redact::redacted_summary(&doc, Some(&dd_save::SaveKind::Map), bytes.len());
    assert!(
        summary.contains("bounds=implausible(not printed)"),
        "{summary}"
    );
    assert!(!summary.contains("e-33") && !summary.contains("e31") && !summary.contains("Item"));
    assert!(summary.contains("tile_extent=[-9, 9, -6, 7]"), "{summary}");
    // And a normal map prints its bounds.
    let ok = common::fixture("profile1", "persist.map.json");
    let summary = dd_save::redact::redacted_summary(&ok, Some(&dd_save::SaveKind::Map), 0);
    assert!(summary.contains("bounds=valid[-9, 9, -6, 7]"), "{summary}");
}

#[test]
fn bounds_validation_rejects_every_implausible_shape() {
    let reading = |json: &str| {
        let doc = Document::from_bytes(format!("{{\"map\": {{\"bounds\": {json}}}}}").as_bytes())
            .unwrap();
        MapView::new(&doc).unwrap().bounds_reading()
    };
    assert_eq!(
        reading("[-3.0, 3.0, -2.0, 2.0]"),
        BoundsReading::Valid(GridBounds {
            min_x: -3,
            max_x: 3,
            min_y: -2,
            max_y: 2
        })
    );
    for bad in [
        "[-3.0, 3.0, -2.0, 2.5]", // not whole
        "[3.0, -3.0, -2.0, 2.0]", // min > max
        "[0.5, 1.0, 1.0, 2.0]",
        "[-9999.0, 9.0, -6.0, 7.0]", // out of range
        "[1.0, 2.0, 3.0]",           // wrong length
        "[1.0, 2.0, 3.0, 4.0, 5.0]",
    ] {
        assert_eq!(reading(bad), BoundsReading::Implausible, "{bad}");
    }
    // Integers (not a float array) and a missing field are not bounds either.
    assert_eq!(reading("[1, 2, 3, 4]"), BoundsReading::Missing);
    let doc = Document::from_bytes(b"{\"map\": {}}").unwrap();
    assert_eq!(
        MapView::new(&doc).unwrap().bounds_reading(),
        BoundsReading::Missing
    );
}

// ------------------------------------------------------------- tutorial context

/// A raid in the shape of the tutorial run of build 28385 (invented numbers).
fn tutorial_raid() -> Document {
    Document::from_bytes(
        br#"{
        "version": 40993,
        "raid_instance": {"id": "tutorial", "is_plot_quest": true, "type": "explore", "dungeon": "weald",
                          "difficulty": 1, "length": 1, "goal_ids": ["tutorial_final_room"]},
        "in_area": 1097822066, "start_elapsed_time": 0, "teleported": false,
        "torchlight": 1120403456, "ambush_start_torchlight": 0, "areatile": 1,
        "last_room_id": 1097822066,
        "in_doorway": {"area_to": 1701736302, "tile_to": 0, "implied": true},
        "party": {"heroes": [1, 2]}, "camp": {"phase": 0, "camping_skill_points": 0, "camp_finish_flashback_class_id": 0},
        "inbattle": false, "has_mash_data": true, "mash": {"valid_additional_mash_entry_indexes": []},
        "boss_last_blow_hero_guid": 0, "ancestor_narration_index": 0, "number_of_flashbacks": 0,
        "raid_finish_quirk_monster_class_ids": [], "stat_database": {}, "loot": {},
        "combat_start_turn_act_out_counts": {}
    }"#,
    )
    .unwrap()
}

fn tutorial_game() -> Document {
    Document::from_bytes(
        br#"{"version": 2, "inraid": true, "raiddungeon": "tutorial", "game_mode": "bloodmoon",
            "dlc": [{"name": "musketeer", "source": "dlc"}]}"#,
    )
    .unwrap()
}

#[test]
fn the_tutorial_reports_both_dungeon_names_and_the_game_mode_separately() {
    let raid_doc = tutorial_raid();
    let game_doc = tutorial_game();
    let raid = RaidView::new(&raid_doc).unwrap();
    let game = GameView::new(&game_doc).unwrap();

    // Each file keeps its own word.
    assert_eq!(raid.dungeon(), Some("weald"));
    assert_eq!(game.raid_dungeon(), Some("tutorial"));
    assert_eq!(game.game_mode(), Some("bloodmoon"));
    assert_eq!(raid.quest_id(), Some("tutorial"));
    assert_eq!(raid.is_plot_quest(), Some(true));
    assert_eq!(raid.is_tutorial(), Some(true));
    assert_eq!(game.raid_is_tutorial(), Some(true));
    assert_eq!(
        raid.camp().unwrap().camp_finish_flashback_class_id(),
        Some(0)
    );
    assert_eq!(raid.version(), Some(40993));

    let ctx = RunContext::new(&raid, &game);
    assert_eq!(ctx.environment_dungeon, Some("weald"));
    assert_eq!(ctx.game_raid_dungeon, Some("tutorial"));
    assert_eq!(ctx.dungeon_names_differ(), Some(true));
    assert_eq!(ctx.game_says_tutorial(), Some(true));
    assert_eq!(ctx.is_tutorial, Some(true));
    assert_eq!(ctx.profile_game_mode, Some("bloodmoon"));
    assert_eq!(ctx.in_raid, Some(true));
    assert!(raid.unlisted_top_level_fields().is_empty());
}

#[test]
fn a_generated_quest_has_one_dungeon_name_and_is_not_the_tutorial() {
    // The upstream pair with both files: generated quest in the warrens.
    let raid_doc = common::fixture("profile1", "persist.raid.json");
    let game_doc = common::fixture("profile1", "persist.game.json");
    let raid = RaidView::new(&raid_doc).unwrap();
    let game = GameView::new(&game_doc).unwrap();
    let ctx = RunContext::new(&raid, &game);
    assert_eq!(ctx.environment_dungeon, Some("warrens"));
    assert_eq!(ctx.dungeon_names_differ(), Some(false));
    assert_eq!(ctx.is_tutorial, Some(false));
    assert_eq!(ctx.game_says_tutorial(), Some(false));
    assert_eq!(ctx.is_plot_quest, Some(false));
    assert_eq!(ctx.profile_game_mode, Some("radiant"));
    // A plot quest is not the tutorial.
    let plot = common::fixture("otherFiles", "persist.raid.json");
    let plot = RaidView::new(&plot).unwrap();
    assert_eq!(plot.is_plot_quest(), Some(true));
    assert_eq!(plot.is_tutorial(), Some(false));
}

#[test]
fn unreadable_identity_fields_stay_none() {
    let empty = Document::from_bytes(b"{}").unwrap();
    let raid = RaidView::new(&empty).unwrap();
    let game = GameView::new(&empty).unwrap();
    let ctx = RunContext::new(&raid, &game);
    assert_eq!(ctx.is_tutorial, None);
    assert_eq!(ctx.dungeon_names_differ(), None);
    assert_eq!(ctx.game_says_tutorial(), None);
}

// ---------------------------------------------------------------- BattleSnapshot

#[test]
fn snapshot_of_a_live_battle_joins_raid_and_roster() {
    let raid_doc = common::fixture("profile1", "persist.raid.json");
    let roster_doc = common::fixture("profile1", "persist.roster.json");
    let raid = RaidView::new(&raid_doc).unwrap();
    let roster = RosterView::new(&roster_doc).unwrap();
    let snap =
        BattleSnapshot::new(&raid, Some(&roster)).with_builds(raid_doc.build(), roster_doc.build());

    assert_eq!(snap.status, SnapshotStatus::Live);
    assert!(snap.is_live());
    assert_eq!(snap.round, Some(1));
    assert_eq!(snap.current_turn, Some(0));
    assert_eq!(snap.raid_build, Some(23941));
    assert!(snap.issues.is_empty(), "{:?}", snap.issues);

    // Heroes: party order, rank = place, hp/stress from the roster.
    let guids: Vec<_> = snap.heroes.iter().map(|h| h.guid).collect();
    assert_eq!(guids, [15, 51, 24, 14]);
    let ranks: Vec<_> = snap.heroes.iter().map(|h| h.rank).collect();
    assert_eq!(ranks, [Some(1), Some(2), Some(3), Some(4)]);
    let hp: Vec<_> = snap.heroes.iter().map(|h| h.hp.unwrap()).collect();
    assert_eq!(hp, [35.0, 18.3, 20.0, 24.0]);
    assert!(
        snap.heroes
            .iter()
            .all(|h| h.stress.is_some() && h.in_roster)
    );
    assert_eq!(snap.heroes[0].class_id.as_deref(), Some("leper"));
    // Equipment ranks and equipped skills (with their levels) for the Brain.
    assert!(
        snap.heroes
            .iter()
            .all(|h| h.weapon_rank.is_some() && h.armour_rank.is_some())
    );
    assert!(snap.heroes.iter().all(|h| {
        !h.combat_skills.is_empty()
            && h.combat_skills
                .iter()
                .all(|(id, lvl)| !id.is_empty() && lvl.is_some())
    }));
    // The abomination lists its beast-form skills too (7 here).
    assert_eq!(snap.heroes[2].combat_skills.len(), 7);
    assert!(snap.heroes.iter().all(|h| h.initiative.is_some()));

    // Enemies: ids, hp, ranks, guids matching the initiative list.
    assert_eq!(snap.enemies.len(), 4);
    assert!(
        snap.enemies
            .iter()
            .all(|e| e.monster_class.as_deref() == Some("maggot_A") && e.hp.is_some())
    );
    assert_eq!(
        snap.enemies.iter().map(|e| e.rank).collect::<Vec<_>>(),
        [Some(1), Some(2), Some(3), Some(4)]
    );
    assert!(
        snap.enemies
            .iter()
            .all(|e| e.battle_guid.is_some() && e.initiative.is_some())
    );
    assert_eq!(snap.enemies_with_positive_hp().count(), 4);

    // Initiative: stored order is heroes then monsters; by_value is sorted.
    assert_eq!(snap.initiative.len(), 8);
    assert!(matches!(snap.initiative[0].unit, UnitKey::Hero(_)));
    assert!(matches!(snap.initiative[4].unit, UnitKey::Enemy(_)));
    let sorted = snap.initiative_by_value();
    let values: Vec<f32> = sorted.iter().map(|s| s.value.unwrap()).collect();
    assert!(values.windows(2).all(|w| w[0] >= w[1]), "{values:?}");

    // Two snapshots of the same files are equal (a HUD can skip repaints).
    assert_eq!(
        snap,
        BattleSnapshot::new(&raid, Some(&roster)).with_builds(raid_doc.build(), roster_doc.build())
    );
}

#[test]
fn snapshot_without_a_matching_roster_reports_issues_and_invents_nothing() {
    let raid_doc = common::fixture("skillCooldownValues", "persist.raid.json");
    let roster_doc = common::fixture("profile1", "persist.roster.json"); // other profile
    let raid = RaidView::new(&raid_doc).unwrap();
    let roster = RosterView::new(&roster_doc).unwrap();
    let snap = BattleSnapshot::new(&raid, Some(&roster));
    assert_eq!(snap.heroes.len(), 4);
    let missing: Vec<_> = snap
        .issues
        .iter()
        .filter_map(|i| match i {
            SnapshotIssue::HeroNotInRoster(g) => Some(*g),
            _ => None,
        })
        .collect();
    assert_eq!(missing, [336, 119, 875]);
    let unmatched = snap.heroes.iter().find(|h| h.guid == 336).unwrap();
    assert!(!unmatched.in_roster);
    assert_eq!(
        (
            unmatched.hp,
            unmatched.stress,
            unmatched.class_id.as_deref()
        ),
        (None, None, None)
    );
    // Enemy data comes from the raid alone and is intact.
    assert_eq!(snap.enemies.len(), 4);
    assert_eq!(
        snap.enemies[0].monster_class.as_deref(),
        Some("totem_attack_D")
    );
    assert_eq!(snap.enemies[0].hp, Some(50.4));
    assert_eq!(snap.enemies[1].cooldowns.as_ref().map(Vec::len), Some(1));

    // No roster at all.
    let snap = BattleSnapshot::new(&raid, None);
    assert!(snap.issues.contains(&SnapshotIssue::RosterMissing));
    assert!(snap.heroes.iter().all(|h| h.hp.is_none() && !h.in_roster));
    assert_eq!(snap.enemies.len(), 4);
}

#[test]
fn snapshot_status_tells_live_from_stale_and_absent_battles() {
    // The tutorial-shaped raid has no battle block and inbattle=false.
    let doc = tutorial_raid();
    let raid = RaidView::new(&doc).unwrap();
    let snap = BattleSnapshot::new(&raid, None);
    assert_eq!(snap.status, SnapshotStatus::NotInBattle);
    assert!(!snap.is_live());
    assert!(snap.enemies.is_empty() && snap.initiative.is_empty());
    assert_eq!(snap.round, None);
    assert_eq!(
        snap.heroes.len(),
        2,
        "the party is known outside battle too"
    );
    assert_eq!(snap.torchlight, Some(100.0));

    let status = |json: &str| {
        let doc = Document::from_bytes(json.as_bytes()).unwrap();
        let raid = RaidView::new(&doc).unwrap();
        BattleSnapshot::new(&raid, None).status
    };
    assert_eq!(
        status("{\"inbattle\": true}"),
        SnapshotStatus::InBattleWithoutBlock
    );
    assert_eq!(
        status("{\"inbattle\": false, \"battle\": {\"round\": 3}}"),
        SnapshotStatus::StaleBlock
    );
    assert_eq!(
        status("{\"inbattle\": true, \"battle\": {\"round\": 3}}"),
        SnapshotStatus::Live
    );
    assert_eq!(status("{}"), SnapshotStatus::Unknown);
    // A stale block still exposes its numbers, but is_live() is false.
    let doc = Document::from_bytes(b"{\"inbattle\": false, \"battle\": {\"round\": 3}}").unwrap();
    let raid = RaidView::new(&doc).unwrap();
    let snap = BattleSnapshot::new(&raid, None);
    assert_eq!((snap.round, snap.is_live()), (Some(3), false));
}

#[test]
fn snapshot_flags_inconsistent_initiative_lists() {
    let doc = Document::from_bytes(
        br#"{"inbattle": true, "party": {"heroes": [7]},
            "battle": {"round": 1, "currentturn": 0,
              "enemies": [{"is_hero": false, "data": {"battle_guid": 1001, "monster_class": "x_A",
                           "actor": {"current_hp": 5.5, "stunned": 0}}},
                          {"is_hero": false, "data": {"monster_class": "y_A", "actor": {}}}],
              "initiative": {"heroes": [{"roster_guid": 7, "initiative": 1090527429, "is_bonus": false},
                                        {"roster_guid": 99, "initiative": 1090527429, "is_bonus": false}],
                             "monsters": [{"battle_guid": 1001, "initiative": 1099108475, "is_bonus": false},
                                          {"battle_guid": 1001, "initiative": 1099108475, "is_bonus": false}]}}}"#,
    )
    .unwrap();
    let raid = RaidView::new(&doc).unwrap();
    let snap = BattleSnapshot::new(&raid, None);
    assert!(
        snap.issues
            .contains(&SnapshotIssue::EnemyWithoutGuid { index: 1 })
    );
    assert!(
        snap.issues
            .contains(&SnapshotIssue::InitiativeUnitUnknown(UnitKey::Hero(99)))
    );
    assert!(
        snap.issues
            .contains(&SnapshotIssue::InitiativeDuplicate(UnitKey::Enemy(1001)))
    );
    assert_eq!(snap.enemies[0].hp, Some(5.5));
    // An enemy with unreadable hp is not counted as alive.
    assert_eq!(snap.enemies[1].hp, None);
    assert_eq!(snap.enemies_with_positive_hp().count(), 1);
    // Unreadable values sort last.
    let doc = Document::from_bytes(
        br#"{"inbattle": true, "battle": {"initiative": {"heroes": [{"roster_guid": 1, "is_bonus": false},
            {"roster_guid": 2, "initiative": 1090527429}], "monsters": []}}}"#,
    )
    .unwrap();
    let raid = RaidView::new(&doc).unwrap();
    let sorted = BattleSnapshot::new(&raid, None).initiative_by_value();
    assert_eq!(sorted[0].unit, UnitKey::Hero(2));
    assert_eq!(sorted[1].value, None);
}
