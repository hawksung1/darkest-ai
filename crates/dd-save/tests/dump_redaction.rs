//! The redacted dump must not leak player text, Steam ids or paths.

mod common;

use std::collections::BTreeSet;
use std::process::Command;

use dd_save::redact::redacted_summary;
use dd_save::views::{GameView, RosterView};
use dd_save::{Document, SaveKind, Value};

/// All text values in a document (embedded files included).
fn all_strings(doc: &Document) -> BTreeSet<String> {
    fn walk(node: &dd_save::Node, out: &mut BTreeSet<String>) {
        match &node.value {
            Value::Str(s) => {
                out.insert(s.clone());
            }
            Value::StrVec(v) => out.extend(v.iter().cloned()),
            Value::Object(o) => o.nodes().iter().for_each(|n| walk(n, out)),
            Value::Embedded(d) => walk(d.root(), out),
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    walk(doc.root(), &mut out);
    out
}

fn words(text: &str) -> BTreeSet<&str> {
    text.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .filter(|w| !w.is_empty())
        .collect()
}

/// Words the dump prints as fixed labels (never taken from the save). A save
/// text value equal to one of these is harmless.
const FIXED_LABELS: &[&str] = &[
    "armour",
    "areas",
    "battle",
    "before_turn_save",
    "bonus",
    "bounds",
    "buffs",
    "build",
    "bytes",
    "class",
    "cooldowns",
    "corpses",
    "count",
    "curio_tracker",
    "current_turn",
    "dd-save-dump",
    "dd_mode",
    "deaths_door_recovery_debuffs",
    "deck_based_stage_coach",
    "depth",
    "difficulty",
    "dismissed",
    "entries",
    "format",
    "is_plot_quest",
    "is_tutorial",
    "modelled",
    "neither",
    "purchased",
    "quest_id",
    "tile_extent",
    "unmodelled",
    "listed",
    "as",
    "has_background",
    "has_title",
    "has_tip",
    "loading_screen",
    "upgrades",
    "valid",
    "implausible",
    "dson",
    "text_json",
    "dlc",
    "dungeon",
    "embedded",
    "empty",
    "endless_wave_highscore",
    "enemy",
    "entrance_id_known",
    "fields",
    "files",
    "final_room_id_known",
    "game",
    "game_mode",
    "guid",
    "guids",
    "header",
    "hero",
    "heroes",
    "hp",
    "in",
    "in_battle",
    "in_raid",
    "initiative",
    "inventory",
    "kind",
    "knowledge",
    "last_party",
    "length",
    "map",
    "max",
    "monster",
    "monsters_surprised",
    "more",
    "multiplied_enemy_crits",
    "next_guid",
    "none",
    "not",
    "object",
    "objects",
    "option",
    "options_altered",
    "party",
    "party_surprised",
    "populated",
    "printed",
    "provision_warnings",
    "quest_select_warnings",
    "quest_type",
    "quirks",
    "raid",
    "raid_dungeon",
    "redacted",
    "resolve_xp",
    "retreat_attempts",
    "retreats_can_fail",
    "roster",
    "round",
    "save-internal",
    "shown",
    "slot",
    "stacks",
    "stall",
    "stall_penalty",
    "status",
    "storage",
    "stress",
    "stunned",
    "summary",
    "text",
    "top-level",
    "torchlight",
    "trinkets",
    "types",
    "unknown",
    "value",
    "values",
    "version",
    "wallet",
    "weapon",
    "estate",
];

/// Every game id the dump is allowed to print, read through the typed views.
fn printable_ids(doc: &Document) -> BTreeSet<String> {
    use dd_save::views::{EstateView, MapView, RaidView};
    let mut out = BTreeSet::new();
    let mut add = |s: Option<&str>| {
        if let Some(s) = s {
            out.insert(s.to_owned());
        }
    };
    if let Ok(raid) = RaidView::new(doc) {
        add(raid.dungeon());
        add(raid.quest_type());
        add(raid.quest_id());
        if let Some(battle) = raid.battle() {
            for e in battle.enemies() {
                add(e.monster_class());
            }
        }
    }
    if let Ok(roster) = RosterView::new(doc) {
        for h in roster.heroes() {
            add(h.class_id());
        }
    }
    if let Ok(game) = GameView::new(doc) {
        add(game.raid_dungeon());
        add(game.game_mode());
        for d in game.dlc_names() {
            add(Some(d));
        }
    }
    if let Ok(estate) = EstateView::new(doc) {
        for w in estate.wallet() {
            add(w.kind);
        }
    }
    let _ = MapView::new(doc); // map areas print numbers only
    out
}

fn all_field_names(doc: &Document) -> BTreeSet<String> {
    fn walk(node: &dd_save::Node, out: &mut BTreeSet<String>) {
        out.insert(node.name.clone());
        match &node.value {
            Value::Object(o) => o.nodes().iter().for_each(|n| walk(n, out)),
            Value::Embedded(d) => walk(d.root(), out),
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    walk(doc.root(), &mut out);
    out
}

/// A player-chosen name that happens to equal a game id (for example a hero
/// called "crusader") is indistinguishable from the id; that is not a leak.
fn is_game_id_collision(text: &str) -> bool {
    text.chars().all(|c| c.is_ascii_lowercase() || c == '_')
}

#[test]
fn no_player_text_reaches_the_summary_of_any_fixture() {
    let mut checked_names = 0;
    for path in common::all_fixture_files() {
        let bytes = std::fs::read(&path).unwrap();
        let doc = Document::from_bytes(&bytes).unwrap();
        let name = path.file_name().unwrap().to_str().unwrap();
        let summary = redacted_summary(&doc, Some(&SaveKind::from_file_name(name)), bytes.len());

        // Player-chosen text: hero names and the estate name.
        let mut player_text: Vec<String> = Vec::new();
        if let Ok(roster) = RosterView::new(&doc) {
            player_text.extend(
                roster
                    .heroes()
                    .iter()
                    .filter_map(|h| h.player_name())
                    .map(str::to_owned),
            );
        }
        if let Ok(game) = GameView::new(&doc) {
            player_text.extend(game.player_estate_name().map(str::to_owned));
        }
        for text in &player_text {
            if text.chars().count() >= 3 {
                checked_names += 1;
                assert!(!summary.contains(text.as_str()), "{path:?} leaks {text:?}");
            }
        }

        // Stronger: a word of the summary that also occurs as a text value in the
        // save must be a game id the dump prints on purpose (read here through
        // the views, independently of the summary code), a field name of this
        // save, or one of the dump's fixed labels. Any other text value reaching
        // the summary fails the test, including single-word ASCII player text.
        let strings = all_strings(&doc);
        let allowed = printable_ids(&doc);
        let field_names = all_field_names(&doc);
        // (The banner line is fixed text, not data; the rest is checked.)
        let after_banner = summary.split_once('\n').map_or("", |(_, rest)| rest);
        for word in words(after_banner) {
            if strings.contains(word)
                && !allowed.contains(word)
                && !field_names.contains(word)
                && !FIXED_LABELS.contains(&word)
            {
                panic!(
                    "{path:?}: text value {word:?} reached the summary but is not a printable game id"
                );
            }
        }
        // The allow-list itself must not hold player text.
        for text in &player_text {
            assert!(
                !allowed.contains(text.as_str()) || is_game_id_collision(text),
                "{path:?}: player text {text:?} is among the printable ids"
            );
        }
        // No paths, no long digit runs (Steam ids are 17 digits), no usernames.
        assert!(
            !summary.contains('/') && !summary.contains('\\'),
            "{path:?}"
        );
        // (The banner line names what is excluded, so it is skipped here.)
        let body: String = summary.lines().skip(1).collect::<Vec<_>>().join("\n");
        assert!(
            !body.contains("userdata") && !body.contains("Steam"),
            "{path:?}"
        );
        let digits = summary
            .split(|c: char| !c.is_ascii_digit())
            .map(str::len)
            .max()
            .unwrap_or(0);
        assert!(digits <= 8, "{path:?}: long number in summary");
    }
    assert!(
        checked_names > 50,
        "only {checked_names} names were checked"
    );
}

#[test]
fn the_cli_prints_a_summary_without_the_path_and_guards_profile_zero() {
    let exe = env!("CARGO_BIN_EXE_dd-save-dump");
    let scratch = common::scratch_dir("cli");
    let ok_dir = scratch.join("profile_1");
    let zero_dir = scratch.join("profile_0");
    for d in [&ok_dir, &zero_dir] {
        std::fs::create_dir_all(d).unwrap();
        std::fs::copy(
            common::fixture_path("profile1", "persist.roster.json"),
            d.join("persist.roster.json"),
        )
        .unwrap();
    }

    let out = Command::new(exe)
        .arg(ok_dir.join("persist.roster.json"))
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("kind: roster") && text.contains("class=crusader"));
    assert!(text.contains("file: persist.roster.json"));
    assert!(!text.contains(scratch.to_str().unwrap()), "path leaked");
    assert!(!text.contains("Reynauld"), "hero name leaked");

    // profile_0: always refused with exit code 3 and no output; the former
    // opt-in flag no longer exists (D-052).
    let out = Command::new(exe)
        .arg(zero_dir.join("persist.roster.json"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3));
    assert!(out.stdout.is_empty());
    let out = Command::new(exe)
        .arg("--allow-profile-0")
        .arg(zero_dir.join("persist.roster.json"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "unknown option");
    assert!(out.stdout.is_empty());

    // Errors never echo the path; a missing file and a non-save file are failures.
    let missing = ok_dir.join("persist.nothing.json");
    let out = Command::new(exe).arg(&missing).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(!String::from_utf8_lossy(&out.stderr).contains(scratch.to_str().unwrap()));
    std::fs::write(ok_dir.join("persist.junk.json"), b"neither dson nor json").unwrap();
    let out = Command::new(exe)
        .arg(ok_dir.join("persist.junk.json"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("not a DSON save file"));

    // Usage errors.
    assert_eq!(Command::new(exe).output().unwrap().status.code(), Some(2));
    assert_eq!(
        Command::new(exe)
            .arg("--bogus")
            .output()
            .unwrap()
            .status
            .code(),
        Some(2)
    );
    std::fs::remove_dir_all(&scratch).unwrap();
}

#[test]
fn the_cli_runs_on_every_fixture() {
    let exe = env!("CARGO_BIN_EXE_dd-save-dump");
    for path in common::all_fixture_files() {
        let out = Command::new(exe).arg(&path).output().unwrap();
        assert!(
            out.status.success(),
            "{path:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// A damaged save can make the vendored decoder panic (caught inside dd-save).
/// The binary must then print only its own error line, not the default panic
/// message with a source location.
#[test]
fn a_decoder_panic_on_a_damaged_save_stays_quiet_on_stderr() {
    let exe = env!("CARGO_BIN_EXE_dd-save-dump");
    let scratch = common::scratch_dir("panic-quiet");
    let mut bytes =
        std::fs::read(common::fixture_path("added_buffs", "persist.roster.json")).unwrap();
    // One flipped byte found by the mutation search; it makes the decoder index
    // out of range (a caught panic) as of the vendored revision. If the decoder
    // is hardened further this may become a plain error, which is fine too.
    assert_eq!(bytes[375_480], 236, "fixture changed; refresh the offset");
    bytes[375_480] = 135;
    let broken = scratch.join("persist.roster.json");
    std::fs::write(&broken, &bytes).unwrap();
    let panics = matches!(
        Document::from_bytes(&bytes),
        Err(dd_save::DecodeError::DecoderPanic)
    );
    let out = Command::new(exe).arg(&broken).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(
        !stderr.contains("panicked")
            && !stderr.contains(".rs:")
            && !stderr.contains("RUST_BACKTRACE"),
        "default panic output leaked: {stderr}"
    );
    assert!(!stderr.contains(scratch.to_str().unwrap()));
    if panics {
        assert!(stderr.contains("damaged"), "{stderr}");
    }
    std::fs::remove_dir_all(&scratch).unwrap();
}

/// Steam ids in a file name are not echoed by the CLI.
#[test]
fn the_cli_does_not_echo_a_steam_id_file_name() {
    let exe = env!("CARGO_BIN_EXE_dd-save-dump");
    let scratch = common::scratch_dir("steamid-name");
    let file = scratch.join("persist.76561198000000000.json");
    std::fs::copy(
        common::fixture_path("profile1", "persist.roster.json"),
        &file,
    )
    .unwrap();
    let out = Command::new(exe).arg(&file).output().unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(!text.contains("7656119"), "{text}");
    assert!(!text.contains("file: "), "{text}");
    std::fs::remove_dir_all(&scratch).unwrap();
}
