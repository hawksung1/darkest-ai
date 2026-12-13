//! The redacted, shareable summary of a decoded save (`dd-save-dump`).
//!
//! The summary is meant to be pasted into a bug report or a research note, so it
//! must never contain the player's hero names, estate name, Steam account id or
//! file-system paths. How that is enforced:
//!
//! * Text values are never printed generically. Only fields that hold game ids
//!   (hero class, monster class, dungeon, quest type, buff and quirk ids,
//!   wallet currencies, DLC ids) are printed, and each id still passes
//!   [`safe_id`], which rejects anything that is not a short ASCII identifier
//!   and anything with a long digit run (a Steam id or account id).
//! * Field names are printed only at the top level, and also pass [`safe_id`]
//!   (a name with other characters becomes `<name>`).
//! * Player-text accessors (`player_name`, `player_estate_name`) are not called
//!   here.
//! * The input path is not part of the output; only a file name of the form
//!   `persist.<id>.json` is echoed.
//!
//! * The numbers that are printed are game state and save-internal counters
//!   (hero and battle guids, round numbers, hp). The banner says so.
//!
//! `tests/dump_redaction.rs` checks the summary of every fixture against all the
//! player text found in it: every word of the summary that also occurs as a
//! text value in the save must be one of the game ids the dump is allowed to
//! print, a field name, or a fixed label.

use std::fmt::Write as _;

use crate::dson::{Document, Node, Value};
use crate::folder::SaveKind;
use crate::views::{
    BoundsReading, EstateView, GameView, LoadingScreenView, MapView, RaidView, RosterView,
    UpgradesView,
};

/// Longest run of ASCII digits allowed in a printed id. Steam account ids have
/// up to 10 digits and Steam ids 17, and nothing the game names has more than a
/// few, so longer runs are never echoed.
pub const MAX_DIGIT_RUN: usize = 7;

/// An id that is safe to print: 1 to 48 characters from `[A-Za-z0-9_-]`, with
/// no run of more than [`MAX_DIGIT_RUN`] digits (so a Steam id used as a file
/// or field name does not slip through).
pub fn safe_id(text: &str) -> Option<&str> {
    let charset_ok = !text.is_empty()
        && text.len() <= 48
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    let longest_digit_run = text
        .split(|c: char| !c.is_ascii_digit())
        .map(str::len)
        .max()
        .unwrap_or(0);
    (charset_ok && longest_digit_run <= MAX_DIGIT_RUN).then_some(text)
}

fn id(text: Option<&str>) -> String {
    match text {
        None => "-".to_owned(),
        Some("") => "(empty)".to_owned(),
        Some(t) => safe_id(t).unwrap_or("<redacted>").to_owned(),
    }
}

fn num<T: std::fmt::Display>(value: Option<T>) -> String {
    value.map_or_else(|| "-".to_owned(), |v| v.to_string())
}

fn flt(value: Option<f32>) -> String {
    value.map_or_else(|| "-".to_owned(), |v| format!("{v:.3}"))
}

/// Guess the kind of a decoded document from its shape (used when the file name
/// does not say).
pub fn sniff_kind(doc: &Document) -> Option<SaveKind> {
    let root = doc.root_object()?;
    let payload = root.object("data").unwrap_or(root);
    if payload.get("purchases").is_some() {
        Some(SaveKind::Upgrades)
    } else if payload.get("background_texture_path").is_some() {
        Some(SaveKind::LoadingScreen)
    } else if root.get("raid_instance").is_some() || root.get("battle").is_some() {
        Some(SaveKind::Raid)
    } else if root.get("heroes").is_some() && root.get("nextGuid").is_some() {
        Some(SaveKind::Roster)
    } else if root.get("map").is_some() {
        Some(SaveKind::Map)
    } else if root.get("wallet").is_some() {
        Some(SaveKind::Estate)
    } else if root.get("inraid").is_some() {
        Some(SaveKind::Game)
    } else {
        None
    }
}

/// The file name to echo, or `None` if it is not a plain `persist.<id>.json`.
pub fn echoable_file_name(name: &str) -> Option<&str> {
    let stem = name
        .strip_prefix(crate::SAVE_FILE_PREFIX)?
        .strip_suffix(".json")?;
    safe_id(stem).map(|_| name)
}

