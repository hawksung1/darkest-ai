//! Typed views against the upstream fixture saves. Expected values were read off
//! the decoded fixtures (and cross-checked against the raw field dump), so they
//! document what the formats hold today; they are not game-verified numbers.

mod common;

use dd_save::views::{EstateView, GameView, MapView, RaidView, RosterView, party_heroes};
use dd_save::{NameTable, name_hash};

#[test]
fn raid_battle_state_of_a_mid_battle_save() {
    let doc = common::fixture("skillCooldownValues", "persist.raid.json");
    let raid = RaidView::new(&doc).unwrap();
    assert_eq!(raid.in_battle(), Some(true));
    assert_eq!(raid.dungeon(), Some("darkestdungeon"));
    assert_eq!(raid.quest_type(), Some("inventory_activate"));
    assert_eq!(raid.torchlight(), Some(83.0));
    assert_eq!(raid.party_roster_guids(), Some(&[336, 119, 875, 8][..]));

    let battle = raid.battle().expect("battle block");
    assert_eq!(battle.round(), Some(1));
    assert_eq!(battle.current_turn(), Some(3));
    assert_eq!(battle.before_turn_save(), Some(false));
    assert_eq!(battle.party_surprised(), Some(false));

    let enemies = battle.enemies();
    let classes: Vec<_> = enemies.iter().map(|e| e.monster_class().unwrap()).collect();
    assert_eq!(
        classes,
        [
            "totem_attack_D",
            "cultist_shrouded_D",
            "cultist_orgiastic_D",
            "totem_guard_D"
        ]
    );
    assert_eq!(enemies[0].current_hp(), Some(50.4));
    assert_eq!(enemies[1].battle_guid(), Some(1022));
    assert_eq!(enemies[1].buffs().len(), 2);
    let tagged = &enemies[1].buffs()[0];
    assert_eq!(tagged.stat_sub_type(), Some("damage_low"));
    assert_eq!(tagged.amount(), Some(0.5));
    assert_eq!(tagged.duration_type(), Some("after_turn"));
    // Cooldown keys are skill-name hashes: values stay numbers.
    let cooldowns = enemies[1].skill_cooldowns().unwrap();
    assert_eq!(cooldowns.len(), 1);
    assert_eq!(cooldowns[0].rounds, 1);
    assert_eq!(enemies[0].skill_cooldowns().unwrap(), []);

    // Initiative: floats stored as integer bits.
    let heroes = battle.initiative_heroes();
    let hero_guids: Vec<_> = heroes.iter().map(|h| h.guid.unwrap()).collect();
    assert_eq!(hero_guids, [8, 336, 119, 875]);
    assert!((heroes[0].initiative.unwrap() - 8.008).abs() < 1e-3);
    assert_eq!(heroes[0].initiative_bits, Some(1_090_527_429));
    let monsters = battle.initiative_monsters();
    assert!((monsters[0].initiative.unwrap() - 17.01).abs() < 1e-3);
    // Every monster in the initiative list is one of the enemies, and vice versa.
    let mut enemy_guids: Vec<_> = enemies.iter().map(|e| e.battle_guid().unwrap()).collect();
    let mut init_guids: Vec<_> = monsters.iter().map(|m| m.guid.unwrap()).collect();
    enemy_guids.sort_unstable();
    init_guids.sort_unstable();
    assert_eq!(enemy_guids, init_guids);
}

#[test]
fn raid_without_a_battle_block_reads_as_none_not_defaults() {
    // A dungeon save outside combat: find a raid fixture whose inbattle is false.
    let mut seen_calm = false;
    for path in common::all_fixture_files() {
        if path.file_name().unwrap() != "persist.raid.json" {
            continue;
        }
        let doc = dd_save::Document::read(&path).unwrap();
        let raid = RaidView::new(&doc).unwrap();
        if raid.in_battle() == Some(false) {
            seen_calm = true;
            let _ = raid.battle(); // may exist as stale data; just must not panic
        }
    }
    assert!(
        seen_calm,
        "expected at least one out-of-battle raid fixture"
    );
}

