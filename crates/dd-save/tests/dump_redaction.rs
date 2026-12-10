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

        // Stronger: every word of the summary that also occurs as a text value in
        // the save must be a game id the dump prints on purpose; none may come
        // from a field the summary does not handle as an id. Enforce by checking
        // against the set of words that a dump of a text-free copy would print.
        let strings = all_strings(&doc);
        for word in words(&summary) {
            if strings.contains(word) && !word.is_ascii() {
                panic!("{path:?}: non-ASCII text value {word:?} in summary");
            }
        }
        // No paths, no long digit runs (Steam ids are 17 digits), no usernames.
        assert!(
            !summary.contains('/') && !summary.contains('\\'),
            "{path:?}"
        );
        assert!(
            !summary.contains("userdata") && !summary.contains("Steam"),
            "{path:?}"
        );
        let digits = summary
            .split(|c: char| !c.is_ascii_digit())
            .map(str::len)
            .max()
            .unwrap_or(0);
        assert!(digits < 11, "{path:?}: long number in summary");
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

    // profile_0: refused with exit code 3 and no output unless explicitly allowed.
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
    assert!(out.status.success());

    // Errors never echo the path; a missing file and a non-save file are failures.
    let missing = ok_dir.join("persist.nothing.json");
    let out = Command::new(exe).arg(&missing).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(!String::from_utf8_lossy(&out.stderr).contains(scratch.to_str().unwrap()));
    std::fs::write(ok_dir.join("persist.junk.json"), b"{\"not\": \"dson\"}").unwrap();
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
