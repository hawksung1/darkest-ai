//! Loads the synthetic installs in `tests/fixtures`. These mirror the real
//! file layout and record shapes with invented ids and numbers; no game assets.

use std::path::{Path, PathBuf};

use dd_data::brains::DesireKind;
use dd_data::effects::EffectTarget;
use dd_data::hero::SkillKind;
use dd_data::{Error, FileKind, IssueCode, LoadOptions, Severity, load_dir, load_dir_with};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[test]
fn loads_minimal_install() {
    let g = load_dir(fixture("install_min")).unwrap();
    let r = &g.report;
    assert_eq!(r.error_count(), 0, "{:#?}", r.issues);
    assert_eq!(r.files[&FileKind::Hero], 4); // knight, mage, dlc knight copy, dlc hero
    assert_eq!(r.files[&FileKind::Monster], 3);
    assert_eq!(r.files[&FileKind::Effects], 1);
    assert_eq!(r.files[&FileKind::Brains], 2);
    assert_eq!(r.files[&FileKind::Rules], 1);
    assert_eq!(g.heroes.len(), 3);
    assert_eq!(g.monsters.len(), 3);
    assert_eq!(g.effects.len(), 11);
    assert_eq!(g.buffs.len(), 9);
    assert_eq!(g.quirks.len(), 3);
    assert_eq!(g.traits.len(), 2);
    assert_eq!(g.brains.len(), 3);
    assert!(g.rules.is_some());
    assert!(!g.heroes.contains_key("ghost"), "mods/ is not read");
}

#[test]
fn base_game_wins_over_dlc_duplicate() {
    let g = load_dir(fixture("install_min")).unwrap();
    let knight = &g.heroes["test_knight"];
    assert_eq!(
        knight.resistances.as_ref().unwrap().stun.unwrap().points(),
        40.0
    );
    let dup: Vec<_> = g
        .report
        .issues
        .iter()
        .filter(|i| i.code == IssueCode::DuplicateId)
        .collect();
    assert_eq!(dup.len(), 1);
    assert_eq!(dup[0].severity, Severity::Warning);
    assert!(dup[0].message.contains("test_knight"));
    // The DLC-only hero is present.
    assert!(g.heroes.contains_key("test_dlc_hero"));
}

#[test]
fn hero_data_end_to_end() {
    let g = load_dir(fixture("install_min")).unwrap();
    let k = &g.heroes["test_knight"];
    assert_eq!(
        k.skill_ids(),
        ["smash", "sweep", "mend", "rally", "brace", "lunge"]
    );
    let smash = k.skill("smash", 1).unwrap();
    assert_eq!(smash.kind, Some(SkillKind::Melee));
    assert_eq!(smash.effects, ["Test Stun 2", "Test Bleed 1"]);
    assert_eq!(smash.launch.unwrap().iter().collect::<Vec<_>>(), [3, 4]);
    assert!(k.skill("sweep", 0).unwrap().target.unwrap().is_area());
    // Every effect named by a skill resolves, with its parameters.
    let stun = &g.effects[&smash.effects[0]];
    assert_eq!(stun.target, Some(EffectTarget::Target));
    assert_eq!(stun.params.int("stun"), Some(1));
    assert_eq!(stun.chance.unwrap().points(), 110.0);
    let mage = &g.heroes["test_mage"];
    assert_eq!(mage.modes.len(), 2);
    assert_eq!(mage.skill("shift", 0).unwrap().mode_effects.len(), 2);
}

#[test]
fn monsters_brains_and_rules() {
    let g = load_dir(fixture("install_min")).unwrap();
    let bone = &g.monsters["test_bone_A"];
    assert_eq!(bone.family.as_deref(), Some("test_bone"));
    assert_eq!(bone.stats.as_ref().unwrap().hp, Some(18));
    let brain = &g.brains[bone.monster_brain.as_ref().unwrap()];
    assert_eq!(brain.skill_selection_desires.len(), 3);
    assert_eq!(
        brain.skill_selection_desires[0].kind,
        DesireKind::SpecificSkill
    );
    // Every skill a brain names exists on the monster that uses it.
    for d in &brain.skill_selection_desires {
        if let Some(id) = &d.data.combat_skill_id {
            assert!(bone.skill(id).is_some(), "{id}");
        }
    }
    let boss = &g.monsters["test_boss_A"];
    assert_eq!(boss.life_link_base_class.as_deref(), Some("test_bone"));
    assert_eq!(boss.other_records[0].name, "future_record");
    assert!(g.brains.contains_key("test_dlc_brain"));
    let rules = g.rules.as_ref().unwrap();
    assert_eq!(rules.scalar("cutoffAlwaysHit"), Some(0.95));
    assert_eq!(rules.darkness_range_table.len(), 2);
}

