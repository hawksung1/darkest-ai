//! Offline validation harness (sprint 2, item A8): checks `dd-sim` against two
//! consecutive battle snapshots (before a hero action, after it resolved).
//!
//! The harness never decides what is real: it replays the observed action in
//! the simulator over many seeds and reports every observed change that the
//! simulator cannot produce under any seed (a *seed-independent* check, since
//! the game's RNG is not ours, design `dd-sim.md` ledger last row). Each
//! finding carries a [`RuleId`] naming the fidelity-ledger row (section 11 of
//! `docs/design/dd-sim.md`) that is suspect.
//!
//! Safety and scope:
//! - Only the two paths given by the caller are read (`load_snapshot`); nothing
//!   is written, no directory is listed, no save or game file is parsed here.
//!   Snapshots are a small text format (below) that a later adapter fills from
//!   spare-slot save copies (`profile_1` copies only; never `profile_0`). As a
//!   belt-and-braces guard `load_snapshot` refuses any path with a component
//!   named `profile_0`.
//! - Output carries only the unit labels the snapshot author chose and game
//!   class/skill ids; no paths, no hero names.
//! - The envelope is sampled (default 512 seeds), not exact: an extreme tail
//!   (for example a 5% crit that also rolls the maximum) can be missed, so a
//!   finding on the edge of the range is a lead to inspect, not a proof.
//!
//! Snapshot text format, one record per line, `#` starts a comment:
//! ```text
//! unit h1 side=hero rank=1 class=syn_guard weapon=0 armour=0 level=0 \
//!      skills=strike:0,bash:0,cover:0,rally:0 hp=33 max_hp=33 stress=0 status=
//! unit m1 side=monster rank=1 class=syn_grunt hp=10 max_hp=10 status=
//! order h1,m1,h2          # before only, optional: observed initiative order of the round
//! action actor=h1 skill=strike target=1   # after only: the action that resolved
//! ```
//! (`unit` records are one line each in the file; the backslash above is only
//! for the doc.) `status` is a comma list of: `stun`, `mark`, `bleed`,
//! `blight`, `horror`, `buff`, `guard`, `riposte`, `dd` (Death's Door),
//! `corpse`, `dead`. A unit that is absent from the after snapshot counts as
//! `dead`. `stress` is optional (unknown stays unknown, never defaulted).

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Component, Path};

use dd_sim::action::{self, NUM_ACTIONS};
use dd_sim::content::{Content, NONE16, Side};
use dd_sim::rng::{Seed, Streams};
use dd_sim::sim;
use dd_sim::state::{BattleState, MAX_BUFFS, MAX_DOTS, NO_SLOT, flag};
use dd_sim::{HeroSpec, Scenario, compile};

/// Largest snapshot file the loader reads.
pub const MAX_FILE_BYTES: u64 = 1 << 20;
/// Default number of replay seeds.
pub const DEFAULT_SEEDS: u32 = 512;

/// A fidelity-ledger row (`docs/design/dd-sim.md` section 11) that a finding
/// points at. [`RuleId::ledger_row`] is the exact first-column text of the
/// row; a unit test checks that every row exists in the design doc.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RuleId {
    /// Hero stats from class + weapon/armour level (max HP at fight start).
    HeroStats,
    /// Monster stats, skills (max HP at fight start).
    MonsterStats,
    /// Launch/target ranks: the observed action must be legal in the sim.
    LaunchTarget,
    /// Damage roll and skill damage modifier: HP deltas.
    DamageRoll,
    /// Death's Door, deathblow: DD entry, hero death.
    DeathsDoor,
    /// Corpses: monster death, corpse or removal.
    MonsterDeath,
    /// Stress damage/heal effects (and crit stress): stress deltas.
    StressEffects,
    /// Effect chance minus resistance: statuses applied.
    StatusEffects,
    /// Push/pull/self-move: rank after the action.
    Moves,
    /// Initiative SPD + 1..8: observed turn order.
    Initiative,
}

impl RuleId {
    /// Every rule, in report order.
    pub const ALL: [RuleId; 10] = [
        RuleId::HeroStats,
        RuleId::MonsterStats,
        RuleId::LaunchTarget,
        RuleId::DamageRoll,
        RuleId::DeathsDoor,
        RuleId::MonsterDeath,
        RuleId::StressEffects,
        RuleId::StatusEffects,
        RuleId::Moves,
        RuleId::Initiative,
    ];

    /// Short stable id used in reports.
    pub fn slug(self) -> &'static str {
        match self {
            RuleId::HeroStats => "hero_stats",
            RuleId::MonsterStats => "monster_stats",
            RuleId::LaunchTarget => "launch_target",
            RuleId::DamageRoll => "damage_roll",
            RuleId::DeathsDoor => "deaths_door",
            RuleId::MonsterDeath => "corpses",
            RuleId::StressEffects => "stress_effects",
            RuleId::StatusEffects => "status_effects",
            RuleId::Moves => "moves",
            RuleId::Initiative => "initiative",
        }
    }

    /// Exact first-column text of the ledger row in `docs/design/dd-sim.md`.
    pub fn ledger_row(self) -> &'static str {
        match self {
            RuleId::HeroStats => "Hero stats from class + weapon/armour level",
            RuleId::MonsterStats => "Monster stats, skills",
            RuleId::LaunchTarget => "Launch/target ranks, `@`, `~`",
            RuleId::DamageRoll => "Damage roll, skill dmg modifier",
            RuleId::DeathsDoor => "Death's Door, deathblow, 87% cap",
            RuleId::MonsterDeath => "Corpses",
            RuleId::StressEffects => "Stress damage/heal effects",
            RuleId::StatusEffects => "Effect chance minus resistance",
            RuleId::Moves => "Push/pull/self-move, move resist",
            RuleId::Initiative => "Initiative SPD + 1..8",
        }
    }
}

/// Which side a unit fights on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitSide {
    /// Party member.
    Hero,
    /// Enemy.
    Monster,
}

