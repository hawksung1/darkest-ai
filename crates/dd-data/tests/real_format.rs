//! Regression tests for format quirks found when `dd-data-check` first ran on
//! a copy of the real install (2026-12-10). Every fixture here is synthetic:
//! ids, names and numbers are invented; only the *shape* of each line
//! follows what the real files do.

use std::fs;
use std::path::{Path, PathBuf};

use dd_data::monster::{MonsterDmg, parse_monster};
use dd_data::{Diagnostics, IntRange, IssueCode, Severity, load_dir};

fn temp_tree(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dd-data-real-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(root: &Path, rel: &str, bytes: &[u8]) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, bytes).unwrap();
}

const MONSTER: &str = "display: .size 1\r
enemy_type: .id \"synthetic\"\r
stats: .hp 10 .def 5% .prot 0 .spd 3 .stun_resist 10% .poison_resist 10% .bleed_resist 10% .debuff_resist 10% .move_resist 10%\r
skill: .id \"poke\" .type \"melee\" .atk 80% .dmg 1 3 .crit 2% .launch 12 .target 12\r
skill: .id \"grow\" .type \"ranged\" .atk 100% .dmg 0 0 .crit 0% .launch 4321 .target `@4321\r
riposte_skill: .id \"riposte1\" .level 0 .type \"melee\" .atk 90% .dmg 2 4 .crit 3% .launch 1234 .target 1234 .is_crit_valid True\r
crit: .effects \"syn_on_crit\"\r
crit: .is_valid_effects_target false\r
tag: .id \"syn_tag\"\r
loot: .code \"\" .count \r
loot: .syn_reward_class_id syn_value\r
";

#[test]
fn monster_quirks_parse_without_errors() {
    let mut d = Diagnostics::new();
    let m = parse_monster("syn_mon_A", MONSTER, &mut d);
    assert_eq!(d.error_count(), 0, "{:?}", d.issues);
    // Stray backtick before a target list: warned, list kept.
    let grow = m.skill("grow").unwrap();
    assert!(grow.target.unwrap().at_prefix);
    assert_eq!(grow.target.unwrap().ranks.len(), 4);
    assert!(
        d.issues
            .iter()
            .any(|i| i.code == IssueCode::StrayValue && i.severity == Severity::Warning)
    );
    // Monster riposte: damage range, launch/target/crit flag modelled.
    let r = &m.riposte_skills[0];
    assert_eq!(r.dmg, Some(MonsterDmg::Range(IntRange { min: 2, max: 4 })));
    assert_eq!(r.launch.unwrap().len(), 4);
    assert_eq!(r.target.unwrap().ranks.len(), 4);
    assert_eq!(r.is_crit_valid, Some(true));
    // Split `crit:` rows fold into one record.
    let c = m.crit.as_ref().unwrap();
    assert_eq!(c.effects, ["syn_on_crit"]);
    assert_eq!(c.is_valid_effects_target, Some(false));
    assert_eq!(m.tags, ["syn_tag"]);
    // `.count` with no value is absent, not 0; a loot row without `.code`
    // is kept as an unmodelled record.
    assert_eq!(m.loot.len(), 1);
    assert_eq!(m.loot[0].count, None);
    assert!(m.other_records.iter().any(|r| r.name == "loot"));
}

#[test]
fn hero_riposte_keeps_a_percentage() {
    let text = "riposte_skill: .id \"riposte1\" .level 0 .type \"melee\" .atk 85% .dmg 0% .crit 5% .launch 1234 .target 1234 .is_crit_valid True \r\n";
    let mut d = Diagnostics::new();
    let h = dd_data::hero::parse_hero("syn_hero", text, &mut d);
    assert_eq!(d.error_count(), 0, "{:?}", d.issues);
    assert!(matches!(
        h.riposte_skills[0].dmg,
        Some(MonsterDmg::Modifier(_))
    ));
}

const EFFECTS: &str = "//-------------------------\r
//Syn section\r
/--------------------------------------------------\r
effect: .name \"Syn A\" .target \"target\" .chance 100% .stun 1 .on_hit true .on_miss false\r
------------------------------------------------------------\r
// stress attacks\r
effect: .name \"Syn B\" .target \"performer\" target .chance 100% .health_damage 3 .on_hit true .on_miss false\r
effect: .name \"Syn C\" .target \"target\". chance 50% .buff_ids \"SYN_BUFF\" .duration 3 .on_hit true .on_miss false\r
";

#[test]
fn effect_file_rulers_and_typos() {
    let mut d = Diagnostics::new();
    let (list, _) = dd_data::effects::parse_effects(EFFECTS, &mut d);
    assert_eq!(d.error_count(), 0, "{:?}", d.issues);
    assert_eq!(list.len(), 3);
    let b = list.iter().find(|e| e.name == "Syn B").unwrap();
    assert_eq!(b.target, Some(dd_data::effects::EffectTarget::Performer));
    let c = list.iter().find(|e| e.name == "Syn C").unwrap();
    // `. chance 50%` is read as `.chance 50%` (with a warning).
    assert_eq!(c.chance.map(|p| p.points()), Some(50.0));
    assert_eq!(
        d.issues
            .iter()
            .filter(|i| i.code == IssueCode::StrayValue)
            .count(),
        2
    );
}

#[test]
fn modes_binary_files_and_mode_effects() {
    let root = temp_tree("modes");
    let base = "effect: .name \"Syn Shared\" .target \"target\" .chance 100% .stress 10 .on_hit true .on_miss false\r\n";
    let alt = "effect: .name \"Syn Shared\" .target \"target\" .chance 100% .stress 8 .on_hit true .on_miss false\r\n";
    write(&root, "effects/base.effects.darkest", base.as_bytes());
    write(&root, "effects/mode.effects.darkest", alt.as_bytes());
    write(
        &root,
        "modes/syn_mode/effects/mode.effects.darkest",
        alt.as_bytes(),
    );
    write(
        &root,
        "modes/syn_mode/monsters/syn_mon/syn_mon_A/syn_mon_A.info.darkest",
        MONSTER.as_bytes(),
    );
    write(
        &root,
        "dlc/999_syn/features/x/modes/syn_mode/shared/rules.json",
        b"{}",
    );
    write(
        &root,
        "dlc/998_syn_mp/raid/ai/syn.monster_brains.json",
        b"\x00\x01binary\x00",
    );
    let data = load_dir(&root).unwrap();
    // Mode folders are not merged into the base set.
    assert!(data.monsters.is_empty());
    assert_eq!(data.effects.len(), 1);
    assert_eq!(data.effects["Syn Shared"].params.int("stress"), Some(10));
    // The top-level mode file is kept apart, not reported as a duplicate.
    assert_eq!(
        data.mode_effects["Syn Shared"].params.int("stress"),
        Some(8)
    );
    assert!(
        !data
            .report
            .issues
            .iter()
            .any(|i| i.code == IssueCode::DuplicateId)
    );
    // A binary file under a text name: skipped with a warning only.
    assert_eq!(data.report.error_count(), 0, "{:?}", data.report.issues);
    assert!(
        data.report
            .issues
            .iter()
            .any(|i| i.code == IssueCode::Encoding && i.severity == Severity::Warning)
    );
    let _ = fs::remove_dir_all(&root);
}