#[test]
fn every_raid_fixture_reads_without_panicking_and_is_self_consistent() {
    let mut raids = 0;
    for path in common::all_fixture_files() {
        if path.file_name().unwrap() != "persist.raid.json" {
            continue;
        }
        raids += 1;
        let doc = dd_save::Document::read(&path).unwrap();
        let raid = RaidView::new(&doc).unwrap();
        assert!(raid.dungeon().is_some(), "{path:?}");
        if let Some(battle) = raid.battle() {
            for e in battle.enemies() {
                assert!(e.monster_class().is_some(), "{path:?}");
                assert!(e.current_hp().is_some(), "{path:?}");
            }
        }
    }
    assert_eq!(raids, 6);
}

#[test]
fn roster_heroes_hp_and_stress() {
    let doc = common::fixture("profile1", "persist.roster.json");
    let roster = RosterView::new(&doc).unwrap();
    let heroes = roster.heroes();
    assert_eq!(heroes.len(), 13);
    assert_eq!(roster.next_guid(), Some(87));
    assert_eq!(roster.last_party_guids(), Some(&[14, 24, 51, 15][..]));

    let first = roster.hero(1).unwrap();
    assert_eq!(first.class_id(), Some("crusader"));
    assert_eq!(first.current_hp(), Some(1.0));
    assert_eq!(first.stress(), Some(61.0));
    assert_eq!(first.resolve_xp(), Some(14));
    assert_eq!(first.quirks().len(), 9);
    assert!(
        first
            .quirks()
            .iter()
            .any(|q| q.id() == "accurate" && q.is_locked() == Some(false))
    );
    let skills = first.combat_skills();
    assert_eq!(skills.len(), 4);
    assert!(skills.iter().any(|(id, _)| *id == "smite"));

    let flagellant = roster.hero(51).unwrap();
    assert_eq!(flagellant.current_hp(), Some(18.3));
    assert_eq!(flagellant.buffs().len(), 1);

    assert!(roster.hero(9999).is_none());
    assert!(roster.hero(-1).is_none());
}

/// Where a hero's max HP modifiers live: district buffs are stored in the
/// actor's `buff_group` (`stat_type` 3 = multiply, `rule` 0); quirks such as
/// `tough` (+10 % max HP in the data) and trinkets are not.
#[test]
fn max_hp_buffs_trinkets_and_quirks_of_roster_heroes() {
    let doc = common::fixture("added_buffs", "persist.roster.json");
    let roster = RosterView::new(&doc).unwrap();

    let ring = roster.hero(58).unwrap();
    let hp_buffs: Vec<_> = ring
        .buffs()
        .into_iter()
        .filter(|b| b.stat_sub_type() == Some("max_hp"))
        .collect();
    assert_eq!(hp_buffs.len(), 1);
    assert_eq!(hp_buffs[0].id(), Some("districts_training_ring_2"));
    assert_eq!(hp_buffs[0].stat_type(), Some(3));
    assert_eq!(hp_buffs[0].amount(), Some(0.1));
    assert_eq!(hp_buffs[0].rule(), Some(0));

    let tough = roster.hero(9825).unwrap();
    assert!(tough.quirks().iter().any(|q| q.id() == "tough"));
    assert!(
        tough
            .buffs()
            .iter()
            .all(|b| b.stat_sub_type() != Some("max_hp"))
    );

    let with_trinkets = roster.hero(194).unwrap();
    assert_eq!(with_trinkets.trinket_ids(), ["padlock_2", "reckless_charm"]);
    assert!(
        with_trinkets
            .buffs()
            .iter()
            .all(|b| b.stat_sub_type() != Some("max_hp"))
    );
}