/// One unit as observed in a snapshot.
#[derive(Debug, Clone, PartialEq)]
pub struct UnitObs {
    /// Label chosen by the snapshot author; the same unit has the same label
    /// in both snapshots.
    pub key: String,
    /// Side.
    pub side: UnitSide,
    /// Rank, 1 = front.
    pub rank: u8,
    /// Class id (hero class or monster id).
    pub class: String,
    /// Weapon level (heroes).
    pub weapon_level: u8,
    /// Armour level (heroes).
    pub armour_level: u8,
    /// Resolve level (heroes), unknown stays `None`.
    pub level: Option<u8>,
    /// Selected skills `(id, level)` (heroes).
    pub skills: Vec<(String, u8)>,
    /// Current HP.
    pub hp: i32,
    /// Maximum HP.
    pub max_hp: i32,
    /// Stress; `None` = not observed.
    pub stress: Option<i32>,
    /// Status tokens (see the module doc).
    pub status: BTreeSet<String>,
}

/// The action that resolved between two snapshots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionObs {
    /// Label of the acting hero.
    pub actor: String,
    /// Skill id.
    pub skill: String,
    /// Target rank on the skill's side (1-4); ignored for area/self skills.
    pub target_rank: u8,
}

/// One parsed snapshot.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    /// Units.
    pub units: Vec<UnitObs>,
    /// Observed initiative order of the round (labels), if known.
    pub order: Option<Vec<String>>,
    /// The action (after snapshot).
    pub action: Option<ActionObs>,
}

/// Errors that stop a validation (bad input, not a finding).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidateError {
    /// File problem (path refused, too big, unreadable). Never carries the path.
    Io(String),
    /// Snapshot text could not be parsed: line number and reason.
    Parse(usize, String),
    /// The snapshots are inconsistent or unusable.
    Input(String),
    /// The simulator could not build the scenario.
    Scenario(String),
}

impl std::fmt::Display for ValidateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ValidateError::Io(m) => write!(f, "io: {m}"),
            ValidateError::Parse(l, m) => write!(f, "parse error on line {l}: {m}"),
            ValidateError::Input(m) => write!(f, "input: {m}"),
            ValidateError::Scenario(m) => write!(f, "scenario: {m}"),
        }
    }
}

impl std::error::Error for ValidateError {}

// ------------------------------------------------------------- parsing ---

const STATUS_TOKENS: [&str; 11] = [
    "stun", "mark", "bleed", "blight", "horror", "buff", "guard", "riposte", "dd", "corpse", "dead",
];

/// Parses snapshot text.
pub fn parse_snapshot(text: &str) -> Result<Snapshot, ValidateError> {
    let mut snap = Snapshot::default();
    for (i, raw) in text.lines().enumerate() {
        let ln = i + 1;
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut words = line.split_whitespace();
        let kind = words.next().unwrap_or("");
        let rest: Vec<&str> = words.collect();
        match kind {
            "unit" => {
                let (key, kv) = rest
                    .split_first()
                    .ok_or_else(|| ValidateError::Parse(ln, "unit needs a label".into()))?;
                snap.units.push(parse_unit(ln, key, kv)?);
            }
            "order" => {
                if snap.order.is_some() || rest.len() != 1 {
                    return Err(ValidateError::Parse(
                        ln,
                        "order takes one comma list, once".into(),
                    ));
                }
                snap.order = Some(rest[0].split(',').map(str::to_owned).collect());
            }
            "action" => {
                if snap.action.is_some() {
                    return Err(ValidateError::Parse(ln, "second action".into()));
                }
                let m = kv_map(ln, &rest, &["actor", "skill", "target"], &[])?;
                snap.action = Some(ActionObs {
                    actor: m[0].clone(),
                    skill: m[1].clone(),
                    target_rank: num(ln, "target", &m[2])?,
                });
            }
            other => {
                return Err(ValidateError::Parse(
                    ln,
                    format!("unknown record `{}`", clip(other)),
                ));
            }
        }
    }
    let mut seen = BTreeSet::new();
    for u in &snap.units {
        if !seen.insert(u.key.as_str()) {
            return Err(ValidateError::Input(format!(
                "duplicate unit label `{}`",
                clip(&u.key)
            )));
        }
    }
    Ok(snap)
}

fn clip(s: &str) -> String {
    s.chars().take(40).collect()
}

fn num<T: std::str::FromStr>(ln: usize, name: &str, v: &str) -> Result<T, ValidateError> {
    v.parse()
        .map_err(|_| ValidateError::Parse(ln, format!("`{name}` is not a valid number")))
}

/// Parses `k=v` words into values ordered `required` then `optional` (an
/// absent optional key gives an empty string; callers track presence).
/// A missing required, unknown or repeated key is an error.
fn kv_map(
    ln: usize,
    words: &[&str],
    required: &[&str],
    optional: &[&str],
) -> Result<Vec<String>, ValidateError> {
    let mut vals: Vec<Option<String>> = vec![None; required.len() + optional.len()];
    for w in words {
        let (k, v) = w
            .split_once('=')
            .ok_or_else(|| ValidateError::Parse(ln, format!("`{}` is not key=value", clip(w))))?;
        let idx = required
            .iter()
            .chain(optional.iter())
            .position(|x| *x == k)
            .ok_or_else(|| ValidateError::Parse(ln, format!("unknown key `{}`", clip(k))))?;
        if vals[idx].replace(v.to_owned()).is_some() {
            return Err(ValidateError::Parse(ln, format!("repeated key `{k}`")));
        }
    }
    let mut out = Vec::with_capacity(vals.len());
    for (i, v) in vals.into_iter().enumerate() {
        match v {
            Some(v) => out.push(v),
            None if i < required.len() => {
                return Err(ValidateError::Parse(
                    ln,
                    format!("missing key `{}`", required[i]),
                ));
            }
            None => out.push(String::new()),
        }
    }
    Ok(out)
}

