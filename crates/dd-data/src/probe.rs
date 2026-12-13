//! `dd-data-check --probe`: check the parser's guessed semantics against the
//! real install, and produce a short summary the user can paste back.
//!
//! The parser (and the simulator built on it) rests on guesses taken from
//! third-party notes, see `docs/research/darkest-format.md`. The probe
//! re-reads the install read-only and, for each guess, prints the parsed
//! values and a verdict:
//!
//! * [`Verdict::Pass`]: the files contain evidence that fits the guess and none
//!   that contradicts it. This is consistency, not proof.
//! * [`Verdict::Unknown`]: the data alone cannot settle it (for example the order
//!   of `.move a b` needs an in-game tooltip), or the data contradicts the
//!   guess, or there was nothing to check. The details say which.
//!
//! Two texts come out:
//!
//! * [`ProbeReport::details`]: the parsed values with game ids (skill, class and
//!   effect ids), for the user to compare with in-game tooltips. Local use.
//! * [`ProbeReport::summary`]: compact and redacted: counts, shapes, schema key
//!   names and verdicts only. It holds no hero, monster, skill, effect, buff
//!   or other game ids, no player data and no path except the last folder
//!   name of the install (for example `DarkestDungeon`). Safe to paste back.
//!   Every string in it passes [`token`].

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use crate::darkest::lex;
use crate::diag::{Diagnostics, FileKind, IssueCode};
use crate::effects::KNOWN_EFFECT_KEYS;
use crate::loader::{GameData, discover, read_text};
use crate::values::{MoveSpec, RankSet, TargetSpec};

/// Core keys every effect has (typed in `Effect`, not listed in
/// [`KNOWN_EFFECT_KEYS`]).
const CORE_EFFECT_KEYS: &[&str] = &[
    "name", "target", "chance", "on_hit", "on_miss", "duration", "buff_ids",
];

/// `shared/rules.json` numbers that `dd-sim` reads (`rules.rs`,
/// `SimRules::with_data`). Kept here only to report which of them the install
/// has; if the simulator starts reading another key, add it here.
pub const SIM_RULE_KEYS: &[&str] = &[
    "consecutive_miss_reduction_acc_buff",
    "killing_blow_relief_chance",
    "killing_blow_stress_relief",
    "deaths_door_companion_stress_chance",
    "deaths_door_companion_stress_dmg",
    "deaths_door_self_stress_chance",
    "deaths_door_self_stress_dmg",
    "death_party_stress_chance",
    "death_party_stress_damage",
    "passed_turn_stress_dmg",
];

/// Record kinds whose `.target` and `.launch` hold rank lists.
const RANK_RECORDS: &[&str] = &[
    "combat_skill",
    "skill",
    "combat_move_skill",
    "riposte_skill",
];

/// Verdict of one probe check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The files fit the guess and nothing contradicts it (not a proof).
    Pass,
    /// Not settled by the files alone, contradicted, or nothing to check.
    Unknown,
}

impl Verdict {
    /// `PASS` or `UNKNOWN`.
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Pass => "PASS",
            Verdict::Unknown => "UNKNOWN",
        }
    }
}

/// One checked guess.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// Stable short id, for example `target-at`.
    pub id: &'static str,
    /// The guess, in one line.
    pub guess: &'static str,
    /// Verdict.
    pub verdict: Verdict,
    /// Why, in counts only (no game ids): safe for the paste-back summary.
    pub why: String,
}

/// Limits for the detail text.
#[derive(Debug, Clone, Copy)]
pub struct ProbeOptions {
    /// Items printed per list in the details.
    pub max_items: usize,
}

impl Default for ProbeOptions {
    fn default() -> Self {
        ProbeOptions { max_items: 15 }
    }
}

/// Result of [`probe`].
#[derive(Debug, Clone)]
pub struct ProbeReport {
    /// One verdict per guess.
    pub findings: Vec<Finding>,
    /// Parsed values with game ids, for comparing with in-game tooltips.
    pub details: String,
    /// Compact redacted text to paste back.
    pub summary: String,
}

impl ProbeReport {
    /// Number of findings with `verdict`.
    pub fn count(&self, verdict: Verdict) -> usize {
        self.findings
            .iter()
            .filter(|f| f.verdict == verdict)
            .count()
    }
}

/// A string that is safe to print in the paste-back summary: 1 to 48 ASCII
/// letters, digits, `_`, `-`, `.` or `:`; anything else becomes `<redacted>`.
pub fn token(text: &str) -> String {
    let ok = !text.is_empty()
        && text.len() <= 48
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'));
    if ok {
        text.to_owned()
    } else {
        "<redacted>".to_owned()
    }
}

/// The last folder name of the install path, as a [`token`] (the only part of
/// the path that is printed).
pub fn folder_name(root: &Path) -> String {
    let text = root.to_string_lossy();
    let last = text
        .split(['/', '\\'])
        .rfind(|part| !part.is_empty())
        .unwrap_or("");
    token(last)
}

#[derive(Clone, Copy, Default)]
struct Forms {
    valueless: usize,
    true_: usize,
    false_: usize,
    other: usize,
}

