//! Campaign-mode override layers (`modes/<mode>`, `dlc/**/modes/<mode>`).
//!
//! The loader skips `modes/` (merging a layer into the base set would replace
//! or duplicate base definitions, see `loader::SKIP_DIRS`). This module reads
//! each layer on its own into a [`ModeOverlay`] and applies it to a loaded
//! base [`GameData`] with [`apply_mode`], producing a new `GameData` plus a
//! [`ModeDiff`] that lists every rule, effect and monster the mode changed or
//! added. Read-only (CLAUDE.md rule 1).
//!
//! What a layer holds is inferred from the layout the loader documents
//! (copies of base `shared/rules.json`, effects and monsters with other
//! numbers [confirmed-install: `docs/design/dd-sim.md` ledger]). Nothing here
//! assumes which keys differ: the diff is computed, never listed by hand
//! [design]. Whether a layer replaces or is merged key by key over the base is
//! [unverified]; [`apply_mode`] merges key by key, which gives the same result
//! for a layer that is a full copy and keeps base values for a partial one.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::diag::{Diagnostics, FileKind, LoadReport};
use crate::effects::{self, Effect};
use crate::loader::{GameData, discover, read_text};
use crate::monster::{self, Monster};
use crate::rules::{self, Rules};

/// `rules.json` key holding the monster max HP multiplier delta of a mode.
pub const MONSTER_HP_KEY: &str = "new_game_plus_monster_max_hp_modifier";

/// One mode's override layer, as read from disk.
#[derive(Debug, Clone, Default)]
pub struct ModeOverlay {
    /// Directory name under `modes/` (`new_game_plus`, `bloodmoon`, `radiant`),
    /// the save's `game_mode` word.
    pub mode: String,
    /// Layer directory relative to the install root.
    pub dir: PathBuf,
    /// `shared/rules.json` of the layer, if present and readable.
    pub rules: Option<Rules>,
    /// Effects of the layer by name.
    pub effects: BTreeMap<String, Effect>,
    /// Monsters of the layer by variant id.
    pub monsters: BTreeMap<String, Monster>,
    /// Problems found while reading the layer.
    pub report: LoadReport,
}

/// A changed top-level `rules.json` entry.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleChange {
    /// Key in the file (tables use their table name).
    pub key: String,
    /// Base value rendered as text, `None` if the base lacks the key.
    pub base: Option<String>,
    /// Mode value rendered as text.
    pub mode: String,
}

/// What a mode layer changes relative to the base data.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModeDiff {
    /// Mode name.
    pub mode: String,
    /// Rules whose value differs or that the base lacks, key order.
    pub rules: Vec<RuleChange>,
    /// Effects present in both with other contents.
    pub effects_changed: Vec<String>,
    /// Effects only the mode has.
    pub effects_added: Vec<String>,
    /// Monsters present in both with other contents.
    pub monsters_changed: Vec<String>,
    /// Monsters only the mode has ("extra monsters" of the mode).
    pub monsters_added: Vec<String>,
}

impl ModeDiff {
    /// True when the layer changes nothing.
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
            && self.effects_changed.is_empty()
            && self.effects_added.is_empty()
            && self.monsters_changed.is_empty()
            && self.monsters_added.is_empty()
    }

    /// The change of one rule key, if any.
    pub fn rule(&self, key: &str) -> Option<&RuleChange> {
        self.rules.iter().find(|c| c.key == key)
    }
}