fn parse_unit(ln: usize, key: &str, kv: &[&str]) -> Result<UnitObs, ValidateError> {
    const REQ: [&str; 5] = ["side", "rank", "class", "hp", "max_hp"];
    const OPT: [&str; 6] = ["weapon", "armour", "level", "skills", "stress", "status"];
    let mut has = [false; 6];
    for w in kv {
        if let Some((k, _)) = w.split_once('=')
            && let Some(p) = OPT.iter().position(|x| *x == k)
        {
            has[p] = true;
        }
    }
    let m = kv_map(ln, kv, &REQ, &OPT)?;
    let side = match m[0].as_str() {
        "hero" => UnitSide::Hero,
        "monster" => UnitSide::Monster,
        _ => {
            return Err(ValidateError::Parse(
                ln,
                "side must be hero or monster".into(),
            ));
        }
    };
    let rank: u8 = num(ln, "rank", &m[1])?;
    if !(1..=4).contains(&rank) {
        return Err(ValidateError::Parse(ln, "rank must be 1-4".into()));
    }
    if side == UnitSide::Hero && !(has[0] && has[1] && has[3]) {
        return Err(ValidateError::Parse(
            ln,
            "a hero needs weapon, armour and skills (no defaults)".into(),
        ));
    }
    let skills = if has[3] {
        let mut v = Vec::new();
        for part in m[8].split(',').filter(|p| !p.is_empty()) {
            let (id, lvl) = part
                .split_once(':')
                .ok_or_else(|| ValidateError::Parse(ln, "skills are id:level".into()))?;
            v.push((id.to_owned(), num(ln, "skill level", lvl)?));
        }
        v
    } else {
        Vec::new()
    };
    let mut status = BTreeSet::new();
    if has[5] {
        for t in m[10].split(',').filter(|t| !t.is_empty()) {
            if !STATUS_TOKENS.contains(&t) {
                return Err(ValidateError::Parse(
                    ln,
                    format!("unknown status `{}`", clip(t)),
                ));
            }
            status.insert(t.to_owned());
        }
    }
    Ok(UnitObs {
        key: key.to_owned(),
        side,
        rank,
        class: m[2].clone(),
        weapon_level: if has[0] { num(ln, "weapon", &m[5])? } else { 0 },
        armour_level: if has[1] { num(ln, "armour", &m[6])? } else { 0 },
        level: if has[2] {
            Some(num(ln, "level", &m[7])?)
        } else {
            None
        },
        skills,
        hp: num(ln, "hp", &m[3])?,
        max_hp: num(ln, "max_hp", &m[4])?,
        stress: if has[4] {
            Some(num(ln, "stress", &m[9])?)
        } else {
            None
        },
        status,
    })
}

/// Whether a path is refused: any component named `profile_0` (the user's
/// real campaign slot), compared without case. Shared by every `dd-train`
/// command that takes a path.
pub fn refuses_path(path: &Path) -> bool {
    path.components().any(|c| match c {
        Component::Normal(n) => n.to_string_lossy().eq_ignore_ascii_case("profile_0"),
        _ => false,
    })
}

/// Reads and parses one snapshot file. Only the given path is touched; a
/// path with a component named `profile_0` (the user's real campaign slot) is
/// refused before anything is opened.
pub fn load_snapshot(path: &Path) -> Result<Snapshot, ValidateError> {
    if refuses_path(path) {
        return Err(ValidateError::Io(
            "refused: path names profile_0 (use copies of a spare slot such as profile_1)".into(),
        ));
    }
    let meta = std::fs::metadata(path).map_err(|e| ValidateError::Io(e.kind().to_string()))?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return Err(ValidateError::Io(
            "not a regular file or larger than 1 MiB".into(),
        ));
    }
    let text =
        std::fs::read_to_string(path).map_err(|e| ValidateError::Io(e.kind().to_string()))?;
    parse_snapshot(&text)
}

// -------------------------------------------------------------- report ---

/// One discrepancy between observation and simulator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// Suspect ledger row.
    pub rule: RuleId,
    /// Unit label (empty for whole-snapshot findings).
    pub unit: String,
    /// What was compared.
    pub field: &'static str,
    /// What the snapshots show.
    pub observed: String,
    /// What the simulator can produce.
    pub expected: String,
}

/// Per-rule tally.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Tally {
    /// Comparisons made.
    pub checked: u32,
    /// Comparisons not possible (unknown value, unmodelled token).
    pub skipped: u32,
    /// Findings.
    pub failed: u32,
}

/// What a validation run says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// Replay seeds used.
    pub seeds: u32,
    /// Discrepancies.
    pub findings: Vec<Finding>,
    /// Per rule tally, in [`RuleId::ALL`] order.
    pub tally: Vec<(RuleId, Tally)>,
    /// Scenario notes from the compiler (approximations the replay carries).
    pub notes: Vec<String>,
}

/// Mechanics this harness does not check (printed in every report).
pub const UNCOVERED: [&str; 7] = [
    "monster turns after the hero action (only the hero action is replayed)",
    "statuses present before the action are not injected into the sim state",
    "status removal and duration ticks (only newly appearing statuses are checked)",
    "summoned units (units absent from the before snapshot are ignored)",
    "items, camp and torch effects",
    "exact RNG equality (distributions only; envelope is sampled, tails can be missed)",
    "Death's Door stat penalties and recovery buffs",
];

impl Report {
    /// True when no discrepancy was found.
    pub fn clean(&self) -> bool {
        self.findings.is_empty()
    }

    /// Human-readable report.
    pub fn to_text(&self) -> String {
        let mut o = String::new();
        let _ = writeln!(
            o,
            "validation: {} finding(s), {} seeds",
            self.findings.len(),
            self.seeds
        );
        for (r, t) in &self.tally {
            let _ = writeln!(
                o,
                "  {:<15} checked {:>3} skipped {:>3} failed {:>3}  [{}]",
                r.slug(),
                t.checked,
                t.skipped,
                t.failed,
                r.ledger_row()
            );
        }
        for f in &self.findings {
            let _ = writeln!(
                o,
                "FINDING {} unit={} field={} observed={} sim_range={}",
                f.rule.slug(),
                if f.unit.is_empty() { "-" } else { &f.unit },
                f.field,
                f.observed,
                f.expected
            );
        }
        for n in &self.notes {
            let _ = writeln!(o, "note: {n}");
        }
        for u in UNCOVERED {
            let _ = writeln!(o, "uncovered: {u}");
        }
        o
    }