/// What the raw `.darkest` files say, independent of the typed parsers.
#[derive(Default)]
struct RawScan {
    files: usize,
    unreadable: usize,
    /// (record name, key) -> how the key was written.
    forms: BTreeMap<(String, String), Forms>,
    rank_values: usize,
    quoted_rank_values: usize,
    effect_records: usize,
    effect_keys: BTreeMap<String, usize>,
}

fn raw_scan(root: &Path) -> RawScan {
    let mut scan = RawScan::default();
    let (found, _) = discover(root);
    for f in found {
        if !matches!(
            f.kind,
            FileKind::Hero | FileKind::Monster | FileKind::Effects
        ) {
            continue;
        }
        let mut diag = Diagnostics::new();
        let Some(text) = read_text(&root.join(&f.rel), &mut diag) else {
            scan.unreadable += 1;
            continue;
        };
        scan.files += 1;
        for rec in lex(&text, &mut diag) {
            let is_effect = rec.name == "effect";
            if is_effect {
                scan.effect_records += 1;
            }
            for field in &rec.fields {
                let forms = scan
                    .forms
                    .entry((rec.name.clone(), field.name.clone()))
                    .or_default();
                match field.tokens.as_slice() {
                    [] => forms.valueless += 1,
                    [t] if !t.quoted && t.text.eq_ignore_ascii_case("true") => forms.true_ += 1,
                    [t] if !t.quoted && t.text.eq_ignore_ascii_case("false") => forms.false_ += 1,
                    _ => forms.other += 1,
                }
                if is_effect {
                    *scan.effect_keys.entry(field.name.clone()).or_insert(0) += 1;
                }
                if RANK_RECORDS.contains(&rec.name.as_str())
                    && matches!(field.name.as_str(), "target" | "launch")
                {
                    for t in &field.tokens {
                        scan.rank_values += 1;
                        scan.quoted_rank_values += usize::from(t.quoted);
                    }
                }
            }
        }
    }
    scan
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Category {
    Heal,
    Attack,
    Other,
}

impl Category {
    fn name(self) -> &'static str {
        match self {
            Category::Heal => "heal",
            Category::Attack => "attack",
            Category::Other => "other",
        }
    }
}

/// One skill row, hero or monster.
struct Row {
    side: &'static str,
    owner: String,
    id: String,
    level: Option<u8>,
    category: Category,
    target: Option<TargetSpec>,
    launch: Option<RankSet>,
    mv: Option<MoveSpec>,
}

fn rows(data: &GameData) -> Vec<Row> {
    let mut out = Vec::new();
    for h in data.heroes.values() {
        for s in &h.skills {
            let category = if s.heal.is_some() {
                Category::Heal
            } else if s.atk.is_some_and(|a| a.points() > 0.0) {
                Category::Attack
            } else {
                Category::Other
            };
            out.push(Row {
                side: "hero",
                owner: h.id.clone(),
                id: s.id.clone(),
                level: Some(s.level),
                category,
                target: s.target,
                launch: s.launch,
                mv: s.move_,
            });
        }
        for s in &h.move_skills {
            out.push(Row {
                side: "hero",
                owner: h.id.clone(),
                id: s.id.clone(),
                level: s.level,
                category: Category::Other,
                target: None,
                launch: s.launch,
                mv: s.move_,
            });
        }
    }
    for m in data.monsters.values() {
        for s in &m.skills {
            let category = if s.heal.is_some() {
                Category::Heal
            } else if s.atk.is_some_and(|a| a.points() > 0.0) {
                Category::Attack
            } else {
                Category::Other
            };
            out.push(Row {
                side: "monster",
                owner: m.id.clone(),
                id: s.id.clone(),
                level: s.level,
                category,
                target: s.target,
                launch: s.launch,
                mv: s.move_,
            });
        }
    }
    out
}

/// `@~?` flags plus ranks, for example `~@123`.
fn target_text(t: &TargetSpec) -> String {
    format!(
        "{}{}{}{}",
        if t.at_prefix { "@" } else { "" },
        if t.tilde_prefix { "~" } else { "" },
        if t.question_prefix { "?" } else { "" },
        t.ranks
    )
}

/// The same without the rank digits, plus how many ranks: `~@(3)`. Holds no id.
fn target_shape(t: &TargetSpec) -> String {
    format!(
        "{}{}{}({})",
        if t.at_prefix { "@" } else { "" },
        if t.tilde_prefix { "~" } else { "" },
        if t.question_prefix { "?" } else { "" },
        t.ranks.len()
    )
}

fn row_label(r: &Row) -> String {
    format!(
        "{} {} skill {}{}",
        r.side,
        r.owner,
        r.id,
        r.level.map_or(String::new(), |l| format!(" L{l}"))
    )
}

fn list<T>(out: &mut String, items: &[T], max: usize, mut line: impl FnMut(&T) -> String) {
    for item in items.iter().take(max) {
        let _ = writeln!(out, "    {}", line(item));
    }
    if items.len() > max {
        let _ = writeln!(out, "    ... {} more", items.len() - max);
    }
}

