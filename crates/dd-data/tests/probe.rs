//! `dd-data-check --probe`: verdicts, redaction of the paste-back summary,
//! and the read-only promise. Scratch installs are built under the system temp
//! dir; the crate under test only reads them.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use dd_data::probe::{folder_name, token};
use dd_data::{ProbeOptions, ProbeReport, Verdict, load_dir, probe};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn run_probe(dir: &Path) -> ProbeReport {
    let data = load_dir(dir).unwrap();
    probe(&data, &ProbeOptions::default())
}

fn verdict(r: &ProbeReport, id: &str) -> Verdict {
    r.findings
        .iter()
        .find(|f| f.id == id)
        .unwrap_or_else(|| panic!("no finding {id}"))
        .verdict
}

fn scratch(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "dd-data-probe-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A one-hero install with the given skill lines and effect lines.
fn mini_install(label: &str, skills: &str, effects: &str) -> PathBuf {
    let root = scratch(label).join("DarkestDungeon");
    let hero = root.join("heroes/probe_hero");
    fs::create_dir_all(&hero).unwrap();
    fs::write(
        hero.join("probe_hero.info.darkest"),
        format!("resistances: .stun 40% .poison 30% .bleed 30% .disease 20% .move 40% .debuff 20% .death_blow 67% .trap 10%\nweapon: .name \"w0\" .atk 0% .dmg 6 12 .crit 3% .spd 1\narmour: .name \"a0\" .def 5% .prot 0 .hp 33 .spd 0\n{skills}\n"),
    )
    .unwrap();
    fs::create_dir_all(root.join("effects")).unwrap();
    fs::write(root.join("effects/base.effects.darkest"), effects).unwrap();
    root
}

const GOOD_EFFECT: &str =
    "effect: .name \"Probe Stun\" .target \"target\" .chance 100% .stun 1 .on_hit true\n";

#[test]
fn the_fixture_install_gets_the_expected_verdicts() {
    let r = run_probe(&fixture("install_min"));
    for id in [
        "target-unquoted",
        "target-at",
        "target-tilde",
        "crit-record-rules",
        "crit-multiplier-table",
        "effect-keys",
        "json-brain-desires",
        "percent-scale",
    ] {
        assert_eq!(verdict(&r, id), Verdict::Pass, "{id}");
    }
    // These cannot be settled from the files, or the fixture contradicts them.
    for id in [
        "target-question",
        "move-order",
        "valueless-true",
        "json-rule-keys", // the fixture rules.json lacks most keys dd-sim reads
        "json-schema",    // the fixture has an invented key on purpose
        "json-buff-stats",
    ] {
        assert_eq!(verdict(&r, id), Verdict::Unknown, "{id}");
    }
    assert_eq!(
        r.count(Verdict::Pass) + r.count(Verdict::Unknown),
        r.findings.len()
    );
    // The details show parsed values: anchors and the move list.
    assert!(
        r.details
            .contains("[single-ally heal] hero test_knight skill mend")
    );
    assert!(r.details.contains("lunge L0: move 1 0"));
    assert!(r.details.contains("`?1234`"));
}

#[test]
fn the_paste_back_summary_holds_no_game_ids_names_or_paths() {
    let dir = fixture("install_min");
    let data = load_dir(&dir).unwrap();
    let r = probe(&data, &ProbeOptions::default());
    let summary = &r.summary;

    // Collect every id the install defines; none may appear as a whole token.
    let mut ids: Vec<String> = Vec::new();
    ids.extend(data.heroes.keys().cloned());
    ids.extend(data.monsters.keys().cloned());
    ids.extend(data.effects.keys().cloned());
    ids.extend(data.buffs.keys().cloned());
    ids.extend(data.quirks.keys().cloned());
    ids.extend(data.traits.keys().cloned());
    ids.extend(data.brains.keys().cloned());
    for h in data.heroes.values() {
        ids.extend(h.skills.iter().map(|s| s.id.clone()));
        ids.extend(h.weapons.iter().map(|w| w.name.clone()));
    }
    for m in data.monsters.values() {
        ids.extend(m.skills.iter().map(|s| s.id.clone()));
    }
    assert!(ids.len() > 30, "too few ids to make the check meaningful");
    let tokens: std::collections::BTreeSet<&str> = summary
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .collect();
    for id in &ids {
        assert!(
            !tokens.contains(id.as_str()),
            "id {id:?} leaked:\n{summary}"
        );
    }
    // No path: neither the absolute path nor its parents; only the folder name.
    let abs = dir.to_string_lossy().into_owned();
    assert!(!summary.contains(&abs));
    assert!(!summary.contains(dir.parent().unwrap().to_str().unwrap()));
    assert!(summary.contains("game folder: install_min"));
    assert!(!summary.contains("tests/fixtures"));
    // The banner and the verdict count are there.
    assert!(summary.contains("no player data, no game ids, no paths"));
    assert!(summary.contains("verdicts:"));
    // And the details do carry ids (that is their purpose).
    assert!(r.details.contains("test_knight"));
}

#[test]
fn only_the_last_folder_name_of_the_install_is_printed() {
    assert_eq!(
        folder_name(Path::new("X:\\Steam\\steamapps\\common\\DarkestDungeon")),
        "DarkestDungeon"
    );
    assert_eq!(
        folder_name(Path::new("/home/bob/games/DarkestDungeon/")),
        "DarkestDungeon"
    );
    assert_eq!(
        folder_name(Path::new("C:\\Users\\bob\\Darkest Dungeon")),
        "<redacted>"
    );
    assert_eq!(folder_name(Path::new("")), "<redacted>");
    assert_eq!(token("한글"), "<redacted>");
    assert_eq!(token("effect_key.v2"), "effect_key.v2");
    assert_eq!(token(&"a".repeat(49)), "<redacted>");
}

#[test]
fn contradicting_data_turns_a_pass_into_unknown() {
    // Attack skill with `@`, a one-rank `~`, quoted ranks.
    let bad = mini_install(
        "bad",
        "combat_skill: .id \"s1\" .level 0 .type \"melee\" .atk 85% .dmg 0% .crit 6% .launch \"43\" .target @12 .is_crit_valid True\n\
         combat_skill: .id \"s2\" .level 0 .type \"melee\" .atk 85% .dmg 0% .crit 6% .launch 43 .target ~1 .is_crit_valid True\n\
         combat_skill: .id \"s3\" .level 0 .heal 1 2 .launch 43 .target @1234\n",
        &format!(
            "{GOOD_EFFECT}effect: .name \"Odd\" .target \"target\" .chance 100% .brand_new_key 1\n"
        ),
    );
    let r = run_probe(&bad);
    assert_eq!(verdict(&r, "target-unquoted"), Verdict::Unknown);
    assert_eq!(
        verdict(&r, "target-at"),
        Verdict::Unknown,
        "{:?}",
        r.findings
    );
    assert_eq!(verdict(&r, "target-tilde"), Verdict::Unknown);
    assert_eq!(verdict(&r, "effect-keys"), Verdict::Unknown);
    assert!(r.summary.contains("brand_new_key = 1"), "{}", r.summary);
    fs::remove_dir_all(bad.parent().unwrap()).unwrap();

    // The same install with the problems fixed passes those checks.
    let good = mini_install(
        "good",
        "combat_skill: .id \"s1\" .level 0 .type \"melee\" .atk 85% .dmg 0% .crit 6% .launch 43 .target 12 .is_crit_valid True\n\
         combat_skill: .id \"s2\" .level 0 .type \"melee\" .atk 85% .dmg 0% .crit 6% .launch 43 .target ~12 .is_crit_valid True\n\
         combat_skill: .id \"s3\" .level 0 .heal 1 2 .launch 43 .target @1234\n",
        GOOD_EFFECT,
    );
    let r = run_probe(&good);
    for id in [
        "target-unquoted",
        "target-at",
        "target-tilde",
        "effect-keys",
    ] {
        assert_eq!(verdict(&r, id), Verdict::Pass, "{id}: {:?}", r.findings);
    }
    fs::remove_dir_all(good.parent().unwrap()).unwrap();
}

#[test]
fn a_valueless_key_also_written_true_is_evidence_but_with_false_it_is_ambiguous() {
    let mixed = mini_install(
        "valueless",
        "combat_skill: .id \"s1\" .level 0 .atk 85% .launch 43 .target 12 .is_crit_valid\n\
         combat_skill: .id \"s2\" .level 0 .atk 85% .launch 43 .target 12 .is_crit_valid True\n",
        GOOD_EFFECT,
    );
    assert_eq!(verdict(&run_probe(&mixed), "valueless-true"), Verdict::Pass);
    fs::remove_dir_all(mixed.parent().unwrap()).unwrap();

    let ambiguous = mini_install(
        "valueless2",
        "combat_skill: .id \"s1\" .level 0 .atk 85% .launch 43 .target 12 .is_crit_valid\n\
         combat_skill: .id \"s2\" .level 0 .atk 85% .launch 43 .target 12 .is_crit_valid True\n\
         combat_skill: .id \"s3\" .level 0 .atk 85% .launch 43 .target 12 .is_crit_valid false\n",
        GOOD_EFFECT,
    );
    assert_eq!(
        verdict(&run_probe(&ambiguous), "valueless-true"),
        Verdict::Unknown
    );
    fs::remove_dir_all(ambiguous.parent().unwrap()).unwrap();
}

#[test]
fn a_crit_record_on_a_hero_is_reported_with_its_fields() {
    let root = mini_install(
        "crit",
        "combat_skill: .id \"s1\" .level 0 .atk 85% .launch 43 .target 12\ncrit: .chance_add 5% .mystery_field 3\n",
        GOOD_EFFECT,
    );
    let r = run_probe(&root);
    assert_eq!(verdict(&r, "crit-record-skill"), Verdict::Unknown);
    assert!(r.details.contains("hero record `crit` x1"), "{}", r.details);
    assert!(
        r.details.contains("chance_add mystery_field"),
        "{}",
        r.details
    );
    assert!(r.summary.contains("hero.crit x1"));
    fs::remove_dir_all(root.parent().unwrap()).unwrap();
}

#[test]
fn probing_twice_is_identical_and_changes_nothing_in_the_install() {
    let root = mini_install(
        "readonly",
        "combat_skill: .id \"s1\" .level 0 .atk 85% .launch 43 .target 12\n",
        GOOD_EFFECT,
    );
    let snapshot = |dir: &Path| {
        let mut v = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            for e in fs::read_dir(&d).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    stack.push(p);
                } else {
                    v.push((p.clone(), fs::read(&p).unwrap()));
                }
            }
        }
        v.sort();
        v
    };
    let before = snapshot(&root);
    let a = run_probe(&root);
    let b = run_probe(&root);
    assert_eq!(a.summary, b.summary);
    assert_eq!(a.details, b.details);
    assert_eq!(before, snapshot(&root), "the install must not be modified");
    fs::remove_dir_all(root.parent().unwrap()).unwrap();
}