#[test]
fn unknown_things_are_reported_not_hidden() {
    let g = load_dir(fixture("install_min")).unwrap();
    let r = &g.report;
    assert!(
        r.unknown_records
            .contains_key(&("monster".to_owned(), "future_record".to_owned()))
    );
    assert!(
        r.unknown_fields
            .contains_key(&("rules".to_owned(), "invented_future_constant".to_owned()))
    );
    // `required_performer_hp_range` rides along on a skill and is counted.
    let key = (
        "hero.combat_skill".to_owned(),
        "required_performer_hp_range".to_owned(),
    );
    assert_eq!(r.unknown_fields[&key].count, 1);
    assert!(r.unknown_fields[&key].example.file.is_some());
}

#[test]
fn references_resolve_in_the_minimal_install() {
    let g = load_dir(fixture("install_min")).unwrap();
    assert_eq!(g.dangling_references(), vec![]);
}

#[test]
fn dangling_references_are_found() {
    let mut g = load_dir(fixture("install_min")).unwrap();
    g.effects.remove("Test Stun 1");
    g.buffs.remove("test_atk_up");
    g.brains.remove("test_boss_brain");
    let d = g.dangling_references();
    assert!(d.iter().any(|x| x.kind == "effect"
        && x.missing == "Test Stun 1"
        && x.from.starts_with("hero test_knight")));
    assert!(d.iter().any(|x| x.kind == "buff"
        && x.missing == "test_atk_up"
        && x.from == "effect Test Buff Party"));
    assert!(
        d.iter()
            .any(|x| x.kind == "brain" && x.missing == "test_boss_brain")
    );
}

#[test]
fn broken_install_recovers_and_reports() {
    let g = load_dir(fixture("install_broken")).unwrap();
    let r = &g.report;
    assert!(r.error_count() >= 12, "{:#?}", r.issues);
    // Recoverable pieces survive.
    let h = &g.heroes["bad_hero"];
    // ok, badranks and the duplicate ok; the unterminated-string, id-less and
    // level-999 rows are dropped.
    assert_eq!(h.skills.len(), 3);
    assert_eq!(h.skill("ok", 0).unwrap().atk.unwrap().points(), 90.0);
    assert_eq!(h.skill("badranks", 0).unwrap().launch, None);
    assert_eq!(h.resistances.as_ref().unwrap().stun, None);
    assert_eq!(
        h.resistances.as_ref().unwrap().poison.unwrap().points(),
        30.0
    );
    assert_eq!(h.weapons.len(), 1);
    assert_eq!(h.weapons[0].dmg, None, "bad value is None, not a default");
    assert_eq!(h.weapons[0].atk.unwrap().points(), 0.0);

    let codes: std::collections::BTreeSet<_> = r.issues.iter().map(|i| i.code).collect();
    for code in [
        IssueCode::BadValue,
        IssueCode::ExpectedHeader,
        IssueCode::UnterminatedString,
        IssueCode::MissingField,
        IssueCode::DuplicateRecord,
        IssueCode::DuplicateId,
        IssueCode::JsonSyntax,
        IssueCode::JsonShape,
        IssueCode::Encoding,
    ] {
        assert!(codes.contains(&code), "missing {code:?}: {codes:?}");
    }
    // The truncated buffs file is reported with a position and its file name.
    let syntax = r
        .issues
        .iter()
        .find(|i| i.code == IssueCode::JsonSyntax)
        .unwrap();
    assert_eq!(
        syntax.file.as_deref(),
        Some(Path::new("shared/buffs/base.buffs.json"))
    );
    assert_eq!(syntax.pos.unwrap().line, 2);
    // Display carries file, position, severity and code.
    let text = syntax.to_string();
    assert!(
        text.contains("base.buffs.json:2:") && text.contains("error[json-syntax]"),
        "{text}"
    );
    // Position inside a `.darkest` file.
    let unclosed = r
        .issues
        .iter()
        .find(|i| {
            i.code == IssueCode::UnterminatedString
                && i.file
                    .as_deref()
                    .is_some_and(|f| f.ends_with("bad_hero.info.darkest"))
        })
        .unwrap();
    assert_eq!(
        (unclosed.pos.unwrap().line, unclosed.pos.unwrap().column),
        (5, 19)
    );
    // Effects: the nameless one is dropped, the duplicate name keeps the first.
    assert_eq!(g.effects.len(), 2);
    assert_eq!(g.effects["Fine"].chance.unwrap().points(), 100.0);
    assert_eq!(g.effects["Weird"].chance, None);
    assert_eq!(g.effects["Weird"].duration, None);
    // Brains: the id-less and non-object entries are dropped.
    assert_eq!(g.brains.len(), 1);
}