/// Reads one layer directory (`dir` is absolute, `rel` relative to the root).
pub fn load_overlay(root: &Path, rel: &Path, mode: &str) -> ModeOverlay {
    let layer = root.join(rel);
    let mut ov = ModeOverlay {
        mode: mode.to_owned(),
        dir: rel.to_path_buf(),
        ..ModeOverlay::default()
    };
    let (found, walk_diag) = discover(&layer);
    ov.report.absorb(walk_diag, Path::new(""));
    for f in &found {
        let mut diag = Diagnostics::new();
        let Some(text) = read_text(&layer.join(&f.rel), &mut diag) else {
            ov.report.absorb(diag, &f.rel);
            continue;
        };
        match f.kind {
            FileKind::Rules => {
                if let Some(r) = rules::parse_rules(&text, &mut diag)
                    && ov.rules.is_none()
                {
                    ov.rules = Some(r);
                }
            }
            FileKind::Effects => {
                for e in effects::parse_effects(&text, &mut diag).0 {
                    ov.effects.entry(e.name.clone()).or_insert(e);
                }
            }
            FileKind::Monster => {
                let mut m = monster::parse_monster(&f.id, &text, &mut diag);
                m.family = f.family.clone();
                ov.monsters.entry(m.id.clone()).or_insert(m);
            }
            // Heroes, buffs, quirks, traits and brains in a layer are not
            // applied (none known to differ); counted so a real run shows it.
            _ => {}
        }
        *ov.report.files.entry(f.kind).or_insert(0) += 1;
        ov.report.absorb(diag, &f.rel);
    }
    ov
}

/// Reads every mode layer of an install: `modes/<mode>` first, then
/// `dlc/**/modes/<mode>` (depth at most 4). When a mode name appears twice the
/// first one found wins (base before DLC, then by path).
pub fn load_mode_overlays(root: impl AsRef<Path>) -> BTreeMap<String, ModeOverlay> {
    let root = root.as_ref();
    let mut out = BTreeMap::new();
    let mut mode_dirs: Vec<PathBuf> = vec![PathBuf::from("modes")];
    let mut stack = vec![(PathBuf::from("dlc"), 0u8)];
    while let Some((dir, depth)) = stack.pop() {
        if depth > 4 {
            continue;
        }
        let Ok(rd) = fs::read_dir(root.join(&dir)) else {
            continue;
        };
        let mut subs: Vec<PathBuf> = rd
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| dir.join(e.file_name()))
            .collect();
        subs.sort();
        for d in subs.into_iter().rev() {
            if d.file_name().is_some_and(|n| n == "modes") {
                mode_dirs.push(d);
            } else {
                stack.push((d, depth + 1));
            }
        }
    }
    for md in mode_dirs {
        let Ok(rd) = fs::read_dir(root.join(&md)) else {
            continue;
        };
        let mut names: Vec<String> = rd
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        for name in names {
            if out.contains_key(&name) {
                continue;
            }
            let ov = load_overlay(root, &md.join(&name), &name);
            out.insert(name, ov);
        }
    }
    out
}

/// Maps known misspellings of mode `rules.json` keys to the base spelling.
pub fn canonical_key(k: &str) -> String {
    match k {
        "exessCritMult" => "excessCritMult".to_owned(),
        other => other.to_owned(),
    }
}

fn num(v: f64) -> String {
    format!("{v}")
}

