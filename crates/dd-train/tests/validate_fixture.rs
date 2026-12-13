//! Integration test: text snapshots (synthetic, invented content) through the
//! loader and the harness; one consistent pair and one pair with deliberate
//! mismatches.

use std::collections::BTreeSet;
use std::path::PathBuf;

use dd_train::validate::{RuleId, load_snapshot, validate};

fn fx(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/validate")
        .join(name)
}

#[test]
fn consistent_pair_has_no_findings() {
    let c = dd_sim::synthetic::content();
    let b = load_snapshot(&fx("before.snap")).unwrap();
    let a = load_snapshot(&fx("after_ok.snap")).unwrap();
    let r = validate(&c, &b, &a, 256).unwrap();
    assert!(r.clean(), "{}", r.to_text());
}

#[test]
fn deliberate_mismatches_name_their_rules() {
    let c = dd_sim::synthetic::content();
    let b = load_snapshot(&fx("before.snap")).unwrap();
    let a = load_snapshot(&fx("after_bad.snap")).unwrap();
    let r = validate(&c, &b, &a, 256).unwrap();
    let rules: BTreeSet<RuleId> = r.findings.iter().map(|f| f.rule).collect();
    for want in [
        RuleId::DamageRoll,
        RuleId::StatusEffects,
        RuleId::MonsterDeath,
        RuleId::StressEffects,
    ] {
        assert!(rules.contains(&want), "missing {want:?}\n{}", r.to_text());
    }
    assert!(r.to_json().contains("\"clean\":false"));
}