#[test]
fn strict_mode_fails_on_the_first_error() {
    let opts = LoadOptions {
        strict: true,
        deny_unknown: false,
    };
    match load_dir_with(fixture("install_broken"), &opts) {
        Err(Error::Strict { count, first }) => {
            assert!(count >= 12);
            assert_eq!(first.severity, Severity::Error);
            assert!(first.file.is_some());
        }
        other => panic!(
            "expected strict failure, got {:?}",
            other.map(|g| g.report.issues.len())
        ),
    }
    // A clean install passes strict mode, but not when unknown fields are denied.
    assert!(load_dir_with(fixture("install_min"), &opts).is_ok());
    let deny = LoadOptions {
        strict: true,
        deny_unknown: true,
    };
    assert!(matches!(
        load_dir_with(fixture("install_min"), &deny),
        Err(Error::Strict { .. })
    ));
}

#[test]
fn bad_roots_are_errors_not_panics() {
    assert!(matches!(
        load_dir(fixture("does_not_exist")),
        Err(Error::BadRoot { .. })
    ));
    // A file instead of a directory.
    let file = fixture("install_min").join("shared/rules.json");
    assert!(matches!(load_dir(file), Err(Error::BadRoot { .. })));
    // A directory with no game data.
    let empty = fixture("no_data");
    assert!(matches!(load_dir(empty), Err(Error::NoData(_))));
}

#[test]
fn summary_lists_counts_unknowns_and_issues() {
    let g = load_dir(fixture("install_broken")).unwrap();
    let text = g.summary(&dd_data::SummaryOptions::default());
    assert!(
        text.contains("Issues:") && text.contains("json-syntax"),
        "{text}"
    );
    assert!(text.contains("NEEDS ATTENTION"));
    let g = load_dir(fixture("install_min")).unwrap();
    let text = g.summary(&dd_data::SummaryOptions { max_items: 3 });
    assert!(text.contains("hero classes   3 ("), "{text}");
    assert!(text.contains("OK: no errors"));
    assert!(text.contains("Unresolved references: 0"));
    assert!(text.contains("hero.combat_skill.required_performer_hp_range"));
    // A7a census: trait ids with their act-out rows, and the onset numbers.
    assert!(text.contains("Traits: id, type"), "{text}");
    assert!(text.contains("test_fearful"));
    assert!(text.contains("bark_stress:4=6"));
    assert!(text.contains("effectiveDifficultyAfflictionOnsetModifiers=[0.0, -0.05, -0.1]"));
}

#[test]
fn cli_runs_on_a_fixture() {
    let exe = env!("CARGO_BIN_EXE_dd-data-check");
    let out = std::process::Command::new(exe)
        .arg(fixture("install_min"))
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("OK: no errors"));
    let out = std::process::Command::new(exe)
        .arg(fixture("install_broken"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let out = std::process::Command::new(exe)
        .args(["--strict"])
        .arg(fixture("install_broken"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("strict mode"));
    let out = std::process::Command::new(exe)
        .arg(fixture("no_such_dir"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let out = std::process::Command::new(exe)
        .arg("--bogus")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}