/// Runs every check against a loaded install. Reads the install again
/// (read-only) for the raw key statistics.
pub fn probe(data: &GameData, opts: &ProbeOptions) -> ProbeReport {
    let raw = raw_scan(&data.root);
    let skill_rows = rows(data);
    let max = opts.max_items;

    let mut findings: Vec<Finding> = Vec::new();
    let mut details = String::new();
    let mut tables = String::new(); // compact histograms, no ids
    let mut push = |id: &'static str, guess: &'static str, verdict: Verdict, why: String| {
        findings.push(Finding {
            id,
            guess,
            verdict,
            why,
        });
    };

    // Distinct (side, owner, skill, target) so the 5 upgrade levels of a skill
    // count once.
    let mut distinct_targets: BTreeSet<(&str, &str, &str, TargetSpec)> = BTreeSet::new();
    for r in &skill_rows {
        if let Some(t) = r.target {
            distinct_targets.insert((r.side, &r.owner, &r.id, t));
        }
    }
    let category_of = |side: &str, owner: &str, id: &str| {
        skill_rows
            .iter()
            .find(|r| r.side == side && r.owner == owner && r.id == id)
            .map_or(Category::Other, |r| r.category)
    };
    let mut shape_hist: BTreeMap<(&str, &str, String), usize> = BTreeMap::new();
    for (side, owner, id, t) in &distinct_targets {
        let cat = category_of(side, owner, id);
        *shape_hist
            .entry((side, cat.name(), target_shape(t)))
            .or_insert(0) += 1;
    }

    // ---- 1. Target syntax: unquoted values ----
    let _ = writeln!(
        details,
        "== 1. `.target` / `.launch` values are unquoted =="
    );
    let _ = writeln!(
        details,
        "  rank values read: {}, written in quotes: {}",
        raw.rank_values, raw.quoted_rank_values
    );
    push(
        "target-unquoted",
        "`.target` and `.launch` are written as bare tokens",
        if raw.rank_values > 0 && raw.quoted_rank_values == 0 {
            Verdict::Pass
        } else {
            Verdict::Unknown
        },
        format!(
            "{} rank values, {} quoted",
            raw.rank_values, raw.quoted_rank_values
        ),
    );

    // ---- 2. target prefixes ----
    let _ = writeln!(
        details,
        "\n== 2. Target prefixes `@` `~` `?` ({} distinct skill targets, hero and monster) ==",
        distinct_targets.len()
    );
    let _ = writeln!(
        details,
        "  shape histogram (side, kind, prefixes(ranks) = count):"
    );
    for ((side, cat, shape), n) in &shape_hist {
        let _ = writeln!(details, "    {side:<8} {cat:<7} {shape:<10} {n}");
    }
    let count_where = |f: &dyn Fn(Category, &TargetSpec) -> bool| {
        distinct_targets
            .iter()
            .filter(|(side, owner, id, t)| f(category_of(side, owner, id), t))
            .count()
    };
    let heal_at = count_where(&|c, t| c == Category::Heal && t.at_prefix);
    // A heal with an empty target is a self-heal (no target list at all),
    // not a heal aimed at the other side: counted apart.
    let heal_self = count_where(&|c, t| {
        c == Category::Heal
            && !t.at_prefix
            && !t.tilde_prefix
            && !t.question_prefix
            && t.ranks.is_empty()
    });
    let heal_no_at = count_where(&|c, t| c == Category::Heal && !t.at_prefix) - heal_self;
    let attack_at = count_where(&|c, t| c == Category::Attack && t.at_prefix);
    let tilde_total = count_where(&|_, t| t.tilde_prefix);
    let tilde_single = count_where(&|_, t| t.tilde_prefix && t.ranks.len() < 2);
    let question_total = count_where(&|_, t| t.question_prefix);
    let empty_total = count_where(&|_, t| {
        !t.at_prefix && !t.tilde_prefix && !t.question_prefix && t.ranks.is_empty()
    });
    let _ = writeln!(
        details,
        "  heal skills: {heal_at} with `@`, {heal_no_at} without (plus {heal_self} self-heals with no target); attack skills with `@`: {attack_at}"
    );
    let _ = writeln!(
        details,
        "  `~` skills: {tilde_total} ({tilde_single} list fewer than 2 ranks); `?` skills: {question_total}; empty targets: {empty_total}"
    );
    let _ = writeln!(details, "  anchors (compare with the in-game tooltips):");
    let anchor = |details: &mut String, title: &str, pick: &dyn Fn(&Row, &TargetSpec) -> bool| {
        let mut seen = BTreeSet::new();
        let mut shown = 0;
        for r in &skill_rows {
            let Some(t) = r.target else { continue };
            if shown >= 3 || !pick(r, &t) || !seen.insert((r.side, &r.owner, &r.id)) {
                continue;
            }
            shown += 1;
            let _ = writeln!(
                details,
                "    [{title}] {} -> target `{}` launch `{}`",
                row_label(r),
                target_text(&t),
                r.launch.map_or("-".to_owned(), |l| l.to_string())
            );
        }
        if shown == 0 {
            let _ = writeln!(details, "    [{title}] (none in this install)");
        }
    };
    anchor(&mut details, "single-ally heal", &|r, t| {
        r.category == Category::Heal && t.at_prefix && !t.tilde_prefix
    });
    anchor(&mut details, "party heal", &|r, t| {
        r.category == Category::Heal && t.at_prefix && t.tilde_prefix
    });
    anchor(&mut details, "area attack", &|r, t| {
        r.category == Category::Attack && t.tilde_prefix
    });
    anchor(&mut details, "self or no target", &|_, t| {
        !t.at_prefix && !t.tilde_prefix && !t.question_prefix && t.ranks.is_empty()
    });
    anchor(&mut details, "`?` target", &|_, t| t.question_prefix);
    anchor(
        &mut details,
        "attack with `@` (contradicts the guess)",
        &|r, t| r.category == Category::Attack && t.at_prefix,
    );

    push(
        "target-at",
        "`@` marks the performer's own side (ally targets)",
        if heal_at >= 1 && heal_no_at == 0 && attack_at == 0 {
            Verdict::Pass
        } else {
            Verdict::Unknown
        },
        format!(
            "heal with @: {heal_at}, heal without @: {heal_no_at} (self-heals: {heal_self}), attack with @: {attack_at}"
        ),
    );
    push(
        "target-tilde",
        "`~` marks an area over the listed ranks (two or more)",
        if tilde_total >= 1 && tilde_single == 0 {
            Verdict::Pass
        } else {
            Verdict::Unknown
        },
        format!("~ skills: {tilde_total}, with fewer than 2 ranks: {tilde_single}"),
    );
    push(
        "target-question",
        "`?` is a special target mode the simulator does not interpret",
        Verdict::Unknown,
        format!(
            "{question_total} skills use `?`; the files cannot say what it does, compare the tooltips"
        ),
    );
    let _ = writeln!(tables, "target shapes (side kind prefixes(ranks) = count):");
    for ((side, cat, shape), n) in &shape_hist {
        let _ = writeln!(tables, "  {side} {cat} {shape} = {n}");
    }

    // ---- 3. .move order ----
    let moves: Vec<&Row> = skill_rows
        .iter()
        .filter(|r| r.mv.is_some_and(|m| m.backward != 0 || m.forward != 0))
        .collect();
    let mut pair_hist: BTreeMap<(u8, u8), usize> = BTreeMap::new();
    for r in &moves {
        if let Some(m) = r.mv {
            *pair_hist.entry((m.backward, m.forward)).or_insert(0) += 1;
        }
    }
    let both_nonzero = pair_hist
        .iter()
        .filter(|((a, b), _)| *a != 0 && *b != 0)
        .map(|(_, n)| n)
        .sum::<usize>();
    let _ = writeln!(
        details,
        "\n== 3. `.move a b` (guess: a = backward, b = forward) =="
    );
    let _ = writeln!(
        details,
        "  skill rows with a non-zero move: {} (rows with both numbers non-zero: {both_nonzero})",
        moves.len()
    );
    let _ = writeln!(
        details,
        "  Compare: a skill whose tooltip says it moves the hero FORWARD should have its number second."
    );
    list(&mut details, &moves, max * 3, |r| {
        let m = r.mv.unwrap_or_default();
        format!(
            "{}: move {} {}  launch `{}`",
            row_label(r),
            m.backward,
            m.forward,
            r.launch.map_or("-".to_owned(), |l| l.to_string())
        )
    });
    // Data criterion: with rank 1 at the front, a unit that can only act
    // from rank 1 cannot move forward and one that can only act from rank 4
    // cannot move backward. Count the rows each reading makes impossible.
    let front_only = RankSet::from_digits("1").unwrap_or(RankSet::EMPTY);
    let back_only = RankSet::from_digits("4").unwrap_or(RankSet::EMPTY);
    let impossible = |r: &&Row, fwd_first: bool| {
        let (Some(m), Some(l)) = (r.mv, r.launch) else {
            return false;
        };
        let (back, fwd) = if fwd_first {
            (m.forward, m.backward)
        } else {
            (m.backward, m.forward)
        };
        (l == front_only && fwd > 0) || (l == back_only && back > 0)
    };
    let against_guess = moves.iter().filter(|r| impossible(r, false)).count();
    let against_reversed = moves.iter().filter(|r| impossible(r, true)).count();
    let _ = writeln!(
        details,
        "  rows impossible if a = backward: {against_guess}; impossible if a = forward: {against_reversed} (rank-1-only skills moving forward, rank-4-only skills moving back)"
    );
    push(
        "move-order",
        "`.move a b` is (backward, forward)",
        if against_guess == 0 && against_reversed > 0 {
            Verdict::Pass
        } else {
            Verdict::Unknown
        },
        format!(
            "{} rows move; distinct pairs: {}; both non-zero: {both_nonzero}; rows impossible under the guess: {against_guess}, under the reverse: {against_reversed}",
            moves.len(),
            pair_hist.len()
        ),
    );
    let _ = writeln!(tables, "move pairs (a b = rows):");
    for ((a, b), n) in &pair_hist {
        let _ = writeln!(tables, "  {a} {b} = {n}");
    }

    // ---- 4. valueless keys ----
    let mixed_false: Vec<(&(String, String), &Forms)> = raw
        .forms
        .iter()
        .filter(|(_, f)| f.valueless > 0 && f.false_ > 0)
        .collect();
    let mixed_true: Vec<(&(String, String), &Forms)> = raw
        .forms
        .iter()
        .filter(|(_, f)| f.valueless > 0 && f.true_ > 0)
        .collect();
    let valueless_keys: Vec<(&(String, String), &Forms)> =
        raw.forms.iter().filter(|(_, f)| f.valueless > 0).collect();
    let _ = writeln!(details, "\n== 4. Valueless key means true (guess) ==");
    let _ = writeln!(
        details,
        "  keys written without a value somewhere: {}; also written `true`: {}; also written `false`: {}",
        valueless_keys.len(),
        mixed_true.len(),
        mixed_false.len()
    );
    let _ = writeln!(details, "  record.key: valueless / true / false / other");
    list(&mut details, &valueless_keys, max * 3, |((rec, key), f)| {
        format!(
            "{rec}.{key}: {} / {} / {} / {}",
            f.valueless, f.true_, f.false_, f.other
        )
    });
    push(
        "valueless-true",
        "a key with no value means true",
        if mixed_false.is_empty() && !mixed_true.is_empty() {
            Verdict::Pass
        } else {
            Verdict::Unknown
        },
        format!(
            "{} valueless keys; {} also written true (same flag both ways), {} also written false (ambiguous)",
            valueless_keys.len(),
            mixed_true.len(),
            mixed_false.len()
        ),
    );
    let _ = writeln!(
        tables,
        "valueless keys (record.key valueless/true/false/other):"
    );
    for ((rec, key), f) in valueless_keys.iter().take(40) {
        let _ = writeln!(
            tables,
            "  {}.{} {}/{}/{}/{}",
            token(rec),
            token(key),
            f.valueless,
            f.true_,
            f.false_,
            f.other
        );
    }
    if valueless_keys.len() > 40 {
        let _ = writeln!(tables, "  ... {} more", valueless_keys.len() - 40);
    }

    // ---- 5. crit records ----
    let _ = writeln!(details, "\n== 5. Crit records ==");
    let mut crit_records: BTreeMap<(&'static str, String), usize> = BTreeMap::new();
    for h in data.heroes.values() {
        for r in &h.other_records {
            if r.name.to_ascii_lowercase().contains("crit") {
                *crit_records.entry(("hero", r.name.clone())).or_insert(0) += 1;
            }
        }
    }
    for m in data.monsters.values() {
        for r in &m.other_records {
            if r.name.to_ascii_lowercase().contains("crit") {
                *crit_records.entry(("monster", r.name.clone())).or_insert(0) += 1;
            }
        }
    }
    // `crit:` is modelled (`.effects`, `.is_valid_effects_target`); a crit
    // record with any other field still counts as carrying unmodelled data.
    let crit_extra =
        |c: &Option<crate::hero::CritRecord>| c.as_ref().is_some_and(|c| !c.extra.is_empty());
    let modelled_crits = data.heroes.values().filter(|h| h.crit.is_some()).count()
        + data.monsters.values().filter(|m| m.crit.is_some()).count();
    for h in data.heroes.values() {
        if crit_extra(&h.crit) {
            *crit_records.entry(("hero", "crit".to_owned())).or_insert(0) += 1;
        }
    }
    for m in data.monsters.values() {
        if crit_extra(&m.crit) {
            *crit_records
                .entry(("monster", "crit".to_owned()))
                .or_insert(0) += 1;
        }
    }
    let _ = writeln!(
        details,
        "  units with a modelled `crit` record: {modelled_crits}"
    );
    let mut hero_other: BTreeMap<String, usize> = BTreeMap::new();
    for h in data.heroes.values() {
        for r in &h.other_records {
            *hero_other.entry(r.name.clone()).or_insert(0) += 1;
        }
    }
    let _ = writeln!(
        details,
        "  hero records the parser keeps unmodelled: {} kinds; crit-like records: {}",
        hero_other.len(),
        crit_records.values().sum::<usize>()
    );
    for ((side, name), n) in &crit_records {
        let _ = writeln!(details, "    {side} record `{name}` x{n}");
        let fields = data
            .heroes
            .values()
            .flat_map(|h| h.other_records.iter())
            .chain(data.monsters.values().flat_map(|m| m.other_records.iter()))
            .filter(|r| &r.name == name)
            .flat_map(|r| r.params.0.iter().map(|p| p.name.clone()))
            .chain(
                data.heroes
                    .values()
                    .filter_map(|h| h.crit.as_ref())
                    .chain(data.monsters.values().filter_map(|m| m.crit.as_ref()))
                    .filter(|_| name == "crit")
                    .flat_map(|c| c.extra.0.iter().map(|p| p.name.clone())),
            )
            .collect::<BTreeSet<_>>();
        let _ = writeln!(
            details,
            "      fields: {}",
            fields.into_iter().collect::<Vec<_>>().join(" ")
        );
    }
    push(
        "crit-record-skill",
        "a `crit` record holds only `.effects` and `.is_valid_effects_target` (both modelled)",
        if crit_records.is_empty() {
            Verdict::Pass
        } else {
            Verdict::Unknown
        },
        format!(
            "{modelled_crits} modelled crit records; {} crit-like kinds with unmodelled fields ({} records)",
            crit_records.len(),
            crit_records.values().sum::<usize>()
        ),
    );
    let _ = writeln!(
        tables,
        "crit-like unmodelled records: {}",
        if crit_records.is_empty() {
            "none".to_owned()
        } else {
            crit_records
                .iter()
                .map(|((side, name), n)| format!("{side}.{} x{n}", token(name)))
                .collect::<Vec<_>>()
                .join(" ")
        }
    );

    let rules = data.rules.as_ref();
    let crit_ok = |c: &Option<crate::rules::CritStress>| {
        c.as_ref().is_some_and(|c| {
            c.chance.is_some()
                && c.amount.is_some()
                && c.companion_chance.is_some()
                && c.companion_amount.is_some()
                && c.extra.is_empty()
        })
    };
    let fmt_crit = |c: &Option<crate::rules::CritStress>| match c {
        None => "missing".to_owned(),
        Some(c) => format!(
            "chance {:?} amount {:?} companion chance {:?} companion amount {:?}{}",
            c.chance,
            c.amount,
            c.companion_chance,
            c.companion_amount,
            if c.extra.is_empty() {
                String::new()
            } else {
                format!(
                    " extra keys: {}",
                    c.extra.keys().cloned().collect::<Vec<_>>().join(" ")
                )
            }
        ),
    };
    match rules {
        Some(r) => {
            let _ = writeln!(
                details,
                "  rules.json monster_crit: {}",
                fmt_crit(&r.monster_crit)
            );
            let _ = writeln!(
                details,
                "  rules.json player_crit:  {}",
                fmt_crit(&r.player_crit)
            );
            let values = |t: &[crate::rules::CritMultiplier]| {
                t.iter()
                    .map(|c| format!("{:?}", c.value))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let _ = writeln!(
                details,
                "  player_crit_multiplier_table [{}]",
                values(&r.player_crit_multiplier_table)
            );
            let _ = writeln!(
                details,
                "  monster_crit_multiplier_table [{}]",
                values(&r.monster_crit_multiplier_table)
            );
        }
        None => {
            let _ = writeln!(details, "  shared/rules.json was not found or not readable");
        }
    }
    let rules_crit_pass =
        rules.is_some_and(|r| crit_ok(&r.monster_crit) && crit_ok(&r.player_crit));
    push(
        "crit-record-rules",
        "`monster_crit` / `player_crit` in rules.json have the four stress/relief keys we read",
        if rules_crit_pass {
            Verdict::Pass
        } else {
            Verdict::Unknown
        },
        match rules {
            None => "rules.json missing".to_owned(),
            Some(r) => format!(
                "monster_crit complete: {}, player_crit complete: {}",
                crit_ok(&r.monster_crit),
                crit_ok(&r.player_crit)
            ),
        },
    );
    let (ptab, mtab) = rules.map_or((0, 0), |r| {
        (
            r.player_crit_multiplier_table.len(),
            r.monster_crit_multiplier_table.len(),
        )
    });
    let tab_values_ok = rules.is_some_and(|r| {
        r.player_crit_multiplier_table
            .iter()
            .chain(&r.monster_crit_multiplier_table)
            .all(|c| c.value.is_some())
    });
    push(
        "crit-multiplier-table",
        "the first entry of each crit multiplier table is the multiplier the simulator uses",
        if ptab == 1 && mtab == 1 && tab_values_ok {
            Verdict::Pass
        } else {
            Verdict::Unknown
        },
        format!(
            "player table has {ptab} entries, monster table {mtab}; one entry each leaves no choice, more needs a real crit to compare"
        ),
    );

    // ---- 6. effect keys ----
    let known: BTreeSet<&str> = KNOWN_EFFECT_KEYS
        .iter()
        .chain(CORE_EFFECT_KEYS)
        .copied()
        .collect();
    let unknown_effect_keys: Vec<(&String, &usize)> = raw
        .effect_keys
        .iter()
        .filter(|(k, _)| !known.contains(k.as_str()))
        .collect();
    let _ = writeln!(
        details,
        "\n== 6. Effect keys ({} effect records, {} distinct keys, {} outside the known list) ==",
        raw.effect_records,
        raw.effect_keys.len(),
        unknown_effect_keys.len()
    );
    for (k, n) in &raw.effect_keys {
        let _ = writeln!(
            details,
            "    {k:<34} {n:>5}  {}",
            if known.contains(k.as_str()) {
                "known"
            } else {
                "UNKNOWN"
            }
        );
    }
    let unused: Vec<&&str> = known
        .iter()
        .filter(|k| !raw.effect_keys.contains_key(**k))
        .collect();
    let _ = writeln!(
        details,
        "  keys in our list that this install never uses: {}",
        unused.len()
    );
    push(
        "effect-keys",
        "the effect key list in `KNOWN_EFFECT_KEYS` covers every key the install uses",
        if raw.effect_records > 0 && unknown_effect_keys.is_empty() {
            Verdict::Pass
        } else {
            Verdict::Unknown
        },
        format!(
            "{} effect records, {} distinct keys, {} unknown, {} of our keys unused",
            raw.effect_records,
            raw.effect_keys.len(),
            unknown_effect_keys.len(),
            unused.len()
        ),
    );
    let _ = writeln!(
        tables,
        "effect keys outside our list (key = count): {}",
        if unknown_effect_keys.is_empty() {
            "none".to_owned()
        } else {
            unknown_effect_keys
                .iter()
                .take(60)
                .map(|(k, n)| format!("{} = {n}", token(k)))
                .collect::<Vec<_>>()
                .join(", ")
        }
    );

    // ---- 7. JSON key names ----
    let _ = writeln!(details, "\n== 7. JSON key names ==");
    let missing_sim_keys: Vec<&&str> = match rules {
        Some(r) => SIM_RULE_KEYS
            .iter()
            .filter(|k| r.scalar(k).is_none())
            .collect(),
        None => SIM_RULE_KEYS.iter().collect(),
    };
    let _ = writeln!(
        details,
        "  rules.json keys read by dd-sim ({}): missing {}: {}",
        SIM_RULE_KEYS.len(),
        missing_sim_keys.len(),
        missing_sim_keys
            .iter()
            .map(|k| **k)
            .collect::<Vec<_>>()
            .join(" ")
    );
    if let Some(r) = rules {
        let _ = writeln!(
            details,
            "  rules.json: {} numbers, {} flags, {} other keys; sample numbers:",
            r.scalars.len(),
            r.flags.len(),
            r.other.len()
        );
        for key in SIM_RULE_KEYS {
            if let Some(v) = r.scalar(key) {
                let _ = writeln!(details, "    {key} = {v}");
            }
        }
    }
    push(
        "json-rule-keys",
        "the rules.json key names dd-sim reads exist in the install",
        if rules.is_some() && missing_sim_keys.is_empty() {
            Verdict::Pass
        } else {
            Verdict::Unknown
        },
        format!(
            "{} of {} keys missing{}",
            missing_sim_keys.len(),
            SIM_RULE_KEYS.len(),
            if rules.is_none() {
                " (rules.json not found)"
            } else {
                ""
            }
        ),
    );
    let _ = writeln!(
        tables,
        "rules keys read by dd-sim that are missing: {}",
        if missing_sim_keys.is_empty() {
            "none".to_owned()
        } else {
            missing_sim_keys
                .iter()
                .map(|k| token(k))
                .collect::<Vec<_>>()
                .join(" ")
        }
    );

    let json_scopes = ["buff", "quirk", "trait", "trinket", "brain", "rules"];
    let json_unknown: Vec<(&(String, String), usize)> = data
        .report
        .unknown_fields
        .iter()
        .filter(|((scope, _), _)| json_scopes.iter().any(|s| scope.starts_with(s)))
        .map(|(k, v)| (k, v.count))
        .collect();
    let json_issues = data
        .report
        .issues
        .iter()
        .filter(|i| {
            matches!(i.code, IssueCode::JsonSyntax | IssueCode::JsonShape)
                || (i.code == IssueCode::BadValue && i.path.is_some())
        })
        .count();
    let json_files: usize = [
        FileKind::Buffs,
        FileKind::Quirks,
        FileKind::Traits,
        FileKind::Trinkets,
        FileKind::Brains,
        FileKind::Rules,
    ]
    .iter()
    .map(|k| data.report.files.get(k).copied().unwrap_or(0))
    .sum();
    let _ = writeln!(
        details,
        "  JSON files read: {json_files}; JSON shape/type problems: {json_issues}; unknown JSON keys: {} kinds",
        json_unknown.len()
    );
    list(
        &mut details,
        &json_unknown,
        max * 3,
        |((scope, name), n)| format!("{scope}.{name} x{n}"),
    );
    push(
        "json-schema",
        "buff, quirk, trait, brain and rules JSON use the key names the parsers read",
        if json_files > 0 && json_issues == 0 && json_unknown.is_empty() {
            Verdict::Pass
        } else {
            Verdict::Unknown
        },
        format!(
            "{json_files} files, {json_issues} shape/type problems, {} unknown key kinds",
            json_unknown.len()
        ),
    );
    let _ = writeln!(
        tables,
        "unknown JSON keys (scope.key = count): {}",
        if json_unknown.is_empty() {
            "none".to_owned()
        } else {
            json_unknown
                .iter()
                .take(60)
                .map(|((scope, name), n)| format!("{}.{} = {n}", token(scope), token(name)))
                .collect::<Vec<_>>()
                .join(", ")
        }
    );

    let mut buff_pairs: BTreeMap<(String, String), usize> = BTreeMap::new();
    for b in data.buffs.values() {
        *buff_pairs
            .entry((
                b.stat_type.clone().unwrap_or_else(|| "-".to_owned()),
                b.stat_sub_type.clone().unwrap_or_else(|| "-".to_owned()),
            ))
            .or_insert(0) += 1;
    }
    let _ = writeln!(
        details,
        "  buff (stat_type, stat_sub_type) pairs: {} distinct over {} buffs",
        buff_pairs.len(),
        data.buffs.len()
    );
    for ((t, s), n) in &buff_pairs {
        let _ = writeln!(details, "    {t} / {s} x{n}");
    }
    push(
        "json-buff-stats",
        "buff `stat_type` / `stat_sub_type` names match the simulator's stat table",
        Verdict::Unknown,
        format!(
            "{} distinct pairs over {} buffs; the table lives in dd-sim, compare the list",
            buff_pairs.len(),
            data.buffs.len()
        ),
    );
    let _ = writeln!(tables, "buff stat pairs (type / subtype = buffs):");
    for ((t, s), n) in buff_pairs.iter().take(60) {
        let _ = writeln!(tables, "  {} / {} = {n}", token(t), token(s));
    }
    if buff_pairs.len() > 60 {
        let _ = writeln!(tables, "  ... {} more", buff_pairs.len() - 60);
    }

    let mut desire_hist: BTreeMap<String, usize> = BTreeMap::new();
    let mut desire_unknown = 0usize;
    for b in data.brains.values() {
        for d in b
            .skill_selection_desires
            .iter()
            .chain(&b.target_selection_desires)
            .chain(&b.bonus_initiative_desires)
        {
            *desire_hist.entry(format!("{:?}", d.kind)).or_insert(0) += 1;
            desire_unknown += usize::from(d.kind.is_unknown());
        }
    }
    let _ = writeln!(
        details,
        "  monster brain desire kinds: {} distinct, {desire_unknown} unknown",
        desire_hist.len()
    );
    for (k, n) in &desire_hist {
        let _ = writeln!(details, "    {k} x{n}");
    }
    push(
        "json-brain-desires",
        "every monster brain desire `type` is one the parser knows",
        if !data.brains.is_empty() && desire_unknown == 0 {
            Verdict::Pass
        } else {
            Verdict::Unknown
        },
        format!(
            "{} brains, {} desire kinds, {desire_unknown} unknown desires",
            data.brains.len(),
            desire_hist.len()
        ),
    );
    let _ = writeln!(tables, "brain desire kinds (kind = count):");
    for (k, n) in &desire_hist {
        let _ = writeln!(tables, "  {} = {n}", token(k));
    }

    // ---- 8. percent / fraction scale ----
    let prot_values: Vec<f64> = data
        .monsters
        .values()
        .filter_map(|m| m.stats.as_ref()?.prot)
        .chain(
            data.heroes
                .values()
                .flat_map(|h| h.armours.iter().filter_map(|a| a.prot)),
        )
        .collect();
    let (pmin, pmax) = prot_values
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(*v), hi.max(*v))
        });
    let def_points: Vec<f64> = data
        .monsters
        .values()
        .filter_map(|m| m.stats.as_ref()?.def)
        .map(|p| p.points())
        .chain(
            data.heroes
                .values()
                .flat_map(|h| h.armours.iter().filter_map(|a| a.def))
                .map(|p| p.points()),
        )
        .collect();
    let (dmin, dmax) = def_points
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(*v), hi.max(*v))
        });
    let _ = writeln!(details, "\n== 8. Percent versus fraction scale ==");
    let _ = writeln!(
        details,
        "  `.prot` (plain number): {} values, min {pmin}, max {pmax}",
        prot_values.len()
    );
    let _ = writeln!(
        details,
        "  `.def` (percent, points): {} values, min {dmin}, max {dmax}",
        def_points.len()
    );
    push(
        "percent-scale",
        "`.prot` is a fraction in [0, 1]; `.def` and resistances are percent points",
        if !prot_values.is_empty() && pmin >= 0.0 && pmax <= 1.0 && !def_points.is_empty() {
            Verdict::Pass
        } else {
            Verdict::Unknown
        },
        format!(
            "prot values {} in [{pmin}, {pmax}]; def values {} in [{dmin}, {dmax}] points",
            prot_values.len(),
            def_points.len()
        ),
    );

    // ---- compose the summary ----
    let report = &data.report;
    let mut summary = String::new();
    let _ = writeln!(
        summary,
        "dd-data-check --probe: paste-back summary (counts and schema names only; no player data, no game ids, no paths)"
    );
    let _ = writeln!(summary, "game folder: {}", folder_name(&data.root));
    let files: Vec<String> = report
        .files
        .iter()
        .map(|(k, n)| format!("{}={n}", k.as_str()))
        .collect();
    let _ = writeln!(
        summary,
        "files parsed: {} ({}); raw-scanned: {} ({} unreadable); load errors: {}, warnings: {}",
        report.total_files(),
        files.join(" "),
        raw.files,
        raw.unreadable,
        report.error_count(),
        report.warning_count()
    );
    let pass = findings
        .iter()
        .filter(|f| f.verdict == Verdict::Pass)
        .count();
    let _ = writeln!(
        summary,
        "verdicts: {pass} PASS, {} UNKNOWN (PASS = the files fit the guess and nothing contradicts it; not a proof)",
        findings.len() - pass
    );
    for f in &findings {
        let _ = writeln!(summary, "[{}] {}: {}", f.verdict.as_str(), f.id, f.why);
    }
    let _ = writeln!(summary, "-- tables --");
    summary.push_str(&tables);
    let _ = writeln!(summary, "-- end --");

    // Details header
    let mut full = String::new();
    let _ = writeln!(
        full,
        "dd-data-check --probe: DETAILS (game folder: {})",
        folder_name(&data.root)
    );
    let _ = writeln!(
        full,
        "These lines contain game ids (class, skill, effect ids) so you can compare them with the in-game tooltips. They are not needed in the paste-back; send the PASTE-BACK SUMMARY below.\n"
    );
    full.push_str(&details);
    let _ = writeln!(full, "\n== Verdicts ==");
    for f in &findings {
        let _ = writeln!(
            full,
            "  [{}] {:<22} {}\n           guess: {}",
            f.verdict.as_str(),
            f.id,
            f.why,
            f.guess
        );
    }

    ProbeReport {
        findings,
        details: full,
        summary,
    }
}