    /// Structured JSON report (hand-written writer, no extra dependency).
    pub fn to_json(&self) -> String {
        let mut o = String::from("{");
        let _ = write!(o, "\"seeds\":{},\"clean\":{},", self.seeds, self.clean());
        o.push_str("\"tally\":[");
        for (i, (r, t)) in self.tally.iter().enumerate() {
            if i > 0 {
                o.push(',');
            }
            let _ = write!(
                o,
                "{{\"rule\":{},\"ledger_row\":{},\"checked\":{},\"skipped\":{},\"failed\":{}}}",
                js(r.slug()),
                js(r.ledger_row()),
                t.checked,
                t.skipped,
                t.failed
            );
        }
        o.push_str("],\"findings\":[");
        for (i, f) in self.findings.iter().enumerate() {
            if i > 0 {
                o.push(',');
            }
            let _ = write!(
                o,
                "{{\"rule\":{},\"unit\":{},\"field\":{},\"observed\":{},\"sim_range\":{}}}",
                js(f.rule.slug()),
                js(&f.unit),
                js(f.field),
                js(&f.observed),
                js(&f.expected)
            );
        }
        o.push_str("],\"notes\":[");
        o.push_str(&join_js(self.notes.iter().map(String::as_str)));
        o.push_str("],\"uncovered\":[");
        o.push_str(&join_js(UNCOVERED.iter().copied()));
        o.push_str("]}");
        o
    }
}

fn join_js<'a>(it: impl Iterator<Item = &'a str>) -> String {
    it.map(js).collect::<Vec<_>>().join(",")
}

fn js(s: &str) -> String {
    let mut o = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

struct Acc {
    findings: Vec<Finding>,
    tally: [Tally; RuleId::ALL.len()],
}

impl Acc {
    fn idx(r: RuleId) -> usize {
        RuleId::ALL.iter().position(|x| *x == r).unwrap_or(0)
    }
    fn check(&mut self, r: RuleId, ok: bool, f: impl FnOnce() -> Finding) {
        let t = &mut self.tally[Self::idx(r)];
        t.checked += 1;
        if !ok {
            t.failed += 1;
            self.findings.push(f());
        }
    }
    fn pass(&mut self, r: RuleId) {
        self.tally[Self::idx(r)].checked += 1;
    }
    fn skip(&mut self, r: RuleId) {
        self.tally[Self::idx(r)].skipped += 1;
    }
}

// -------------------------------------------------------------- replay ---

/// What the simulator can do to one slot, over all seeds.
#[derive(Clone, Default)]
struct Envelope {
    hp_alive: Option<(i32, i32)>,
    stress: Option<(i32, i32)>,
    ranks: u8,
    statuses: BTreeSet<&'static str>,
    can_survive: bool,
    can_corpse: bool,
    can_removed: bool,
    can_dd: bool,
    can_not_dd: bool,
}

fn widen(r: &mut Option<(i32, i32)>, v: i32) {
    *r = Some(match *r {
        None => (v, v),
        Some((a, b)) => (a.min(v), b.max(v)),
    });
}

fn buff_count(s: &BattleState, slot: usize) -> usize {
    s.buffs[slot][..MAX_BUFFS]
        .iter()
        .filter(|b| b.is_some())
        .count()
}

fn sim_statuses(s: &BattleState, slot: usize, base_buffs: usize) -> Vec<&'static str> {
    let mut v = Vec::new();
    let dot = |d: &[dd_sim::state::Dot; MAX_DOTS]| d.iter().any(|x| x.rounds > 0 && x.amount > 0);
    if s.has(slot, flag::STUNNED) {
        v.push("stun");
    }
    if s.mark[slot] > 0 {
        v.push("mark");
    }
    if dot(&s.bleed[slot]) {
        v.push("bleed");
    }
    if dot(&s.blight[slot]) {
        v.push("blight");
    }
    if dot(&s.horror[slot]) {
        v.push("horror");
    }
    if buff_count(s, slot) > base_buffs {
        v.push("buff");
    }
    if s.guard_by[slot] != NO_SLOT {
        v.push("guard");
    }
    if s.riposte[slot] > 0 {
        v.push("riposte");
    }
    v
}

fn finding(
    rule: RuleId,
    unit: &str,
    field: &'static str,
    observed: String,
    expected: String,
) -> Finding {
    Finding {
        rule,
        unit: unit.to_owned(),
        field,
        observed,
        expected,
    }
}

fn range_str(r: Option<(i32, i32)>) -> String {
    match r {
        Some((a, b)) => format!("{a}..={b}"),
        None => "none".into(),
    }
}

