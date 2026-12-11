//! Plain-text JSON saves (build 28385 writes `persist.upgrades.json` and
//! `persist.loading_screen.json` that way): detection, decoding, typed views,
//! the folder loader and the redacted dump.
//!
//! The inputs are generated here in the *shape* of the real files (same keys,
//! types and CRLF layout) with invented ids and values; no real save content is
//! stored in the repository.

mod common;

use std::process::Command;

use dd_save::redact::redacted_summary;
use dd_save::views::{LoadingScreenView, UpgradesView};
use dd_save::{DecodeError, Document, ProfileSelector, SaveFolder, SaveFormat, SaveKind, Value};

/// Shape of build 28385's `persist.upgrades.json`: CRLF, 4-space indent,
/// purchases keyed by id, hashes written as unsigned numbers.
fn upgrades_text() -> String {
    let entry = |id: &str, tree: u32, buy: bool| {
        format!(
            "        \"{id}\":\r\n        {{\r\n            \"instance_number\": 1,\r\n            \"tree_id\": {tree},\r\n            \"requirement_code\": \"0\",\r\n            \"is_purchased\": {buy}\r\n        }}"
        )
    };
    format!(
        "{{\r\n    \"version\": 1,\r\n    \"data\":\r\n    {{\r\n        \"purchases\":\r\n        {{\r\n{},\r\n{},\r\n{}\r\n        }}\r\n    }}\r\n}}",
        entry("hero_a.skill_one", 151_890_549, true),
        entry("hero_a.skill_two", 3_272_252_003, true),
        entry("hero_b.skill_one", 4_200_986_826, false),
    )
}

/// Shape of `persist.loading_screen.json` (note the trailing space after
/// `"data":` in the real file).
fn loading_screen_text() -> String {
    "{\r\n    \"version\": 3,\r\n    \"data\": \r\n    {\r\n        \"background_texture_path\": \"loading_screen/example.png\",\r\n        \"title_id\": 1417188027,\r\n        \"tip_id\": 3853692116,\r\n        \"narration_entry_id\": 0,\r\n        \"narration_audio_event_queue_tags\": []\r\n    }\r\n}"
        .to_owned()
}

#[test]
fn upgrades_decode_as_text_json_and_the_view_reads_them() {
    let doc = Document::from_bytes(upgrades_text().as_bytes()).unwrap();
    assert_eq!(doc.format(), SaveFormat::TextJson);
    assert_eq!(doc.build(), None);
    let view = UpgradesView::new(&doc).unwrap();
    assert_eq!(view.version(), Some(1));
    let entries = view.entries();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].id(), Some("hero_a.skill_one"));
    assert_eq!(entries[0].tree_id(), Some(151_890_549));
    assert_eq!(entries[0].requirement_code(), Some('0'));
    // Hashes above i32::MAX keep their 32 bits.
    assert_eq!(entries[1].tree_id().map(|t| t as u32), Some(3_272_252_003));
    assert_eq!(view.purchased_count(), 2);
    assert_eq!(view.is_purchased("hero_b.skill_one"), Some(false));
    assert_eq!(view.is_purchased("nobody.nothing"), None);
}

#[test]
fn the_upgrades_view_also_reads_the_binary_layout() {
    // Older builds: DSON with index keys, a char requirement code and no `data`.
    let doc = common::fixture("profile1", "persist.upgrades.json");
    assert_eq!(doc.format(), SaveFormat::Dson);
    let view = UpgradesView::new(&doc).unwrap();
    let entries = view.entries();
    assert!(entries.len() > 10);
    assert!(entries.iter().all(|e| e.id().is_none()));
    assert!(entries.iter().all(|e| e.requirement_code().is_some()));
    assert!(view.purchased_count() > 0);
}

#[test]
fn loading_screen_reads_and_an_empty_array_is_an_empty_object() {
    let doc = Document::from_bytes(loading_screen_text().as_bytes()).unwrap();
    let view = LoadingScreenView::new(&doc).unwrap();
    assert_eq!(view.version(), Some(3));
    assert_eq!(
        view.background_texture_path(),
        Some("loading_screen/example.png")
    );
    assert_eq!(view.title_id().map(|t| t as u32), Some(1_417_188_027));
    assert_eq!(view.tip_id().map(|t| t as u32), Some(3_853_692_116));
    assert_eq!(view.narration_entry_id(), Some(0));
    assert!(matches!(
        doc.get(&["data", "narration_audio_event_queue_tags"]),
        Some(Value::Object(o)) if o.is_empty()
    ));
}

#[test]
fn a_byte_order_mark_and_leading_whitespace_are_accepted() {
    let mut bytes = b"\xEF\xBB\xBF\r\n  ".to_vec();
    bytes.extend_from_slice(loading_screen_text().as_bytes());
    assert!(Document::from_bytes(&bytes).is_ok());
}