/// Build the redacted summary.
pub fn redacted_summary(doc: &Document, kind: Option<&SaveKind>, byte_len: usize) -> String {
    let mut out = String::new();
    let sniffed;
    let kind = match kind {
        Some(SaveKind::Other(_)) | None => {
            sniffed = sniff_kind(doc);
            sniffed.as_ref().or(kind)
        }
        k => k,
    };
    let _ = writeln!(
        out,
        "dd-save-dump: redacted summary (no player names, no Steam ids, no paths; save-internal guids are shown)"
    );
    let _ = writeln!(
        out,
        "kind: {}",
        kind.map_or("unknown".to_owned(), |k| id(Some(k.stem())))
    );
    let _ = writeln!(out, "bytes: {byte_len}");
    let _ = writeln!(out, "format: {}", doc.format().label());
    let _ = writeln!(out, "game build in header: {}", num(doc.build()));
    let stats = doc.stats();
    let _ = writeln!(
        out,
        "fields: {}  objects: {}  embedded files: {}  max depth: {}  text values: {} (not printed)",
        stats.fields, stats.objects, stats.embedded_files, stats.max_depth, stats.strings
    );
    let types: Vec<String> = stats
        .by_type
        .iter()
        .map(|(t, n)| format!("{t}={n}"))
        .collect();
    let _ = writeln!(out, "types: {}", types.join(" "));
    top_level(&mut out, doc);
    match kind {
        Some(SaveKind::Raid) => raid_section(&mut out, doc),
        Some(SaveKind::Roster) => roster_section(&mut out, doc),
        Some(SaveKind::Map) => map_section(&mut out, doc),
        Some(SaveKind::Estate) => estate_section(&mut out, doc),
        Some(SaveKind::Game) => game_section(&mut out, doc),
        Some(SaveKind::Upgrades) => upgrades_section(&mut out, doc),
        Some(SaveKind::LoadingScreen) => loading_screen_section(&mut out, doc),
        _ => {}
    }
    out
}

fn describe(node: &Node) -> String {
    let name = safe_id(&node.name).unwrap_or("<name>");
    match &node.value {
        Value::Object(o) => format!("{name}: object ({} fields)", o.len()),
        other => format!("{name}: {}", other.type_name()),
    }
}

fn top_level(out: &mut String, doc: &Document) {
    let Some(root) = doc.root_object() else {
        let _ = writeln!(out, "root: not an object");
        return;
    };
    let _ = writeln!(out, "top-level fields ({}):", root.len());
    for node in root.nodes().iter().take(64) {
        let _ = writeln!(out, "  {}", describe(node));
    }
    if root.len() > 64 {
        let _ = writeln!(out, "  ... {} more", root.len() - 64);
    }
}

fn raid_section(out: &mut String, doc: &Document) {
    let Ok(raid) = RaidView::new(doc) else { return };
    let _ = writeln!(out, "-- raid --");
    let _ = writeln!(
        out,
        "in_battle={} dungeon={} quest_type={} difficulty={} length={} torchlight={}",
        num(raid.in_battle()),
        id(raid.dungeon()),
        id(raid.quest_type()),
        num(raid.difficulty()),
        num(raid.length()),
        flt(raid.torchlight()),
    );
    let _ = writeln!(
        out,
        "quest_id={} is_plot_quest={} is_tutorial={}",
        id(raid.quest_id()),
        num(raid.is_plot_quest()),
        num(raid.is_tutorial()),
    );
    let unlisted = raid.unlisted_top_level_fields();
    let _ = writeln!(
        out,
        "top-level fields neither modelled nor listed as unmodelled: {}",
        unlisted.len()
    );
    let _ = writeln!(out, "party roster guids: {:?}", raid.party_roster_guids());
    let _ = writeln!(
        out,
        "inventory stacks: {}",
        raid.inventory()
            .map_or_else(|| "unreadable".to_owned(), |v| v.len().to_string())
    );
    let Some(battle) = raid.battle() else {
        let _ = writeln!(out, "battle: none");
        return;
    };
    let _ = writeln!(
        out,
        "battle: round={} current_turn={} before_turn_save={} retreat_attempts={} stall={} party_surprised={} monsters_surprised={}",
        num(battle.round()),
        num(battle.current_turn()),
        num(battle.before_turn_save()),
        num(battle.retreat_attempts()),
        num(battle.round_stall_count()),
        num(battle.party_surprised()),
        num(battle.monsters_surprised()),
    );
    for e in battle.enemies() {
        let _ = writeln!(
            out,
            "enemy slot={} guid={} class={} hp={} stunned={} buffs={} cooldowns={}",
            e.slot(),
            num(e.battle_guid()),
            id(e.monster_class()),
            flt(e.current_hp()),
            num(e.stunned()),
            e.buffs().len(),
            e.skill_cooldowns()
                .map_or("-".to_owned(), |c| c.len().to_string()),
        );
    }
    for (label, list) in [
        ("hero", battle.initiative_heroes()),
        ("monster", battle.initiative_monsters()),
    ] {
        for entry in list {
            let _ = writeln!(
                out,
                "initiative {label} guid={} value={} bonus={}",
                num(entry.guid),
                flt(entry.initiative),
                num(entry.is_bonus),
            );
        }
    }
}