/// Validates `after` against a replay of the observed action from `before`.
pub fn validate(
    c: &Content,
    before: &Snapshot,
    after: &Snapshot,
    seeds: u32,
) -> Result<Report, ValidateError> {
    let action = after
        .action
        .as_ref()
        .ok_or_else(|| ValidateError::Input("the after snapshot has no `action` record".into()))?;
    if seeds == 0 {
        return Err(ValidateError::Input("seeds must be at least 1".into()));
    }
    // Scenario from the before snapshot, ranks front to back.
    let mut heroes: Vec<&UnitObs> = before
        .units
        .iter()
        .filter(|u| u.side == UnitSide::Hero)
        .collect();
    let mut monsters: Vec<&UnitObs> = before
        .units
        .iter()
        .filter(|u| u.side == UnitSide::Monster)
        .collect();
    heroes.sort_by_key(|u| u.rank);
    monsters.sort_by_key(|u| u.rank);
    if let Some(u) = before
        .units
        .iter()
        .find(|u| u.status.contains("dead") || u.status.contains("corpse"))
    {
        return Err(ValidateError::Input(format!(
            "unit `{}` is already dead or a corpse in the before snapshot (not supported)",
            clip(&u.key)
        )));
    }
    let scenario = Scenario {
        heroes: heroes
            .iter()
            .map(|u| {
                let mut h = HeroSpec::new(&u.class, &[]);
                h.weapon_level = u.weapon_level;
                h.armour_level = u.armour_level;
                h.skills = u.skills.clone();
                h.level = u.level;
                h
            })
            .collect(),
        monsters: monsters.iter().map(|u| u.class.clone()).collect(),
        max_rounds: None,
        allow_retreat: false,
        torch: None,
    };
    let compiled =
        compile(c, &scenario, false).map_err(|e| ValidateError::Scenario(e.to_string()))?;
    let template = compiled.template;
    let slot_of = |key: &str| -> Option<usize> {
        heroes
            .iter()
            .position(|u| u.key == key)
            .or_else(|| monsters.iter().position(|u| u.key == key).map(|i| i + 4))
    };
    let unit_of = |slot: usize| -> &UnitObs {
        if slot < 4 {
            heroes[slot]
        } else {
            monsters[slot - 4]
        }
    };
    let slots: Vec<usize> = (0..heroes.len()).chain(4..4 + monsters.len()).collect();

    let mut acc = Acc {
        findings: Vec::new(),
        tally: [Tally::default(); RuleId::ALL.len()],
    };

    // Max HP at fight start.
    for &slot in &slots {
        let u = unit_of(slot);
        let (rule, field) = if slot < 4 {
            (RuleId::HeroStats, "max_hp")
        } else {
            (RuleId::MonsterStats, "max_hp")
        };
        let sim_hp = i32::from(template.max_hp[slot]);
        acc.check(rule, sim_hp == u.max_hp, || {
            finding(
                rule,
                &u.key,
                field,
                u.max_hp.to_string(),
                sim_hp.to_string(),
            )
        });
    }

    // Turn order feasibility (seed independent).
    if let Some(order) = &before.order {
        check_order(c, &template, order, &slot_of, &mut acc);
    }

    // The action as a sim action index.
    let actor_slot = slot_of(&action.actor).filter(|s| *s < 4).ok_or_else(|| {
        ValidateError::Input(format!(
            "action actor `{}` is not a hero",
            clip(&action.actor)
        ))
    })?;
    let mut base = template;
    for &slot in &slots {
        let u = unit_of(slot);
        base.hp[slot] = i16::try_from(u.hp)
            .map_err(|_| ValidateError::Input(format!("hp of `{}` out of range", clip(&u.key))))?;
        if let Some(st) = u.stress
            && slot < 4
        {
            base.stress[slot] = i16::try_from(st).map_err(|_| {
                ValidateError::Input(format!("stress of `{}` out of range", clip(&u.key)))
            })?;
        }
        if u.status.contains("dd") && slot < 4 {
            base.flags[slot] |= flag::DEATHS_DOOR;
        }
        if u.status.contains("stun") {
            base.flags[slot] |= flag::STUNNED;
        }
    }
    base.actor = actor_slot as u8;
    base.round = 1;
    let entry = (0..4u8).find(|&e| {
        let idx = base.skills[actor_slot][e as usize];
        idx != NONE16 && c.skills[idx as usize].id == action.skill
    });
    let a_idx = entry.map(|e| {
        let sk = &c.skills[base.skills[actor_slot][e as usize] as usize];
        let t = if sk.area || sk.side == Side::SelfOnly {
            0
        } else {
            action.target_rank.saturating_sub(1).min(3)
        };
        e * 4 + t
    });
    let legal =
        a_idx.is_some_and(|a| (a as usize) < NUM_ACTIONS && action::mask(c, &base) & (1 << a) != 0);
    let mut env: Vec<Envelope> = vec![Envelope::default(); 8];
    if !legal {
        acc.check(RuleId::LaunchTarget, false, || {
            finding(
                RuleId::LaunchTarget,
                &action.actor,
                "action",
                format!("{} -> rank {}", clip(&action.skill), action.target_rank),
                "not legal in the sim for the observed before state".into(),
            )
        });
        return Ok(finish(acc, seeds, &compiled));
    }
    acc.pass(RuleId::LaunchTarget);
    let a_idx = a_idx.unwrap_or(0);
    let base_buffs: Vec<usize> = (0..8).map(|s| buff_count(&base, s)).collect();

    for i in 0..seeds {
        let mut s = base;
        s.rng = Streams::from_seed(Seed {
            run: u64::from(i),
            env: 0,
            episode: 0,
        });
        if action::apply(c, &mut s, a_idx).is_err() {
            return Err(ValidateError::Scenario(
                "the sim refused a mask-legal action".into(),
            ));
        }
        for &slot in &slots {
            let e = &mut env[slot];
            let alive = s.active(slot);
            if alive {
                e.can_survive = true;
                widen(&mut e.hp_alive, i32::from(s.hp[slot]));
                e.ranks |= 1 << s.rank_of(slot).min(7);
                for t in sim_statuses(&s, slot, base_buffs[slot]) {
                    e.statuses.insert(t);
                }
                if s.has(slot, flag::DEATHS_DOOR) {
                    e.can_dd = true;
                } else {
                    e.can_not_dd = true;
                }
            } else if s.has(slot, flag::CORPSE) && s.occupied(slot) {
                e.can_corpse = true;
            } else {
                e.can_removed = true;
            }
            if slot < 4 {
                widen(&mut e.stress, i32::from(s.stress[slot]));
            }
        }
    }

    // Compare the after snapshot.
    for &slot in &slots {
        let u = unit_of(slot);
        let e = &env[slot];
        let after_u = after.units.iter().find(|x| x.key == u.key);
        let dead_removed = after_u.is_none_or(|x| x.status.contains("dead"));
        let corpse = after_u.is_some_and(|x| x.status.contains("corpse"));
        let death_rule = if slot < 4 {
            RuleId::DeathsDoor
        } else {
            RuleId::MonsterDeath
        };
        if dead_removed || corpse {
            let (ok, what) = if corpse {
                (e.can_corpse, "corpse")
            } else {
                (e.can_removed || (slot < 4 && e.can_corpse), "removed/dead")
            };
            acc.check(death_rule, ok, || {
                finding(
                    death_rule,
                    &u.key,
                    "death",
                    what.into(),
                    format!(
                        "survive={} corpse={} removed={}",
                        e.can_survive, e.can_corpse, e.can_removed
                    ),
                )
            });
            continue;
        }
        let Some(a) = after_u else { continue };
        // Observed alive.
        acc.check(death_rule, e.can_survive, || {
            finding(
                death_rule,
                &u.key,
                "death",
                "alive".into(),
                "the sim kills this unit under every seed".into(),
            )
        });
        if !e.can_survive {
            continue;
        }
        // HP.
        let ok = e.hp_alive.is_some_and(|(lo, hi)| (lo..=hi).contains(&a.hp));
        acc.check(RuleId::DamageRoll, ok, || {
            finding(
                RuleId::DamageRoll,
                &u.key,
                "hp",
                format!("{} -> {} (delta {})", u.hp, a.hp, a.hp - u.hp),
                format!("{} (delta from {})", range_str(e.hp_alive), u.hp),
            )
        });
        // Death's Door flag (heroes).
        if slot < 4 {
            let obs_dd = a.status.contains("dd");
            let ok = if obs_dd { e.can_dd } else { e.can_not_dd };
            acc.check(RuleId::DeathsDoor, ok, || {
                finding(
                    RuleId::DeathsDoor,
                    &u.key,
                    "deaths_door",
                    obs_dd.to_string(),
                    format!("can_dd={} can_not_dd={}", e.can_dd, e.can_not_dd),
                )
            });
        }
        // Stress.
        match (slot < 4, a.stress, u.stress) {
            (true, Some(st), Some(_)) => {
                let ok = e.stress.is_some_and(|(lo, hi)| (lo..=hi).contains(&st));
                acc.check(RuleId::StressEffects, ok, || {
                    finding(
                        RuleId::StressEffects,
                        &u.key,
                        "stress",
                        format!("{} -> {}", u.stress.unwrap_or(0), st),
                        range_str(e.stress),
                    )
                });
            }
            (true, _, _) => acc.skip(RuleId::StressEffects),
            _ => {}
        }
        // Rank.
        let ok = e.ranks & (1 << a.rank.min(7)) != 0;
        acc.check(RuleId::Moves, ok, || {
            finding(
                RuleId::Moves,
                &u.key,
                "rank",
                format!("{} -> {}", u.rank, a.rank),
                format!("rank mask {:#06b}", e.ranks >> 1),
            )
        });
        // Newly appearing statuses.
        for t in &a.status {
            if u.status.contains(t) || matches!(t.as_str(), "dd" | "dead" | "corpse") {
                continue;
            }
            let known = [
                "stun", "mark", "bleed", "blight", "horror", "buff", "guard", "riposte",
            ];
            if !known.contains(&t.as_str()) {
                acc.skip(RuleId::StatusEffects);
                continue;
            }
            let ok = e.statuses.contains(t.as_str());
            acc.check(RuleId::StatusEffects, ok, || {
                finding(
                    RuleId::StatusEffects,
                    &u.key,
                    "status_applied",
                    t.clone(),
                    format!("{:?}", e.statuses),
                )
            });
        }
    }
    Ok(finish(acc, seeds, &compiled))
}