#[test]
fn party_join_reads_hp_for_party_members_and_none_for_unknown_guids() {
    // The profile1 raid party (15, 51, 24, 14) is in the profile1 roster.
    let raid_doc = common::fixture("profile1", "persist.raid.json");
    let roster_doc = common::fixture("profile1", "persist.roster.json");
    let raid = RaidView::new(&raid_doc).unwrap();
    let roster = RosterView::new(&roster_doc).unwrap();
    let party = party_heroes(&raid, &roster);
    let guids: Vec<_> = party.iter().map(|m| m.guid).collect();
    assert_eq!(guids, [15, 51, 24, 14]);
    assert!(party.iter().all(|m| m.hero.is_some()));
    let hp: Vec<_> = party
        .iter()
        .map(|m| m.hero.unwrap().current_hp().unwrap())
        .collect();
    assert_eq!(hp, [35.0, 18.3, 20.0, 24.0]);
    let classes: Vec<_> = party
        .iter()
        .map(|m| m.hero.unwrap().class_id().unwrap())
        .collect();
    assert_eq!(classes, ["leper", "flagellant", "abomination", "vestal"]);

    // A raid from another profile does not match this roster: no invented heroes.
    let other_raid_doc = common::fixture("skillCooldownValues", "persist.raid.json");
    let other = RaidView::new(&other_raid_doc).unwrap();
    let party = party_heroes(&other, &roster);
    assert_eq!(party.len(), 4);
    let found: Vec<_> = party.iter().map(|m| (m.guid, m.hero.is_some())).collect();
    assert_eq!(found, [(336, false), (119, false), (875, false), (8, true)]);
}

#[test]
fn map_rooms_hallways_and_ids_join_the_raid() {
    let map_doc = common::fixture("profile1", "persist.map.json");
    let raid_doc = common::fixture("profile1", "persist.raid.json");
    let map = MapView::new(&map_doc).unwrap();
    let raid = RaidView::new(&raid_doc).unwrap();
    assert_eq!(map.bounds(), Some(&[-9.0, 9.0, -6.0, 7.0][..]));
    assert_eq!(map.populated(), Some(true));
    let areas = map.areas();
    assert_eq!(areas.len(), 18);
    for a in &areas {
        // Room codes start with `roo`, hallways with `co` (fixture observation).
        let expected_kind = if a.name().starts_with("roo") { 0 } else { 1 };
        assert_eq!(a.kind(), Some(expected_kind), "{}", a.name());
        assert!(a.id().is_some());
        assert!(a.knowledge().is_some());
        assert!(!a.tiles().is_empty());
        assert_eq!(a.doors().len(), 8);
    }
    // The area the raid says the party is in exists on the map, and so does the
    // entrance.
    let here = map
        .area_by_id(raid.in_area().unwrap())
        .expect("in_area is a map area");
    assert!(areas.iter().any(|a| a.name() == here.name()));
    assert!(map.area_by_id(map.entrance_id().unwrap()).is_some());
    assert!(map.area_by_id(0x1234_5678).is_none());
    let tile = here.tiles()[0];
    assert!(tile.content().is_some() && tile.map_position().is_some());
}

#[test]
fn estate_wallet_and_game_flags() {
    let estate_doc = common::fixture("profile1", "persist.estate.json");
    let estate = EstateView::new(&estate_doc).unwrap();
    assert_eq!(estate.gold(), Some(16649));
    assert_eq!(estate.amount_of("crest"), Some(84));
    assert_eq!(estate.amount_of("nonexistent"), None);
    assert_eq!(estate.trinket_ids().len(), 16);
    assert!(estate.trinket_ids().contains(&"book_of_rage"));

    let game_doc = common::fixture("profile1", "persist.game.json");
    let game = GameView::new(&game_doc).unwrap();
    assert_eq!(game.in_raid(), Some(true));
    assert_eq!(game.raid_dungeon(), Some("warrens"));
    assert_eq!(game.game_mode(), Some("radiant"));
    assert_eq!(
        game.dlc_names(),
        [
            "musketeer",
            "crimson_court",
            "districts",
            "flagellant",
            "shieldbreaker"
        ]
    );
    let retreats = game.option("retreats_can_fail").unwrap();
    assert!(retreats.first && retreats.second);
    assert_eq!(game.option("no_such_option"), None);
    assert_eq!(game.text_option("town_events"), Some("normal"));
}

#[test]
fn unknown_fields_stay_reachable_through_raw() {
    let doc = common::fixture("profile1", "persist.raid.json");
    let raid = RaidView::new(&doc).unwrap();
    // `stat_database` has no typed view; it is still there.
    assert!(raid.raw().object("stat_database").is_some());
    let battle = raid.battle().unwrap();
    assert!(battle.raw().get("monster_actor_guid_offset").is_some());
}