/// Merges a mode's rules over the base rules key by key and lists the changes.
/// Scalars and flags replace; a table replaces only when the mode's table is
/// non-empty; `other` keys replace.
pub fn merge_rules(base: &Rules, mode: &Rules) -> (Rules, Vec<RuleChange>) {
    let mut out = base.clone();
    let mut ch = Vec::new();
    for (k, v) in &mode.scalars {
        // The three real mode copies spell `excessCritMult` as
        // `exessCritMult` (game typo, measured 2026-12-13): same key.
        let k = canonical_key(k);
        let b = base.scalars.get(&k).copied();
        if b != Some(*v) {
            ch.push(RuleChange {
                key: k.clone(),
                base: b.map(num),
                mode: num(*v),
            });
        }
        out.scalars.insert(k, *v);
    }
    for (k, v) in &mode.flags {
        let b = base.flags.get(k).copied();
        if b != Some(*v) {
            ch.push(RuleChange {
                key: k.clone(),
                base: b.map(|x| x.to_string()),
                mode: v.to_string(),
            });
        }
        out.flags.insert(k.clone(), *v);
    }
    macro_rules! table {
        ($field:ident, $name:expr) => {
            if !mode.$field.is_empty() {
                if mode.$field != base.$field {
                    ch.push(RuleChange {
                        key: $name.to_owned(),
                        base: (!base.$field.is_empty()).then(|| format!("{:?}", base.$field)),
                        mode: format!("{:?}", mode.$field),
                    });
                }
                out.$field = mode.$field.clone();
            }
        };
    }
    table!(player_crit_multiplier_table, "player_crit_multiplier_table");
    table!(
        monster_crit_multiplier_table,
        "monster_crit_multiplier_table"
    );
    table!(darkness_range_table, "darkness.range_table");
    table!(meals_table, "meals_table");
    table!(
        affliction_onset_modifiers,
        "effectiveDifficultyAfflictionOnsetModifiers"
    );
    table!(stun_recovery_buffs, "stun_recovery_buffs");
    if mode.monster_crit.is_some() {
        if mode.monster_crit != base.monster_crit {
            ch.push(RuleChange {
                key: "monster_crit".into(),
                base: base.monster_crit.as_ref().map(|c| format!("{c:?}")),
                mode: format!("{:?}", mode.monster_crit),
            });
        }
        out.monster_crit = mode.monster_crit.clone();
    }
    if mode.player_crit.is_some() {
        if mode.player_crit != base.player_crit {
            ch.push(RuleChange {
                key: "player_crit".into(),
                base: base.player_crit.as_ref().map(|c| format!("{c:?}")),
                mode: format!("{:?}", mode.player_crit),
            });
        }
        out.player_crit = mode.player_crit.clone();
    }
    if mode.darkness_lowest_excluded.is_some() {
        if mode.darkness_lowest_excluded != base.darkness_lowest_excluded {
            ch.push(RuleChange {
                key: "darkness.lowest_excluded".into(),
                base: base.darkness_lowest_excluded.map(|b| b.to_string()),
                mode: format!("{:?}", mode.darkness_lowest_excluded),
            });
        }
        out.darkness_lowest_excluded = mode.darkness_lowest_excluded;
    }
    for (k, v) in &mode.other {
        if base.other.get(k) != Some(v) {
            ch.push(RuleChange {
                key: k.clone(),
                base: base.other.get(k).map(|x| x.to_string()),
                mode: v.to_string(),
            });
        }
        out.other.insert(k.clone(), v.clone());
    }
    ch.sort_by(|a, b| a.key.cmp(&b.key));
    (out, ch)
}

/// Applies a mode layer to base data: merged rules, mode effects replacing or
/// adding to the base effects, mode monsters replacing or adding to the base
/// monsters. The base `GameData` is not modified. A base without
/// `shared/rules.json` takes the layer's rules as they are.
pub fn apply_mode(base: &GameData, overlay: &ModeOverlay) -> (GameData, ModeDiff) {
    let mut data = base.clone();
    let mut diff = ModeDiff {
        mode: overlay.mode.clone(),
        ..ModeDiff::default()
    };
    if let Some(m) = &overlay.rules {
        match &base.rules {
            Some(b) => {
                let (merged, changes) = merge_rules(b, m);
                data.rules = Some(merged);
                diff.rules = changes;
            }
            None => {
                let (merged, changes) = merge_rules(&Rules::default(), m);
                data.rules = Some(merged);
                diff.rules = changes;
            }
        }
    }
    for (name, e) in &overlay.effects {
        match base.effects.get(name) {
            Some(b) if b == e => {}
            Some(_) => diff.effects_changed.push(name.clone()),
            None => diff.effects_added.push(name.clone()),
        }
        data.effects.insert(name.clone(), e.clone());
    }
    for (id, m) in &overlay.monsters {
        match base.monsters.get(id) {
            Some(b) if b == m => {}
            Some(_) => diff.monsters_changed.push(id.clone()),
            None => diff.monsters_added.push(id.clone()),
        }
        data.monsters.insert(id.clone(), m.clone());
    }
    (data, diff)
}