fn finish(acc: Acc, seeds: u32, compiled: &dd_sim::CompiledScenario) -> Report {
    Report {
        seeds,
        findings: acc.findings,
        tally: RuleId::ALL
            .iter()
            .enumerate()
            .map(|(i, r)| (*r, acc.tally[i]))
            .collect(),
        notes: compiled
            .report
            .approximated
            .iter()
            .map(|n| format!("approximated: {n}"))
            .chain(
                compiled
                    .report
                    .unsupported
                    .iter()
                    .map(|n| format!("unsupported (compiled non-strict): {n}")),
            )
            .collect(),
    }
}

fn check_order(
    c: &Content,
    template: &BattleState,
    order: &[String],
    slot_of: &dyn Fn(&str) -> Option<usize>,
    acc: &mut Acc,
) {
    let die = c.rules.initiative_die;
    let mut entries: Vec<(&str, usize)> = Vec::new();
    for k in order {
        match slot_of(k) {
            Some(s) => entries.push((k, s)),
            None => {
                acc.check(RuleId::Initiative, false, || {
                    finding(
                        RuleId::Initiative,
                        k,
                        "order",
                        "unit not in the before snapshot".into(),
                        "listed units".into(),
                    )
                });
                return;
            }
        }
    }
    // Turns per unit per round.
    let turns = |slot: usize| -> usize {
        if slot < 4 {
            1
        } else {
            usize::from(c.monsters[template.class[slot] as usize].turns_per_round)
        }
    };
    for &(k, slot) in &entries {
        let n = entries.iter().filter(|(_, s)| *s == slot).count();
        acc.check(RuleId::Initiative, n <= turns(slot), || {
            finding(
                RuleId::Initiative,
                k,
                "turns_in_round",
                n.to_string(),
                format!("at most {}", turns(slot)),
            )
        });
    }
    // Every ordered pair (earlier, later) needs max roll(earlier) >= min roll(later);
    // on a tie the tie-break key (heroes first, lower rank, lower slot) must put
    // the earlier unit first.
    for i in 0..entries.len() {
        for j in i + 1..entries.len() {
            let (ka, a) = entries[i];
            let (kb, b) = entries[j];
            if a == b {
                continue;
            }
            let max_a = sim::speed(c, template, a) + die;
            let min_b = sim::speed(c, template, b) + 1;
            let tie_key = |s: usize| (u8::from(s >= 4), template.rank_of(s), s);
            let ok = max_a > min_b || (max_a == min_b && tie_key(a) < tie_key(b));
            acc.check(RuleId::Initiative, ok, || {
                finding(
                    RuleId::Initiative,
                    ka,
                    "order",
                    format!("{ka} before {kb}"),
                    format!("max roll {max_a} vs min roll {min_b}"),
                )
            });
        }
    }
}