fn roster_section(out: &mut String, doc: &Document) {
    let Ok(roster) = RosterView::new(doc) else {
        return;
    };
    let heroes = roster.heroes();
    let _ = writeln!(out, "-- roster --");
    let _ = writeln!(
        out,
        "heroes={} next_guid={} dismissed={} last_party={:?}",
        heroes.len(),
        num(roster.next_guid()),
        num(roster.dismissed_hero_count()),
        roster.last_party_guids(),
    );
    for h in heroes {
        let _ = writeln!(
            out,
            "hero guid={} class={} hp={} stress={} resolve_xp={} status={} weapon={} armour={} quirks={} buffs={}",
            h.guid(),
            id(h.class_id()),
            flt(h.current_hp()),
            flt(h.stress()),
            num(h.resolve_xp()),
            num(h.status()),
            num(h.weapon_rank()),
            num(h.armour_rank()),
            h.quirks().len(),
            h.buffs().len(),
        );
    }
}

fn map_section(out: &mut String, doc: &Document) {
    let Ok(map) = MapView::new(doc) else { return };
    let areas = map.areas();
    let _ = writeln!(out, "-- map --");
    // The stored bounds are only printed when they are plausible grid numbers:
    // the tutorial map holds leftover text bytes there, which must never reach
    // a shared summary.
    let bounds = match map.bounds_reading() {
        BoundsReading::Valid(b) => {
            format!("valid[{}, {}, {}, {}]", b.min_x, b.max_x, b.min_y, b.max_y)
        }
        BoundsReading::Implausible => "implausible(not printed)".to_owned(),
        BoundsReading::Missing => "-".to_owned(),
    };
    let tile_extent = map.tile_extent().map_or_else(
        || "-".to_owned(),
        |b| format!("[{}, {}, {}, {}]", b.min_x, b.max_x, b.min_y, b.max_y),
    );
    let _ = writeln!(
        out,
        "bounds={bounds} tile_extent={tile_extent} populated={} areas={} entrance_id_known={} final_room_id_known={}",
        num(map.populated()),
        areas.len(),
        map.entrance_id()
            .is_some_and(|i| map.area_by_id(i).is_some()),
        map.final_room_id()
            .is_some_and(|i| map.area_by_id(i).is_some()),
    );
    let mut by_kind = std::collections::BTreeMap::new();
    for a in &areas {
        *by_kind.entry((a.kind(), a.knowledge())).or_insert(0usize) += 1;
    }
    for ((kind, knowledge), n) in by_kind {
        let _ = writeln!(
            out,
            "areas kind={} knowledge={} count={n}",
            num(kind),
            num(knowledge)
        );
    }
}

fn upgrades_section(out: &mut String, doc: &Document) {
    let Ok(upgrades) = UpgradesView::new(doc) else {
        return;
    };
    let entries = upgrades.entries();
    let _ = writeln!(out, "-- upgrades --");
    let _ = writeln!(
        out,
        "version={} entries={} purchased={}",
        num(upgrades.version()),
        entries.len(),
        upgrades.purchased_count(),
    );
}

fn loading_screen_section(out: &mut String, doc: &Document) {
    let Ok(screen) = LoadingScreenView::new(doc) else {
        return;
    };
    let _ = writeln!(out, "-- loading_screen --");
    let _ = writeln!(
        out,
        "version={} has_background={} has_title={} has_tip={}",
        num(screen.version()),
        screen.background_texture_path().is_some(),
        screen.title_id().is_some(),
        screen.tip_id().is_some(),
    );
}

fn estate_section(out: &mut String, doc: &Document) {
    let Ok(estate) = EstateView::new(doc) else {
        return;
    };
    let _ = writeln!(out, "-- estate --");
    for w in estate.wallet() {
        let _ = writeln!(out, "wallet {}={}", id(w.kind), num(w.amount));
    }
    let _ = writeln!(
        out,
        "trinkets in storage={} endless_wave_highscore={}",
        estate.trinket_ids().len(),
        num(estate.endless_wave_highscore()),
    );
}

