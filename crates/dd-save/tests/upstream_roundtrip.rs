//! Upstream's own test for the vendored decoder, run unchanged in spirit over
//! the copied upstream fixtures: every save decodes from binary, converts to
//! JSON and back to the same structure, and re-encodes to the same size.
//!
//! This calls the vendored library's encoding functions on purpose (it is what
//! the test checks); no code in `src/` does. See `crates/ddsavelib/PROVENANCE.md`.

mod common;

use ddsavelib::{File, Unhasher};

#[test]
fn every_upstream_fixture_round_trips_through_the_vendored_decoder() {
    let files = common::all_fixture_files();
    assert_eq!(
        files.len(),
        81,
        "the fixture set changed; update this count and the docs"
    );

    let mut names = Unhasher::new();
    for line in include_str!("../src/data/names_cache.txt").lines() {
        names.offer_name(line.to_owned());
    }

    for path in &files {
        let data = std::fs::read(path).unwrap();
        let file = File::try_from_bin(&mut &*data).unwrap_or_else(|e| panic!("{path:?}: {e:?}"));

        let mut json = Vec::new();
        file.write_to_json(&mut json, true, &names).unwrap();
        let from_json = File::try_from_json(&mut &*json).unwrap();
        assert_eq!(file, from_json, "{path:?}: bin -> json -> struct differs");

        let mut json_again = Vec::new();
        from_json
            .write_to_json(&mut json_again, true, &names)
            .unwrap();
        assert_eq!(json, json_again, "{path:?}: bin -> json -> json differs");

        let mut bin_again = Vec::new();
        from_json.write_to_bin(&mut bin_again).unwrap();
        assert_eq!(
            data.len(),
            bin_again.len(),
            "{path:?}: re-encoded size differs"
        );
        let decoded_again = File::try_from_bin(&mut &*bin_again).unwrap();
        assert_eq!(
            from_json, decoded_again,
            "{path:?}: bin -> json -> bin -> struct differs"
        );
    }
}