/// CLI entry (`dd-train validate`): `--before FILE --after FILE [--seeds N]
/// [--json]`. Reads only the two given files, prints the report to stdout and
/// returns the process exit code (0 clean, 1 findings, 2 usage or input error).
/// Uses the synthetic dd-sim content (v0); real-install content comes later.
pub fn run_cli(args: &[String]) -> i32 {
    let (mut before, mut after) = (None, None);
    let (mut seeds, mut json) = (DEFAULT_SEEDS, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--before" => before = it.next().cloned(),
            "--after" => after = it.next().cloned(),
            "--seeds" => match it.next().and_then(|v| v.parse().ok()) {
                Some(n) => seeds = n,
                None => return usage(),
            },
            "--json" => json = true,
            _ => return usage(),
        }
    }
    let (Some(before), Some(after)) = (before, after) else {
        return usage();
    };
    let run = || -> Result<Report, ValidateError> {
        let b = load_snapshot(Path::new(&before))?;
        let a = load_snapshot(Path::new(&after))?;
        validate(&dd_sim::synthetic::content(), &b, &a, seeds)
    };
    match run() {
        Ok(r) => {
            if json {
                println!("{}", r.to_json());
            } else {
                print!("{}", r.to_text());
            }
            i32::from(!r.clean())
        }
        Err(e) => {
            eprintln!("validate: {e}");
            2
        }
    }
}

fn usage() -> i32 {
    eprintln!(
        "usage: dd-train validate --before FILE --after FILE [--seeds N] [--json]\n\
         files are snapshot copies of a spare slot (profile_1), never profile_0"
    );
    2
}

#[cfg(test)]
mod tests {
    use super::*;
    use dd_sim::synthetic;

    /// Snapshot of a sim state; labels `h1..`/`m1..` follow the slot order.
    fn snap_of(c: &Content, sc: &Scenario, s: &BattleState) -> Snapshot {
        let mut units = Vec::new();
        for slot in 0..8 {
            if !s.occupied(slot) {
                continue;
            }
            let hero = slot < 4;
            let mut status = BTreeSet::new();
            for t in sim_statuses(s, slot, 0) {
                status.insert(t.to_owned());
            }
            if s.has(slot, flag::DEATHS_DOOR) {
                status.insert("dd".to_owned());
            }
            if s.has(slot, flag::CORPSE) {
                status.insert("corpse".to_owned());
            }
            let h = hero.then(|| &sc.heroes[slot]);
            units.push(UnitObs {
                key: if hero {
                    format!("h{}", slot + 1)
                } else {
                    format!("m{}", slot - 3)
                },
                side: if hero {
                    UnitSide::Hero
                } else {
                    UnitSide::Monster
                },
                rank: s.rank_of(slot),
                class: if hero {
                    c.heroes[s.class[slot] as usize].id.clone()
                } else {
                    sc.monsters[slot - 4].clone()
                },
                weapon_level: 0,
                armour_level: 0,
                level: Some(0),
                skills: h.map(|h| h.skills.clone()).unwrap_or_default(),
                hp: i32::from(s.hp[slot]),
                max_hp: i32::from(s.max_hp[slot]),
                stress: hero.then(|| i32::from(s.stress[slot])),
                status,
            });
        }
        Snapshot {
            units,
            order: None,
            action: None,
        }
    }

    /// Before snapshot of synthetic fight 0, then the hero action `a` run with
    /// a seed outside the replay set (replay seeds are 0..seeds).
    fn pair(a_skill: &str, target: u8) -> (Content, Snapshot, Snapshot) {
        let c = synthetic::content();
        let sc = synthetic::scenarios().remove(0);
        let before = {
            // Fresh template state, no round started: the same base the harness builds.
            let comp = compile(&c, &sc, false).unwrap();
            snap_of(&c, &sc, &comp.template)
        };
        let comp = compile(&c, &sc, false).unwrap();
        let mut s = comp.template;
        s.rng = Streams::from_seed(Seed::single(9_000_001));
        s.actor = 0;
        s.round = 1;
        let entry = (0..4u8)
            .find(|&e| c.skills[s.skills[0][e as usize] as usize].id == a_skill)
            .unwrap();
        action::apply(&c, &mut s, entry * 4 + target - 1).unwrap();
        let mut after = snap_of(&c, &sc, &s);
        after.action = Some(ActionObs {
            actor: "h1".into(),
            skill: a_skill.into(),
            target_rank: target,
        });
        (c, before, after)
    }

    #[test]
    fn matching_pair_is_clean_and_covers_rules() {
        let (c, b, a) = pair("strike", 1);
        let r = validate(&c, &b, &a, 256).unwrap();
        assert!(r.clean(), "{}", r.to_text());
        let t = |rule| r.tally.iter().find(|(x, _)| *x == rule).unwrap().1;
        assert!(t(RuleId::DamageRoll).checked >= 1);
        assert!(t(RuleId::HeroStats).checked == 4);
        assert!(t(RuleId::StressEffects).checked >= 1);
    }

    #[test]
    fn hp_outside_range_is_reported_per_rule() {
        let (c, b, mut a) = pair("strike", 1);
        // The target heals above its starting HP: impossible for a damage skill.
        let m = a.units.iter_mut().find(|u| u.key == "m1").unwrap();
        m.hp = m.max_hp + 5;
        let r = validate(&c, &b, &a, 128).unwrap();
        assert!(!r.clean());
        let f = r
            .findings
            .iter()
            .find(|f| f.rule == RuleId::DamageRoll && f.unit == "m1")
            .expect("damage finding");
        assert_eq!(f.field, "hp");
    }

    #[test]
    fn impossible_stress_status_and_rank_are_reported() {
        let (c, b, mut a) = pair("strike", 1);
        let h = a.units.iter_mut().find(|u| u.key == "h2").unwrap();
        h.stress = Some(77); // a hero skill never stresses an ally by 77
        h.rank = 4; // and never moves a bystander to the back
        let m = a.units.iter_mut().find(|u| u.key == "m2").unwrap();
        m.status.insert("blight".into()); // strike has no blight effect
        let r = validate(&c, &b, &a, 128).unwrap();
        let rules: BTreeSet<_> = r.findings.iter().map(|f| f.rule).collect();
        assert!(rules.contains(&RuleId::StressEffects), "{}", r.to_text());
        assert!(rules.contains(&RuleId::Moves), "{}", r.to_text());
        assert!(rules.contains(&RuleId::StatusEffects), "{}", r.to_text());
    }

