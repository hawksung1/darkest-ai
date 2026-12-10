//! dd-save's own decoder wrapper over the upstream fixtures.

mod common;

use dd_save::{Document, Value};

#[test]
fn all_81_upstream_fixtures_decode_into_a_tree() {
    let files = common::all_fixture_files();
    let mut builds = std::collections::BTreeSet::new();
    for path in &files {
        let doc = Document::read(path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
        assert_eq!(doc.root().name, "base_root", "{path:?}");
        let stats = doc.stats();
        assert!(stats.fields > 1 && stats.objects >= 1, "{path:?}");
        assert!(doc.root_object().is_some());
        builds.insert(doc.build());
    }
    eprintln!("builds in fixtures: {builds:?}");
}

#[test]
fn field_count_matches_the_binary_header() {
    // Bytes 44..48 of a DSON file hold the number of fields (meta2 entries),
    // see docs/research/save-inspection.md section 2. Embedded files add theirs
    // on top, so compare with the top-level file only for files without any.
    for path in common::all_fixture_files() {
        let bytes = std::fs::read(&path).unwrap();
        let doc = Document::from_bytes(&bytes).unwrap();
        if doc.stats().embedded_files == 0 {
            let declared = u32::from_le_bytes(bytes[44..48].try_into().unwrap()) as usize;
            assert_eq!(doc.stats().fields, declared, "{path:?}");
        }
    }
}

#[test]
fn embedded_hero_files_and_hashed_ints_decode_as_expected() {
    let roster = common::fixture("profile1", "persist.roster.json");
    let hero = roster
        .get(&["heroes", "1", "hero_file_data", "raw_data"])
        .and_then(Value::as_embedded)
        .expect("hero 1 is an embedded file");
    assert_eq!(hero.build(), None, "embedded files carry no build");
    assert_eq!(
        hero.get(&["heroClass"]).and_then(Value::as_str),
        Some("crusader")
    );
    // Known float fields decode as floats ...
    assert_eq!(hero.get(&["m_Stress"]), Some(&Value::Float(61.0)));
    // ... and ids that are hashes stay integers.
    let raid = common::fixture("profile1", "persist.raid.json");
    assert!(matches!(raid.get(&["in_area"]), Some(Value::Int(_))));
}

#[test]
fn damaged_copies_of_real_saves_are_errors_never_crashes() {
    // Deterministic mutation test: truncations and random byte flips of real saves.
    // The process must survive every one of them (an allocation abort would kill
    // this test binary; a decoder panic is caught and reported as an error).
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let sets = [
        ("profile1", "persist.raid.json"),
        ("profile1", "persist.roster.json"),
        ("profile1", "persist.map.json"),
        ("profile1", "persist.game.json"),
        ("skillCooldownValues", "persist.raid.json"),
    ];
    let (mut ok, mut err) = (0u32, 0u32);
    for (set, file) in sets {
        let bytes = std::fs::read(common::fixture_path(set, file)).unwrap();
        for len in (0..bytes.len()).step_by(211) {
            assert!(
                Document::from_bytes(&bytes[..len]).is_err(),
                "{set}/{file} truncated to {len}"
            );
        }
        for round in 0..400 {
            let mut copy = bytes.clone();
            // Concentrate on the header and metadata, where sizes live.
            let region = if round % 2 == 0 {
                400.min(copy.len())
            } else {
                copy.len()
            };
            for _ in 0..(1 + next() % 4) {
                let at = (next() % region as u64) as usize;
                copy[at] = next() as u8;
            }
            match Document::from_bytes(&copy) {
                Ok(_) => ok += 1,
                Err(_) => err += 1,
            }
        }
    }
    eprintln!("mutations: {ok} still decoded, {err} rejected");
    assert!(err > 0);
}