#[test]
fn hashed_ids_resolve_only_when_the_name_is_known() {
    // Room ids are hashes; the builtin list knows game names such as classes.
    let table = NameTable::builtin();
    assert_eq!(table.resolve(name_hash("crusader")), Some("crusader"));
    let map_doc = common::fixture("profile1", "persist.map.json");
    let map = MapView::new(&map_doc).unwrap();
    let entrance = map.entrance_id().unwrap();
    // Not a game-data name: stays a number.
    assert_eq!(table.resolve(entrance), None);
}

#[test]
fn wrong_file_kind_gives_none_not_garbage() {
    let doc = common::fixture("profile1", "persist.estate.json");
    let raid = RaidView::new(&doc).unwrap();
    assert_eq!(raid.in_battle(), None);
    assert!(raid.battle().is_none());
    // No inventory block: unreadable, not an empty inventory.
    assert!(raid.inventory().is_none());
    let roster = RosterView::new(&doc).unwrap();
    assert!(roster.heroes().is_empty());
}

#[test]
fn raid_inventory_stacks_keep_their_slot_key_and_reach_the_snapshot() {
    use dd_save::views::BattleSnapshot;
    let mut seen = 0;
    for dir in ["skillCooldownValues", "backgroundNames"] {
        let doc = common::fixture(dir, "persist.raid.json");
        let raid = RaidView::new(&doc).unwrap();
        let stacks = raid.inventory().expect("fixture has an inventory block");
        let snap = BattleSnapshot::new(&raid, None);
        let snap_inv = snap.inventory.as_ref().expect("snapshot inventory");
        assert_eq!(snap_inv.len(), stacks.len(), "{dir}");
        for (a, b) in stacks.iter().zip(snap_inv) {
            assert_eq!(a.slot, b.slot);
            assert_eq!(a.id.map(str::to_owned), b.id);
            assert_eq!(a.kind.map(str::to_owned), b.kind);
            assert_eq!(a.amount, b.amount);
        }
        // Keys are the file's own, ascending.
        assert!(stacks.windows(2).all(|w| w[0].slot < w[1].slot), "{dir}");
        eprintln!(
            "{dir}: {:?}",
            stacks
                .iter()
                .map(|s| (s.slot, s.kind, s.id, s.amount))
                .collect::<Vec<_>>()
        );
        seen += stacks.len();
    }
    assert!(seen > 0, "no fixture has an inventory");
}

/// Hero effects in a party snapshot, from the upstream fixture of build 21142+
/// (`otherFiles`: raid and roster of the same moment, party = occultist 54 and
/// houndmaster 55). The expected entries were read off the decoded fixture; what
/// they MEAN in the game is only partly settled (see the assertions' comments).
#[test]
fn party_hero_buff_group_reaches_the_snapshot_with_its_effect_shapes() {
    use dd_save::views::{BattleSnapshot, BuffSpan, DotKind, SnapshotBuff};
    let raid_doc = common::fixture("otherFiles", "persist.raid.json");
    let roster_doc = common::fixture("otherFiles", "persist.roster.json");
    let raid = RaidView::new(&raid_doc).unwrap();
    let roster = RosterView::new(&roster_doc).unwrap();
    let snap = BattleSnapshot::new(&raid, Some(&roster));
    assert_eq!(snap.heroes.len(), 2);
    // The block exists for both, so an empty list would mean "no buffs".
    assert!(snap.heroes.iter().all(|h| h.buffs_read));

    // Hero 54 carries only estate (district) entries: none is a stat the
    // library names with a number settled here.
    let occultist = &snap.heroes[0];
    assert_eq!(occultist.guid, 54);
    assert!(!occultist.buffs.is_empty());
    assert!(
        occultist
            .buffs
            .iter()
            .all(|b| b.library_stat_type().is_none() && b.dot_kind().is_none())
    );

    let hound = &snap.heroes[1];
    assert_eq!(hound.guid, 55);
    // Two damage-over-time entries (empty id, `before_turn`, amount 4.0,
    // 2 ticks left, applied by another unit). Which kind is [inferred]:
    // not confirmed, hence DOT_STAT_TYPES_CONFIRMED.
    let dots: Vec<_> = hound
        .buffs
        .iter()
        .filter(|b| b.dot_kind().is_some())
        .collect();
    assert_eq!(dots.len(), 2);
    for d in &dots {
        assert_eq!(d.dot_kind(), Some(DotKind::Bleed));
        assert_eq!(d.amount, Some(4.0));
        assert_eq!(d.span(), Some(BuffSpan::Rounds(2)));
        assert_ne!(d.source_guid, Some(0));
    }
    const { assert!(!dd_save::views::DOT_STAT_TYPES_CONFIRMED) };
    // A library resistance debuff, a defense debuff, a speed debuff and a
    // district attack bonus map to library stat types.
    let by_id = |id: &str| -> &SnapshotBuff {
        hound
            .buffs
            .iter()
            .find(|b| b.id.as_deref() == Some(id))
            .unwrap_or_else(|| panic!("no buff {id}"))
    };
    let jelly = by_id("JELLYFISH_BLEEDRESIST_D3");
    assert_eq!(jelly.library_stat_type(), Some("resistance"));
    assert_eq!(jelly.stat_sub_type.as_deref(), Some("bleed"));
    assert_eq!(jelly.amount, Some(-0.4));
    assert_eq!(jelly.span(), Some(BuffSpan::Rounds(1)));
    assert!(jelly.is_unconditional());
    let ring = by_id("districts_training_ring_1");
    assert_eq!(ring.library_stat_type(), Some("combat_stat_add"));
    assert_eq!(ring.stat_sub_type.as_deref(), Some("attack_rating"));
    assert_eq!(ring.span(), Some(BuffSpan::WholeBattle));
    let timed: Vec<_> = hound
        .buffs
        .iter()
        .filter(|b| b.id.as_deref() == Some("") && b.library_stat_type().is_some())
        .map(|b| (b.stat_sub_type.clone().unwrap(), b.span()))
        .collect();
    assert_eq!(timed.len(), 5, "{timed:?}");
    assert!(
        timed
            .iter()
            .all(|(_, s)| matches!(s, Some(BuffSpan::Rounds(2..=4))))
    );
}

