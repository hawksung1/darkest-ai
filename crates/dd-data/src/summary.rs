//! Human-readable summary of a load, used by the `dd-data-check` binary.

use std::collections::BTreeMap;
use std::fmt::Write;

use crate::diag::Severity;
use crate::loader::GameData;

/// Limits for [`GameData::summary`].
#[derive(Debug, Clone, Copy)]
pub struct SummaryOptions {
    /// Maximum number of individual issues / unknown items / references printed
    /// per section (counts are always complete).
    pub max_items: usize,
}

impl Default for SummaryOptions {
    fn default() -> Self {
        SummaryOptions { max_items: 15 }
    }
}

impl GameData {
    /// Counts, per-class tables, issues, unknown fields and unresolved
    /// references as plain text.
    pub fn summary(&self, opts: &SummaryOptions) -> String {
        let mut s = String::new();
        let r = &self.report;
        let _ = writeln!(s, "Install: {}", self.root.display());
        let _ = writeln!(s, "\nFiles parsed: {}", r.total_files());
        for (kind, n) in &r.files {
            let _ = writeln!(s, "  {:<8} {n}", kind.as_str());
        }

        let skill_rows: usize = self.heroes.values().map(|h| h.skills.len()).sum();
        let monster_skills: usize = self.monsters.values().map(|m| m.skills.len()).sum();
        let diseases = self
            .quirks
            .values()
            .filter(|q| q.is_disease == Some(true))
            .count();
        let desires: usize = self
            .brains
            .values()
            .map(|b| {
                b.skill_selection_desires.len()
                    + b.target_selection_desires.len()
                    + b.bonus_initiative_desires.len()
            })
            .sum();
        let _ = writeln!(s, "\nData loaded");
        let _ = writeln!(
            s,
            "  hero classes   {} ({skill_rows} skill rows)",
            self.heroes.len()
        );
        let _ = writeln!(
            s,
            "  monsters       {} ({monster_skills} skills)",
            self.monsters.len()
        );
        let _ = writeln!(s, "  effects        {}", self.effects.len());
        let _ = writeln!(s, "  buffs          {}", self.buffs.len());
        let _ = writeln!(s, "  trinkets       {}", self.trinkets.len());
        let _ = writeln!(
            s,
            "  quirks         {} ({diseases} diseases)",
            self.quirks.len()
        );
        let _ = writeln!(s, "  traits         {}", self.traits.len());
        let _ = writeln!(
            s,
            "  monster brains {} ({desires} desires)",
            self.brains.len()
        );
        match &self.rules {
            Some(r) => {
                let _ = writeln!(
                    s,
                    "  rules          {} numbers, {} flags, {} darkness bands",
                    r.scalars.len(),
                    r.flags.len(),
                    r.darkness_range_table.len()
                );
            }
            None => {
                let _ = writeln!(s, "  rules          not found (shared/rules.json)");
            }
        }

        if !self.traits.is_empty() {
            let _ = writeln!(
                s,
                "\nTraits: id, type, onset fields, act-out ids with weights (A7a census)"
            );
            s.push_str(&crate::traits::act_out_census(&self.traits));
        }
        if let Some(r) = &self.rules {
            // Onset numbers of the rules file (A7a): which keys exist and
            // their values settle the virtue-or-affliction chance.
            let keys: Vec<String> = r
                .scalars
                .iter()
                .filter(|(k, _)| k.starts_with("affliction_") || k.starts_with("stress_affliction"))
                .map(|(k, v)| format!("{k}={v}"))
                .collect();
            if !keys.is_empty() || !r.affliction_onset_modifiers.is_empty() {
                let _ = writeln!(
                    s,
                    "  rules onset keys: {}; effectiveDifficultyAfflictionOnsetModifiers={:?}",
                    keys.join(" "),
                    r.affliction_onset_modifiers
                );
            }
        }

        if !self.heroes.is_empty() {
            let _ = writeln!(
                s,
                "\nHero classes: id, distinct skills / rows, weapons, armours, modes"
            );
            for h in self.heroes.values() {
                let _ = writeln!(
                    s,
                    "  {:<22} {:>2} / {:>3}  w{} a{} m{}",
                    h.id,
                    h.skill_ids().len(),
                    h.skills.len(),
                    h.weapons.len(),
                    h.armours.len(),
                    h.modes.len()
                );
            }
        }

        let errors = r.error_count();
        let warnings = r.warning_count();
        let _ = writeln!(s, "\nIssues: {errors} errors, {warnings} warnings");
        let mut by_code: BTreeMap<(Severity, &str), usize> = BTreeMap::new();
        for i in &r.issues {
            *by_code.entry((i.severity, i.code.as_str())).or_insert(0) += 1;
        }
        for ((sev, code), n) in by_code.iter().rev() {
            let _ = writeln!(s, "  {sev:<7} {code:<22} {n}");
        }
        let mut shown = 0;
        for sev in [Severity::Error, Severity::Warning] {
            for i in r.issues.iter().filter(|i| i.severity == sev) {
                if shown >= opts.max_items {
                    break;
                }
                let _ = writeln!(s, "    {i}");
                shown += 1;
            }
        }
        if r.issues.len() > shown {
            let _ = writeln!(s, "    ... {} more", r.issues.len() - shown);
        }

        let _ = writeln!(
            s,
            "\nUnknown fields (kept, not understood): {} kinds",
            r.unknown_fields.len()
        );
        let mut unknown: Vec<_> = r.unknown_fields.iter().collect();
        unknown.sort_by(|a, b| b.1.count.cmp(&a.1.count).then(a.0.cmp(b.0)));
        for ((scope, name), stat) in unknown.iter().take(opts.max_items * 3) {
            let at = stat
                .example
                .file
                .as_ref()
                .map(|f| match stat.example.pos {
                    Some(p) => format!("{}:{p}", f.display()),
                    None => format!(
                        "{} {}",
                        f.display(),
                        stat.example.path.as_deref().unwrap_or("")
                    ),
                })
                .unwrap_or_default();
            let _ = writeln!(s, "  {scope}.{name:<34} x{:<6} e.g. {at}", stat.count);
        }
        if unknown.len() > opts.max_items * 3 {
            let _ = writeln!(s, "  ... {} more kinds", unknown.len() - opts.max_items * 3);
        }

        let _ = writeln!(
            s,
            "\nUnknown record kinds (kept in other_records): {}",
            r.unknown_records.len()
        );
        for ((scope, name), stat) in r.unknown_records.iter().take(opts.max_items * 3) {
            let _ = writeln!(s, "  {scope}.{name:<34} x{}", stat.count);
        }

        let dangling = self.dangling_references();
        let _ = writeln!(s, "\nUnresolved references: {}", dangling.len());
        for d in dangling.iter().take(opts.max_items) {
            let _ = writeln!(s, "  {} -> missing {} `{}`", d.from, d.kind, d.missing);
        }
        if dangling.len() > opts.max_items {
            let _ = writeln!(s, "  ... {} more", dangling.len() - opts.max_items);
        }

        let verdict = if errors == 0 {
            "OK: no errors"
        } else {
            "NEEDS ATTENTION: errors found"
        };
        let _ = writeln!(s, "\n{verdict}");
        s
    }
}