#[test]
fn torn_text_is_a_retryable_text_error_and_other_junk_is_not_dson() {
    let text = upgrades_text();
    for cut in [1, 20, text.len() / 2, text.len() - 1] {
        let err = Document::from_bytes(&text.as_bytes()[..cut]).unwrap_err();
        assert!(matches!(err, DecodeError::TextJson(_)), "{cut}: {err}");
        assert!(err.is_retryable());
        // Messages carry a reason and an offset, never file content.
        assert!(!err.to_string().contains("hero_a"), "{err}");
    }
    assert!(matches!(
        Document::from_bytes(b"hello"),
        Err(DecodeError::NotDson)
    ));
    assert!(matches!(
        Document::from_bytes(b""),
        Err(DecodeError::NotDson)
    ));
}

#[test]
fn the_folder_loader_reads_both_formats_from_one_profile() {
    let scratch = common::scratch_dir("textjson-folder");
    let profile = scratch.join("profile_1");
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(profile.join("persist.upgrades.json"), upgrades_text()).unwrap();
    std::fs::write(
        profile.join("persist.loading_screen.json"),
        loading_screen_text(),
    )
    .unwrap();
    std::fs::copy(
        common::fixture_path("profile1", "persist.game.json"),
        profile.join("persist.game.json"),
    )
    .unwrap();

    let folder = SaveFolder::open(&profile, &ProfileSelector::new()).unwrap();
    let mut listed: Vec<_> = folder.list().unwrap().into_iter().map(|f| f.kind).collect();
    listed.sort_by_key(|k| k.stem().to_owned());
    assert_eq!(
        listed,
        [SaveKind::Game, SaveKind::LoadingScreen, SaveKind::Upgrades]
    );
    assert_eq!(
        folder.load(&SaveKind::Upgrades).unwrap().format(),
        SaveFormat::TextJson
    );
    assert_eq!(
        folder.load(&SaveKind::LoadingScreen).unwrap().format(),
        SaveFormat::TextJson
    );
    assert_eq!(
        folder.load(&SaveKind::Game).unwrap().format(),
        SaveFormat::Dson
    );
    assert_eq!(
        SaveKind::from_file_name("persist.loading_screen.json"),
        SaveKind::LoadingScreen
    );
    std::fs::remove_dir_all(&scratch).unwrap();
}

#[test]
fn the_dump_summarises_text_json_without_printing_any_value() {
    let exe = env!("CARGO_BIN_EXE_dd-save-dump");
    let scratch = common::scratch_dir("textjson-dump");
    let upgrades = scratch.join("persist.upgrades.json");
    let screen = scratch.join("persist.loading_screen.json");
    std::fs::write(&upgrades, upgrades_text()).unwrap();
    std::fs::write(&screen, loading_screen_text()).unwrap();

    let out = Command::new(exe).arg(&upgrades).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("kind: upgrades"), "{text}");
    assert!(text.contains("format: text_json"), "{text}");
    assert!(text.contains("entries=3 purchased=2"), "{text}");
    assert!(text.contains("game build in header: -"), "{text}");
    // Purchase ids and hashes are not echoed.
    assert!(
        !text.contains("hero_a") && !text.contains("3272252003"),
        "{text}"
    );

    let out = Command::new(exe).arg(&screen).output().unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("kind: loading_screen"), "{text}");
    assert!(text.contains("has_background=true"), "{text}");
    assert!(
        !text.contains("example.png") && !text.contains("1417188027"),
        "{text}"
    );

    // A torn text file is an error line without content or path.
    std::fs::write(&upgrades, &upgrades_text()[..60]).unwrap();
    let out = Command::new(exe).arg(&upgrades).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("plain-text JSON"), "{stderr}");
    assert!(!stderr.contains(scratch.to_str().unwrap()));
    std::fs::remove_dir_all(&scratch).unwrap();
}

#[test]
fn hostile_text_json_cannot_leak_through_the_summary() {
    // Player-like text in a top-level name and in values must not be printed.
    let text = "{\"Sir Bobbington's secret\": {\"x\": 1}, \"version\": 1, \"data\": {\"purchases\": {\"Reynauld the Bold.smite\": {\"is_purchased\": true, \"tree_id\": 7, \"requirement_code\": \"Sir Bobbington\", \"instance_number\": 1}}}}";
    let doc = Document::from_bytes(text.as_bytes()).unwrap();
    let summary = redacted_summary(&doc, Some(&SaveKind::Upgrades), text.len());
    assert!(!summary.contains("Bobbington"), "{summary}");
    assert!(!summary.contains("Reynauld"), "{summary}");
    assert!(summary.contains("<name>"), "{summary}");
    assert!(summary.contains("entries=1 purchased=1"), "{summary}");
}

#[test]
fn byte_flips_and_truncations_of_text_saves_never_panic() {
    // Deterministic xorshift mutation: every outcome must be Ok or an error.
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for original in [upgrades_text(), loading_screen_text()] {
        let original = original.into_bytes();
        for _ in 0..3000 {
            let mut bytes = original.clone();
            for _ in 0..=(next() % 4) {
                let at = (next() as usize) % bytes.len();
                bytes[at] = next() as u8;
            }
            if next() % 4 == 0 {
                bytes.truncate((next() as usize) % bytes.len());
            }
            let _ = Document::from_bytes(&bytes);
        }
    }
}