/// The monster max HP multiplier delta of a rules set
/// ([`MONSTER_HP_KEY`]), `None` if absent.
pub fn monster_hp_modifier(rules: &Rules) -> Option<f64> {
    rules.scalar(MONSTER_HP_KEY)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "dd-data-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ))
    }

    fn put(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    const BASE_RULES: &str = r#"{
      "new_game_plus_monster_max_hp_modifier": 0.15,
      "passed_turn_stress_dmg": 5,
      "stun_ends_turn": true,
      "player_crit_multiplier_table": [{"value": 1.5}],
      "monster_crit_multiplier_table": [{"value": 1.5}],
      "monster_crit": {"stress_chance": 1.0, "stress_damage": 10, "companion_stress_chance": 0.5, "companion_stress_damage": 5}
    }"#;
    const MODE_RULES: &str = r#"{
      "new_game_plus_monster_max_hp_modifier": 0.2,
      "passed_turn_stress_dmg": 5,
      "stun_ends_turn": false,
      "monster_crit_multiplier_table": [{"value": 1.75}],
      "monster_crit": {"stress_chance": 1.0, "stress_damage": 12, "companion_stress_chance": 0.5, "companion_stress_damage": 6},
      "synthetic_new_key": 3
    }"#;
    const SKELETON: &str = "display: .size 1\nstats: .hp 15 .def 5% .prot 0 .spd 2\nskill: .id \"hit\" .type \"melee\" .atk 70% .dmg 2 4 .crit 5% .launch 12 .target 12\n";
    const SKELETON_MODE: &str = "display: .size 1\nstats: .hp 15 .def 5% .prot 0 .spd 3\nskill: .id \"hit\" .type \"melee\" .atk 70% .dmg 2 4 .crit 5% .launch 12 .target 12\n";
    const EXTRA: &str = "display: .size 1\nstats: .hp 9 .def 0% .prot 0 .spd 1\n";

    fn base_data(root: &Path) -> GameData {
        put(root, "shared/rules.json", BASE_RULES);
        put(
            root,
            "monsters/syn_skel/syn_skel_A/syn_skel_A.info.darkest",
            SKELETON,
        );
        crate::load_dir(root).unwrap()
    }

    #[test]
    fn overlays_are_read_per_mode_and_diffed_against_the_base() {
        let root = tmp("modes-overlay");
        let base = base_data(&root);
        put(&root, "modes/new_game_plus/shared/rules.json", MODE_RULES);
        put(
            &root,
            "modes/new_game_plus/monsters/syn_skel/syn_skel_A/syn_skel_A.info.darkest",
            SKELETON_MODE,
        );
        put(
            &root,
            "modes/new_game_plus/monsters/syn_extra/syn_extra_A/syn_extra_A.info.darkest",
            EXTRA,
        );
        put(
            &root,
            "dlc/1_x/features/y/modes/bloodmoon/shared/rules.json",
            r#"{"new_game_plus_monster_max_hp_modifier": 0.25}"#,
        );
        let ovs = load_mode_overlays(&root);
        assert_eq!(
            ovs.keys().map(String::as_str).collect::<Vec<_>>(),
            ["bloodmoon", "new_game_plus"]
        );
        let (data, diff) = apply_mode(&base, &ovs["new_game_plus"]);
        let r = data.rules.as_ref().unwrap();
        assert_eq!(monster_hp_modifier(r), Some(0.2));
        assert_eq!(r.monster_crit_multiplier_table[0].value, Some(1.75));
        // Untouched by the mode: kept from the base.
        assert_eq!(r.player_crit_multiplier_table[0].value, Some(1.5));
        assert_eq!(r.monster_crit.as_ref().unwrap().amount, Some(12.0));
        assert_eq!(r.flag("stun_ends_turn"), Some(false));
        let keys: Vec<_> = diff.rules.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "monster_crit",
                "monster_crit_multiplier_table",
                "new_game_plus_monster_max_hp_modifier",
                "stun_ends_turn",
                "synthetic_new_key",
            ]
        );
        let hp = diff.rule(MONSTER_HP_KEY).unwrap();
        assert_eq!(hp.base.as_deref(), Some("0.15"));
        assert_eq!(hp.mode, "0.2");
        assert_eq!(diff.rule("synthetic_new_key").unwrap().base, None);
        assert_eq!(diff.monsters_changed, ["syn_skel_A"]);
        assert_eq!(diff.monsters_added, ["syn_extra_A"]);
        assert_eq!(
            data.monsters["syn_skel_A"].family.as_deref(),
            Some("syn_skel")
        );
        assert_eq!(base.monsters.len(), 1, "the base data is not modified");
        // The bloodmoon layer is a partial rules file: only its key changes.
        let (_, d2) = apply_mode(&base, &ovs["bloodmoon"]);
        assert_eq!(d2.rules.len(), 1);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_exess_crit_typo_is_the_same_key() {
        let root = tmp("modes-typo");
        put(
            &root,
            "shared/rules.json",
            r#"{"excessCritMult": 0.5, "a": 1}"#,
        );
        let base = crate::load_dir(&root).unwrap();
        put(
            &root,
            "modes/x/shared/rules.json",
            r#"{"exessCritMult": 0.5, "a": 2}"#,
        );
        let ovs = load_mode_overlays(&root);
        let (data, diff) = apply_mode(&base, &ovs["x"]);
        let keys: Vec<_> = diff.rules.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(keys, ["a"], "no spurious change for the typo");
        let r = data.rules.unwrap();
        assert_eq!(r.scalar("excessCritMult"), Some(0.5));
        assert_eq!(r.scalar("exessCritMult"), None);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_identical_layer_has_an_empty_diff_and_effects_merge() {
        let root = tmp("modes-same");
        let base = base_data(&root);
        put(&root, "modes/radiant/shared/rules.json", BASE_RULES);
        let ovs = load_mode_overlays(&root);
        let (_, diff) = apply_mode(&base, &ovs["radiant"]);
        assert!(diff.is_empty(), "{diff:?}");
        // Effects: one changed, one added.
        put(
            &root,
            "effects/base.effects.darkest",
            "effect: .name \"E1\" .target \"performer\" .chance 50% .dotBleed 1 .duration 2\n",
        );
        let base = crate::load_dir(&root).unwrap();
        put(
            &root,
            "modes/radiant/effects/mode.effects.darkest",
            "effect: .name \"E1\" .target \"performer\" .chance 60% .dotBleed 1 .duration 2\neffect: .name \"E2\" .target \"performer\" .chance 50% .dotBleed 1 .duration 2\n",
        );
        let ovs = load_mode_overlays(&root);
        let (data, diff) = apply_mode(&base, &ovs["radiant"]);
        assert_eq!(diff.effects_changed, ["E1"]);
        assert_eq!(diff.effects_added, ["E2"]);
        assert_eq!(data.effects.len(), 2);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_missing_modes_dir_gives_no_overlays_and_no_base_rules_take_the_layer() {
        let root = tmp("modes-none");
        fs::create_dir_all(&root).unwrap();
        assert!(load_mode_overlays(&root).is_empty());
        put(&root, "modes/x/shared/rules.json", MODE_RULES);
        let ovs = load_mode_overlays(&root);
        let (data, diff) = apply_mode(&GameData::default(), &ovs["x"]);
        assert!(data.rules.is_some());
        assert!(diff.rules.iter().all(|c| c.base.is_none()));
        let _ = fs::remove_dir_all(&root);
    }
}