    #[test]
    fn death_that_the_sim_cannot_produce_is_reported() {
        let (c, b, mut a) = pair("strike", 1);
        // Strike deals at most a few HP; m4 is not even targeted.
        let m = a.units.iter_mut().find(|u| u.key == "m4").unwrap();
        m.status.insert("dead".into());
        m.hp = 0;
        let r = validate(&c, &b, &a, 64).unwrap();
        assert!(
            r.findings
                .iter()
                .any(|f| f.rule == RuleId::MonsterDeath && f.unit == "m4")
        );
    }

    #[test]
    fn illegal_action_is_a_launch_target_finding() {
        let (c, b, mut a) = pair("strike", 1);
        a.action.as_mut().unwrap().skill = "no_such_skill".into();
        let r = validate(&c, &b, &a, 8).unwrap();
        assert_eq!(r.findings.len(), 1);
        assert_eq!(r.findings[0].rule, RuleId::LaunchTarget);
    }

    #[test]
    fn max_hp_mismatch_is_a_stats_finding() {
        let (c, mut b, a) = pair("strike", 1);
        b.units[0].max_hp += 3;
        let r = validate(&c, &b, &a, 8).unwrap();
        assert!(r.findings.iter().any(|f| f.rule == RuleId::HeroStats));
    }

    #[test]
    fn turn_order_feasibility() {
        let (c, mut b, a) = pair("strike", 1);
        // A unit twice in a round (heroes have one turn) is impossible.
        b.order = Some(vec!["h1".into(), "m1".into(), "h1".into()]);
        let r = validate(&c, &b, &a, 8).unwrap();
        assert!(r.findings.iter().any(|f| f.rule == RuleId::Initiative));
        // The sim's own order is accepted: all four heroes then monsters is
        // only feasible if speeds allow it, so build it from a real queue.
        let comp = compile(&c, &synthetic::scenarios().remove(0), false).unwrap();
        let mut s = comp.template;
        s.rng = Streams::from_seed(Seed::single(5));
        sim::advance(&c, &mut s);
        let q: Vec<String> = s.queue[..s.queue_len as usize]
            .iter()
            .map(|&x| {
                if x < 4 {
                    format!("h{}", x + 1)
                } else {
                    format!("m{}", x - 3)
                }
            })
            .collect();
        let (_, mut b2, a2) = pair("strike", 1);
        b2.order = Some(q);
        let r2 = validate(&c, &b2, &a2, 8).unwrap();
        assert!(
            !r2.findings.iter().any(|f| f.rule == RuleId::Initiative),
            "{}",
            r2.to_text()
        );
        assert!(
            r2.tally
                .iter()
                .any(|(x, t)| *x == RuleId::Initiative && t.checked > 0)
        );
    }

    #[test]
    fn text_roundtrip_and_report_outputs() {
        let text = "\
# synthetic
unit h1 side=hero rank=1 class=syn_guard weapon=0 armour=0 level=0 skills=strike:0,bash:0 hp=33 max_hp=33 stress=0 status=
unit m1 side=monster rank=1 class=syn_grunt hp=10 max_hp=10 status=bleed,mark
order h1,m1
action actor=h1 skill=strike target=1
";
        let s = parse_snapshot(text).unwrap();
        assert_eq!(s.units.len(), 2);
        assert_eq!(s.units[0].skills.len(), 2);
        assert_eq!(s.units[1].status.len(), 2);
        assert_eq!(s.order.as_ref().unwrap().len(), 2);
        assert_eq!(s.action.as_ref().unwrap().target_rank, 1);

        let (c, b, mut a) = pair("strike", 1);
        a.units.iter_mut().find(|u| u.key == "m1").unwrap().hp = 999;
        let r = validate(&c, &b, &a, 16).unwrap();
        let j = r.to_json();
        assert!(j.starts_with('{') && j.ends_with('}'));
        assert!(j.contains("\"rule\":\"damage_roll\""));
        assert!(j.contains("\"clean\":false"));
        assert!(r.to_text().contains("FINDING damage_roll"));
        assert!(r.to_text().contains("uncovered:"));
    }

    #[test]
    fn parser_rejects_bad_input() {
        for bad in [
            "unit h1 side=hero rank=1 class=x hp=1 max_hp=1", // hero without skills/weapon
            "unit m1 side=monster rank=9 class=x hp=1 max_hp=1",
            "unit m1 side=monster rank=1 class=x hp=1 max_hp=1 status=weird",
            "unit m1 side=monster rank=1 class=x hp=1 max_hp=1 extra=1",
            "bogus line",
            "unit m1 side=monster rank=1 class=x hp=1\nunit m1 side=monster rank=1 class=x hp=1 max_hp=1",
        ] {
            assert!(parse_snapshot(bad).is_err(), "{bad}");
        }
        let dup = "unit m1 side=monster rank=1 class=x hp=1 max_hp=1\n\
                   unit m1 side=monster rank=2 class=x hp=1 max_hp=1";
        assert!(matches!(parse_snapshot(dup), Err(ValidateError::Input(_))));
    }

    #[test]
    fn profile_0_is_refused_before_any_io() {
        for p in [
            "/x/profile_0/save_battle.json",
            "profile_0/a",
            "/x/PROFILE_0/a",
        ] {
            match load_snapshot(Path::new(p)) {
                Err(ValidateError::Io(m)) => assert!(m.contains("profile_0"), "{m}"),
                other => panic!("{other:?}"),
            }
        }
        // A missing spare-slot path fails as plain I/O, not as the guard.
        match load_snapshot(Path::new("/nonexistent/profile_1/a")) {
            Err(ValidateError::Io(m)) => assert!(!m.contains("profile_0")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn every_rule_id_names_a_real_ledger_row() {
        let doc = include_str!("../../../docs/design/dd-sim.md");
        for r in RuleId::ALL {
            assert!(
                doc.contains(&format!("| {} |", r.ledger_row())),
                "no ledger row for {}",
                r.slug()
            );
        }
        let slugs: BTreeSet<_> = RuleId::ALL.iter().map(|r| r.slug()).collect();
        assert_eq!(slugs.len(), RuleId::ALL.len());
    }
}