fn game_section(out: &mut String, doc: &Document) {
    let Ok(game) = GameView::new(doc) else { return };
    let _ = writeln!(out, "-- game --");
    let _ = writeln!(
        out,
        "in_raid={} raid_dungeon={} game_mode={} options_altered={} version={}",
        num(game.in_raid()),
        id(game.raid_dungeon()),
        id(game.game_mode()),
        num(game.options_altered()),
        num(game.version()),
    );
    let dlc: Vec<String> = game.dlc_names().into_iter().map(|d| id(Some(d))).collect();
    let _ = writeln!(out, "dlc: {}", dlc.join(" "));
    for name in [
        "quest_select_warnings",
        "provision_warnings",
        "deck_based_stage_coach",
        "curio_tracker",
        "dd_mode",
        "corpses",
        "stall_penalty",
        "deaths_door_recovery_debuffs",
        "retreats_can_fail",
        "multiplied_enemy_crits",
    ] {
        if let Some(f) = game.option(name) {
            let _ = writeln!(out, "option {name}={},{}", f.first, f.second);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_ids_are_short_ascii_identifiers() {
        for ok in [
            "crusader",
            "cultist_shrouded_D",
            "a-b",
            "x1",
            "tier_1234567",
            "a1b2c3d4e5f6",
        ] {
            assert_eq!(safe_id(ok), Some(ok));
        }
        for bad in [
            "",
            "two words",
            "Reynauld the Bold",
            "한글",
            "a/b",
            "C:\\x",
            &"a".repeat(49),
            // A Steam id or account id must not be echoed, alone or inside a name.
            "76561198000000000",
            "1234567890",
            "hero_12345678",
        ] {
            assert_eq!(safe_id(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn unsafe_values_print_as_redacted() {
        assert_eq!(id(Some("Some Name")), "<redacted>");
        assert_eq!(id(Some("")), "(empty)");
        assert_eq!(id(None), "-");
    }

    #[test]
    fn only_plain_save_file_names_are_echoed() {
        assert_eq!(
            echoable_file_name("persist.raid.json"),
            Some("persist.raid.json")
        );
        for bad in [
            "raid.json",
            "persist.my hero.json",
            "persist.한글.json",
            "steam_init.json",
            // A Steam id in the file name is never echoed.
            "persist.76561198000000000.json",
            "persist.1234567890.json",
        ] {
            assert_eq!(echoable_file_name(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_banner_does_not_claim_more_than_it_does() {
        let doc = Document::new(
            0,
            crate::dson::SaveFormat::Dson,
            Node {
                name: "base_root".into(),
                value: Value::Object(crate::dson::Object { nodes: vec![] }),
            },
        );
        let summary = redacted_summary(&doc, None, 0);
        let first = summary.lines().next().unwrap();
        // Guids are printed, so "no ids" would be wrong; the banner names what
        // is really excluded.
        assert!(first.contains("no player names") && first.contains("no Steam ids"));
        assert!(first.contains("no paths") && first.contains("guids"));
        assert!(!first.contains("no ids"));
    }

    #[test]
    fn a_steam_id_as_the_kind_is_redacted() {
        let doc = Document::new(
            0,
            crate::dson::SaveFormat::Dson,
            Node {
                name: "base_root".into(),
                value: Value::Object(crate::dson::Object { nodes: vec![] }),
            },
        );
        let kind = SaveKind::Other("76561198000000000".into());
        let summary = redacted_summary(&doc, Some(&kind), 0);
        assert!(!summary.contains("7656119"), "{summary}");
        assert!(summary.contains("kind: <redacted>"), "{summary}");
    }

    #[test]
    fn a_hostile_id_field_is_redacted_instead_of_printed() {
        use crate::dson::{Node, Object};
        // A raid-like document whose monster class is player-like text.
        let enemy = |class: &str| Node {
            name: "0".into(),
            value: Value::Object(Object {
                nodes: vec![Node {
                    name: "data".into(),
                    value: Value::Object(Object {
                        nodes: vec![Node {
                            name: "monster_class".into(),
                            value: Value::Str(class.into()),
                        }],
                    }),
                }],
            }),
        };
        let battle = Node {
            name: "battle".into(),
            value: Value::Object(Object {
                nodes: vec![Node {
                    name: "enemies".into(),
                    value: Value::Object(Object {
                        nodes: vec![enemy("Sir Bobbington the Third")],
                    }),
                }],
            }),
        };
        let doc = Document::new(
            0,
            crate::dson::SaveFormat::Dson,
            Node {
                name: "base_root".into(),
                value: Value::Object(Object {
                    nodes: vec![battle],
                }),
            },
        );
        let summary = redacted_summary(&doc, Some(&SaveKind::Raid), 0);
        assert!(!summary.contains("Bobbington"), "{summary}");
        assert!(summary.contains("class=<redacted>"), "{summary}");
    }
}