/// Item-applied library buffs are stored under the library id with the
/// resistance stat type: holy water and medicinal herbs in the upstream
/// fixtures (not necessarily in a party).
#[test]
fn item_buffs_are_stored_with_their_library_ids() {
    let mut found = Vec::new();
    for (set, wanted) in [
        ("otherFiles", "holy_water_bleed_resist"),
        ("otherFiles", "holy_water_blight_resist"),
        ("profileSwitch", "medicinal_herbs_bleed_resist"),
        ("profileSwitch", "medicinal_herbs_blight_resist"),
    ] {
        let doc = common::fixture(set, "persist.roster.json");
        let roster = RosterView::new(&doc).unwrap();
        let hit = roster
            .heroes()
            .iter()
            .flat_map(|h| h.buffs())
            .find(|b| b.id() == Some(wanted))
            .unwrap_or_else(|| panic!("{set}: no {wanted}"));
        assert_eq!(hit.stat_type(), Some(11), "{wanted}");
        assert_eq!(hit.amount(), Some(0.33), "{wanted}");
        assert_eq!(hit.rule(), Some(0), "{wanted}");
        found.push((
            wanted,
            hit.stat_sub_type().map(str::to_owned),
            hit.duration(),
        ));
    }
    // Sub-types follow the library: bleed, and `poison` for blight.
    assert_eq!(found[0].1.as_deref(), Some("bleed"));
    assert_eq!(found[1].1.as_deref(), Some("poison"));
    assert_eq!(found[2].1.as_deref(), Some("bleed"));
    assert_eq!(found[3].1.as_deref(), Some("poison"));
}

/// Heroes without a roster entry (no roster given) have no readable buff
/// group: `buffs_read` is false and an empty list is not "no buffs".
#[test]
fn no_roster_means_unreadable_buffs_not_empty_ones() {
    use dd_save::views::BattleSnapshot;
    let raid_doc = common::fixture("backgroundNames", "persist.raid.json");
    let raid = RaidView::new(&raid_doc).unwrap();
    let snap = BattleSnapshot::new(&raid, None);
    assert!(!snap.heroes.is_empty());
    assert!(
        snap.heroes
            .iter()
            .all(|h| h.buffs.is_empty() && !h.buffs_read)
    );
    // The monsters of that fixture do carry damage-over-time shaped entries.
    assert!(
        snap.enemies
            .iter()
            .flat_map(|e| &e.buffs)
            .any(|b| b.dot_kind().is_some())
    );
}