#[test]
fn the_cli_prints_details_and_a_marked_summary_or_only_the_summary() {
    let exe = env!("CARGO_BIN_EXE_dd-data-check");
    let dir = fixture("install_min");
    let out = Command::new(exe).arg("--probe").arg(&dir).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("DETAILS"));
    assert!(text.contains("===== PASTE-BACK SUMMARY"));
    assert!(text.contains("===== END OF PASTE-BACK SUMMARY ====="));
    assert!(text.contains("[PASS] target-at") && text.contains("[UNKNOWN] move-order"));
    let pasted = text
        .split("===== PASTE-BACK SUMMARY (copy everything between the lines) =====\n")
        .nth(1)
        .unwrap()
        .split("===== END OF PASTE-BACK SUMMARY =====")
        .next()
        .unwrap();
    assert!(!pasted.contains("test_knight") && !pasted.contains(dir.to_str().unwrap()));

    let out = Command::new(exe)
        .args(["--probe", "--summary-only"])
        .arg(&dir)
        .output()
        .unwrap();
    assert!(out.status.success());
    let only = String::from_utf8(out.stdout).unwrap();
    assert!(!only.contains("DETAILS") && !only.contains("=====") && only.contains("-- end --"));
    assert_eq!(only, pasted);

    // Usage errors and a missing directory.
    let out = Command::new(exe)
        .arg("--summary-only")
        .arg(&dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let out = Command::new(exe)
        .arg("--probe")
        .arg(dir.join("does-not-exist"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn move_order_is_settled_by_rank_one_and_rank_four_skills() {
    // A rank-1-only skill moving with `.move 1 0` is only possible if the
    // first number is backward: PASS.
    let fits = mini_install(
        "move_ok",
        "combat_skill: .id \"s1\" .level 0 .atk 85% .launch 1 .target 12 .move 1 0\n\
         combat_skill: .id \"s2\" .level 0 .atk 85% .launch 4 .target 12 .move 0 1\n",
        GOOD_EFFECT,
    );
    let r = run_probe(&fits);
    assert_eq!(verdict(&r, "move-order"), Verdict::Pass);
    fs::remove_dir_all(fits.parent().unwrap()).unwrap();

    // A rank-1-only skill with `.move 0 1` contradicts the guess.
    let contra = mini_install(
        "move_bad",
        "combat_skill: .id \"s1\" .level 0 .atk 85% .launch 1 .target 12 .move 0 1\n",
        GOOD_EFFECT,
    );
    assert_eq!(verdict(&run_probe(&contra), "move-order"), Verdict::Unknown);
    fs::remove_dir_all(contra.parent().unwrap()).unwrap();
}
