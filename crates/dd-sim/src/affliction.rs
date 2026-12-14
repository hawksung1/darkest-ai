//! Affliction and virtue behaviour (sprint-2 item A7a; rules-coverage
//! backlog 2; ledger rows in `docs/design/dd-sim.md` section 11).
//!
//! **Off by default** ([`AfflictionRules::enabled`] is false): a fight then
//! behaves exactly as before (an afflicted hero is a flag plus the trait's
//! stat buffs; no act-outs). With the switch on, this module adds, around
//! the existing resolve check in `sim::add_stress`:
//!
//! 1. **Onset**: when a hero becomes afflicted or virtuous (the flag the
//!    resolve check sets), [`sync`] picks the specific trait by weight, applies
//!    its buffs and max HP change, and records the acquisition in the hero's
//!    history (weights grow with it). The virtue-or-affliction chance itself
//!    is still the resolve check's (25 % base, plus buffs, 1-95 %).
//!    [`apply_level_gap`] turns the dungeon level gap (-5 % per level) into a
//!    `VirtueChance` buff so the same check uses it.
//! 2. **Turn-start act-outs** ([`before_turn`], the single hook `sim::advance`
//!    calls before a hero acts): one weighted roll over the trait's
//!    `combat_start_turn_act_outs` rows, with the spacing rules (the same hero
//!    cannot act out twice in a row, two heroes cannot act out back to back).
//!    Virtues use the same rows (their start-of-turn effect), without
//!    spacing.
//! 3. **Counters**: everything the model cannot do is counted in
//!    [`AfflictionCounters`] and listed by [`report`]; nothing is replaced by
//!    a default (CLAUDE.md rule 3).
//!
//! Sources and tags used below: **[data]** a value read from
//! `shared/trait/trait_library.json` at run time (ids, weights, numbers);
//! **[wiki]** second-hand paraphrase in `docs/research/
//! rules-batch1-afflictions-light-food.md` (darkestdungeon.wiki.gg
//! Afflictions and Virtue pages); **[fixture]** an id spelling that only the
//! repo's invented trait fixture shows; **[recalled]** an id spelling written
//! from memory of the game's files, **not** in any repo source; **[unverified]**
//! our reading. Which act-out ids the install really uses is not known to
//! the repo: `dd-data-check` now prints a census (`dd_data::traits::
//! act_out_census`), and until it has been read an id that is not in
//! [`ACT_OUT_IDS`] is **unsupported and counted**, never guessed.
//!
//! RNG: all random numbers of this module come from its own PCG32 stream
//! ([`AfflictionState`]), seeded on first use from a *copy* of the combat
//! stream (the combat stream itself is not advanced), so enabling the module
//! never shifts the draws of hits, crits or effects. The stream's seed is
//! read from the combat stream's state at first use, so two rollouts that
//! reached that point with different earlier actions get different affliction
//! draws: pairing of the affliction draws between rollouts is **not**
//! guaranteed (an alternative is seeding it from the episode seed at spawn).
//! Draw contract: one draw per onset pick (always, even with no
//! candidate), one per act-out roll of a hero with a usable table (always,
//! even when spacing blocks it), plus 2 for a random skill (entry, target)
//! when a legal skill exists.

use dd_data::traits::{ActOut, Trait};

use crate::action;
use crate::content::{Content, StatKind, TraitDef};
use crate::rng::Pcg32;
use crate::rules::SimRules;
use crate::sim::{self, KillCause};
use crate::state::{BattleState, BuffInst, NO_SLOT, PERMANENT, SIDE, flag};

/// Most traits tracked per hero history (traits are indexed in id order of
/// `Content::traits`; a trait past this index is never picked at onset and is
/// listed by [`report`]).
pub const MAX_TRAITS: usize = 24;
/// "No trait" marker in [`AfflictionState::trait_idx`].
pub const NO_TRAIT: u8 = u8::MAX;

/// Switches and numbers of the module (lives in `SimRules::affliction`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AfflictionRules {
    /// Master switch. Default false: the v0 behaviour (flag and buffs only).
    pub enabled: bool,
    /// Onset weight of an affliction with no history [wiki: 4].
    pub affliction_weight_base: f32,
    /// An affliction id with a lower base weight and that weight [wiki:
    /// Refracted 3; the id spelling is **unverified**].
    pub low_weight_affliction: (&'static str, f32),
    /// Weight added per earlier acquisition of the same affliction [wiki: +2;
    /// the wiki page's example (two Hopeless and one Masochistic give 8 and
    /// 6) is linear. The page also says "diminishing returns" (about 4-5 %
    /// more chance each time), which this linear model does not capture:
    /// **unverified**, kept as a switch].
    pub affliction_weight_step: f32,
    /// Onset weight of a virtue with no history [wiki-2nd, conflicting:
    /// research doc line 12 (verified-wiki) vs line 14 (guess)]: 4.
    pub virtue_weight_base: f32,
    /// Weight added per earlier acquisition of the same virtue [wiki-2nd,
    /// conflicting: research doc line 12 vs 14 guess]: +1.
    pub virtue_weight_step: f32,
    /// Virtue chance lost per level the hero is below the dungeon level
    /// [wiki: 5 %]. Used by [`apply_level_gap`].
    pub virtue_chance_per_level_gap: f32,
    /// Spacing rules of affliction act-outs [wiki: the same hero cannot act
    /// out twice in a row; two different heroes cannot act out back to
    /// back]. What counts as "in a row" (hero turns, not all units' turns)
    /// is **unverified**; a blocked roll is a normal turn (no re-roll,
    /// **unverified**).
    pub act_out_spacing: bool,
    /// A stress bark also hits the barking hero [**unverified**; the wiki
    /// says "the party" or "one ally"].
    pub bark_hits_self: bool,
    /// Rounds of "mark self" [wiki: 2 or 3, page unclear].
    pub mark_self_rounds: u8,
    /// Self-inflicted damage as a fraction of max HP [wiki: 10 %].
    pub self_hurt_fraction: f32,
    /// An act-out "pass" also costs the passed-turn stress of the data
    /// [**unverified**].
    pub pass_act_out_costs_stress: bool,
}

impl AfflictionRules {
    /// The documented numbers, switch off.
    pub const fn fallback() -> Self {
        AfflictionRules {
            enabled: false,
            affliction_weight_base: 4.0,
            low_weight_affliction: ("refracted", 3.0),
            affliction_weight_step: 2.0,
            virtue_weight_base: 4.0,
            virtue_weight_step: 1.0,
            virtue_chance_per_level_gap: 0.05,
            act_out_spacing: true,
            bark_hits_self: false,
            mark_self_rounds: 2,
            self_hurt_fraction: 0.10,
            pass_act_out_costs_stress: false,
        }
    }

    /// The same numbers with the module on.
    pub const fn enabled() -> Self {
        let mut r = Self::fallback();
        r.enabled = true;
        r
    }
}

impl Default for AfflictionRules {
    fn default() -> Self {
        Self::fallback()
    }
}

// --------------------------------------------------------- act-out table ----

/// What a turn-start act-out row does in the simulator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ActOutKind {
    /// Nothing happens (the filler row of the table).
    Nothing,
    /// Stress to the rest of the party (`amount` stress each, after the
    /// receiver's stress modifiers).
    BarkStress {
        /// Stress per hero.
        amount: i16,
    },
    /// Move in the lineup: `steps` > 0 back, < 0 forward (sign convention
    /// **unverified**). Does not end the turn [wiki].
    Move {
        /// Signed lineup steps.
        steps: i8,
    },
    /// The hero passes: the turn is lost [wiki].
    PassTurn,
    /// The hero uses a random legal skill and the turn ends [wiki]; entry and
    /// target are uniform [unverified].
    RandomSkill,
    /// The hero hurts itself for `AfflictionRules::self_hurt_fraction` of max
    /// HP [wiki 10 %].
    HurtSelf,
    /// The hero is marked for `AfflictionRules::mark_self_rounds` [wiki].
    MarkSelf,
    /// Virtue: heal self by this percent of max HP (the number's meaning as
    /// a percent is **unverified**; wiki Vigorous: 10 % max HP).
    HealSelf {
        /// Percent of max HP.
        percent: f32,
    },
    /// The hero attacks an ally with class-specific damage [wiki]: understood
    /// but **not simulated** (counted in `unsupported_act_outs`).
    AttackAlly,
    /// The id or its data is not understood: not simulated, counted.
    Unsupported,
}

/// Evidence for an act-out id spelling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdEvidence {
    /// Appears in the repo's invented trait fixture only (not a measurement
    /// of the install).
    Fixture,
    /// Recalled from the game's files by the author; **no repo source**.
    Recalled,
}

/// The act-out ids the simulator understands, with the evidence for each
/// spelling. This table is the gate: `kind_of` returns `Unsupported` for any
/// id not listed here (a test checks that the match arms and the table
/// agree). Once the census (`dd-data-check` "Traits" section) has been read,
/// reconcile the table with the install's real ids: remove spellings that do
/// not exist, correct the evidence, add real ids together with a match arm.
pub const ACT_OUT_IDS: &[(&str, IdEvidence)] = &[
    ("nothing", IdEvidence::Fixture),
    ("bark_stress", IdEvidence::Fixture),
    ("heal_self", IdEvidence::Fixture),
    ("change_position", IdEvidence::Recalled),
    ("pass_turn", IdEvidence::Recalled),
    ("random_skill", IdEvidence::Recalled),
    ("hurt_self", IdEvidence::Recalled),
    ("mark_self", IdEvidence::Recalled),
    ("attack_friendly", IdEvidence::Recalled),
];

/// One compiled act-out row.
#[derive(Debug, Clone, PartialEq)]
pub struct ActOutDef {
    /// Row id as in the data.
    pub id: String,
    /// What the simulator does.
    pub kind: ActOutKind,
    /// Selection weight [data].
    pub weight: f64,
    /// Hero classes the row is restricted to (empty = all) [data].
    pub classes: Vec<String>,
}

/// Compiled behaviour of one trait (the part of `TraitDef` this module owns).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TraitBehaviour {
    /// `is_generated` [data]: only traits with `Some(true)` can appear at
    /// onset (**unverified reading**; `None` is not generated, never
    /// defaulted).
    pub generated: Option<bool>,
    /// Turn-start rows in data order.
    pub act_outs: Vec<ActOutDef>,
    /// Why the table cannot be used (a row without a usable weight); `None`
    /// when usable. An unusable table is not rolled and the turn is counted.
    pub table_problem: Option<String>,
    /// Reaction act-out ids (refusals); never simulated, listed.
    pub reactions: Vec<String>,
}

/// Evidence of an act-out id spelling (`None` = the id is not in
/// [`ACT_OUT_IDS`], so it is unsupported).
pub fn id_evidence(id: &str) -> Option<IdEvidence> {
    ACT_OUT_IDS.iter().find(|(k, _)| *k == id).map(|(_, e)| *e)
}

fn kind_of(row: &ActOut) -> ActOutKind {
    let number = row.data.as_ref().and_then(|d| d.number_value);
    let text_empty = row
        .data
        .as_ref()
        .and_then(|d| d.string_value.as_deref())
        .is_none_or(str::is_empty);
    // The table is the gate: an id that is not in `ACT_OUT_IDS` is never
    // simulated, whatever the match below says.
    if id_evidence(&row.id).is_none() {
        return ActOutKind::Unsupported;
    }
    match row.id.as_str() {
        "nothing" => ActOutKind::Nothing,
        "bark_stress" => match number {
            // A non-empty `string_value` may name the target group (party or
            // one ally); its meaning is unknown, so such a row is not
            // simulated.
            Some(n) if text_empty && n.fract() == 0.0 && (1.0..=100.0).contains(&n) => {
                ActOutKind::BarkStress { amount: n as i16 }
            }
            _ => ActOutKind::Unsupported,
        },
        "change_position" => match number {
            Some(n) if n.fract() == 0.0 && (1.0..=3.0).contains(&n.abs()) => {
                ActOutKind::Move { steps: n as i8 }
            }
            _ => ActOutKind::Unsupported,
        },
        "pass_turn" => ActOutKind::PassTurn,
        "random_skill" => ActOutKind::RandomSkill,
        "hurt_self" => ActOutKind::HurtSelf,
        "mark_self" => ActOutKind::MarkSelf,
        "heal_self" => match number {
            Some(n) if n.is_finite() && n > 0.0 && n <= 100.0 => {
                ActOutKind::HealSelf { percent: n as f32 }
            }
            _ => ActOutKind::Unsupported,
        },
        "attack_friendly" => ActOutKind::AttackAlly,
        _ => ActOutKind::Unsupported,
    }
}

/// Compiles the behaviour of one trait from its data record.
pub fn compile_behaviour(t: &Trait) -> TraitBehaviour {
    let mut b = TraitBehaviour {
        generated: t.is_generated,
        reactions: t.reaction_act_outs.iter().map(|a| a.id.clone()).collect(),
        ..TraitBehaviour::default()
    };
    for row in &t.combat_start_turn_act_outs {
        match row.weight() {
            Some(w) => b.act_outs.push(ActOutDef {
                id: row.id.clone(),
                kind: kind_of(row),
                weight: w,
                classes: row.valid_hero_class_ids.clone(),
            }),
            None => {
                b.table_problem = Some(format!("act-out {}: no usable chance", row.id));
            }
        }
    }
    if b.table_problem.is_some() {
        b.act_outs.clear();
    }
    b
}

// ----------------------------------------------------------------- state ----

/// Things the module could not do, per battle (never silent).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AfflictionCounters {
    /// Onsets resolved to a trait.
    pub onsets: u16,
    /// Onsets with no candidate trait (the hero keeps the bare flag).
    pub unresolved_onsets: u16,
    /// Act-outs that took effect (or would have, see `unsupported_act_outs`).
    pub act_outs: u16,
    /// Rolls blocked by the spacing rules.
    pub blocked_by_spacing: u16,
    /// Act-outs chosen but not simulated (unmapped id, bad data, attack ally).
    pub unsupported_act_outs: u16,
    /// Hero turns of a flagged hero whose trait is not known (flag set
    /// before the battle without [`set_trait`], or no candidate at onset).
    pub unknown_trait_turns: u16,
    /// Hero turns whose trait table could not be rolled (no row or a row
    /// without a usable chance).
    pub unusable_table_turns: u16,
    /// Random-skill act-outs with no legal skill.
    pub no_legal_skill: u16,
}

/// Per-battle state of the module (`Copy`, fixed size, part of
/// `BattleState`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AfflictionState {
    initialised: bool,
    seeded: bool,
    rng: Pcg32,
    /// `AFFLICTED | VIRTUOUS` bits last seen per hero slot.
    seen: [u16; SIDE],
    /// Trait index (`Content::traits` id order) per hero slot, or
    /// [`NO_TRAIT`].
    trait_idx: [u8; SIDE],
    /// Max HP before the trait's change (`i16::MIN` = unknown, not restored).
    max_hp_before: [i16; SIDE],
    /// Times each trait was acquired, per hero slot (onset weights).
    history: [[u8; MAX_TRAITS]; SIDE],
    /// The hero's previous turn was an act-out.
    acted_out: [bool; SIDE],
    /// The previous hero turn (any hero) was an act-out.
    prev_turn_acted_out: bool,
    /// Counters.
    pub counters: AfflictionCounters,
}

impl Default for AfflictionState {
    fn default() -> Self {
        AfflictionState {
            initialised: false,
            seeded: false,
            rng: Pcg32::new(0, 0),
            seen: [0; SIDE],
            trait_idx: [NO_TRAIT; SIDE],
            max_hp_before: [i16::MIN; SIDE],
            history: [[0; MAX_TRAITS]; SIDE],
            acted_out: [false; SIDE],
            prev_turn_acted_out: false,
            counters: AfflictionCounters::default(),
        }
    }
}

impl AfflictionState {
    /// Trait index of a hero slot (`None` = no trait known).
    pub fn trait_of(&self, slot: usize) -> Option<usize> {
        (slot < SIDE && self.trait_idx[slot] != NO_TRAIT).then(|| self.trait_idx[slot] as usize)
    }

    /// Times `slot` acquired trait `idx` (onset weight history).
    pub fn history_of(&self, slot: usize, idx: usize) -> u8 {
        if slot < SIDE && idx < MAX_TRAITS {
            self.history[slot][idx]
        } else {
            0
        }
    }
}

/// The module's PCG32 stream; seeded from a copy of the combat stream on
/// first use (the combat stream is not advanced).
fn rng(s: &mut BattleState) -> &mut Pcg32 {
    if !s.affliction.seeded {
        let mut tmp = s.rng.combat;
        let hi = u64::from(tmp.next_u32());
        let lo = u64::from(tmp.next_u32());
        s.affliction.rng = Pcg32::new((hi << 32) | lo, 0x00AF_F11C);
        s.affliction.seeded = true;
    }
    &mut s.affliction.rng
}

fn unit(s: &mut BattleState) -> f64 {
    f64::from(rng(s).next_u32()) / 4_294_967_296.0
}

fn trait_def(c: &Content, idx: usize) -> Option<&TraitDef> {
    c.traits.values().nth(idx)
}

/// Index of a trait id in `Content::traits` order (what the state stores).
pub fn trait_index(c: &Content, id: &str) -> Option<usize> {
    c.traits.keys().position(|k| k == id)
}

// ----------------------------------------------------------------- onset ----

fn flag_bits(s: &BattleState, h: usize) -> u16 {
    if s.occupied(h) && s.has(h, flag::HERO) {
        s.flags[h] & (flag::AFFLICTED | flag::VIRTUOUS)
    } else {
        0
    }
}

/// Onset weight of trait `i` for hero history `hist`, `None` when the trait
/// cannot be drawn.
fn onset_weight(
    r: &AfflictionRules,
    t: &TraitDef,
    i: usize,
    virtue: bool,
    hist: u8,
) -> Option<f64> {
    if i >= MAX_TRAITS || t.virtue != virtue || t.behaviour.generated != Some(true) {
        return None;
    }
    let (base, step) = if virtue {
        (r.virtue_weight_base, r.virtue_weight_step)
    } else if t.id == r.low_weight_affliction.0 {
        (r.low_weight_affliction.1, r.affliction_weight_step)
    } else {
        (r.affliction_weight_base, r.affliction_weight_step)
    };
    let w = base + step * f32::from(hist);
    (w.is_finite() && w > 0.0).then_some(f64::from(w))
}

/// Candidate onset weights of hero `h` as `(trait index, weight)` pairs for
/// tests and the report (allocates; not used in the step path).
pub fn onset_weights(c: &Content, s: &BattleState, h: usize, virtue: bool) -> Vec<(usize, f64)> {
    c.traits
        .values()
        .enumerate()
        .filter_map(|(i, t)| {
            onset_weight(
                &c.rules.affliction,
                t,
                i,
                virtue,
                s.affliction.history_of(h, i),
            )
            .map(|w| (i, w))
        })
        .collect()
}

/// Gives hero `h` trait `idx`. With `apply` the trait's buffs enter the
/// hero's buff list for the whole battle and its max HP multiplier scales
/// max HP (current HP is capped), as the live state builder does for a
/// trait the hero already has; without it only the identity is recorded.
fn assign(c: &Content, s: &mut BattleState, h: usize, idx: usize, apply: bool) {
    s.affliction.trait_idx[h] = idx as u8;
    s.affliction.max_hp_before[h] = i16::MIN;
    if !apply {
        return;
    }
    let Some(def) = trait_def(c, idx) else {
        return;
    };
    if def.max_hp != 0.0 {
        let before = s.max_hp[h];
        s.affliction.max_hp_before[h] = before;
        let m = (f32::from(before) * (1.0 + def.max_hp)).round() as i16;
        s.max_hp[h] = m.max(1);
        s.hp[h] = s.hp[h].min(s.max_hp[h]);
    }
    for d in &def.deltas {
        sim::push_buff(
            s,
            h,
            BuffInst {
                stat: d.stat,
                amount: d.amount,
                rounds: PERMANENT,
                stress_above: d.stress_above.unwrap_or(i16::MIN),
            },
        );
    }
}

/// Removes the trait of hero `h` (a broken virtue or a dead hero): its
/// permanent buffs (one instance per delta) and its max HP change. The buff
/// removal matches by (stat, amount, threshold) among permanent buffs, so an
/// identical permanent buff from another source may be removed instead
/// (approximated, listed by [`report`]).
fn drop_trait(c: &Content, s: &mut BattleState, h: usize) {
    let idx = s.affliction.trait_idx[h];
    s.affliction.trait_idx[h] = NO_TRAIT;
    if idx == NO_TRAIT {
        return;
    }
    let Some(def) = trait_def(c, idx as usize) else {
        return;
    };
    for d in &def.deltas {
        let above = d.stress_above.unwrap_or(i16::MIN);
        for b in s.buffs[h].iter_mut() {
            if let Some(x) = b
                && x.rounds == PERMANENT
                && x.stat == d.stat
                && x.amount == d.amount
                && x.stress_above == above
            {
                *b = None;
                break;
            }
        }
    }
    let before = s.affliction.max_hp_before[h];
    if before != i16::MIN && s.occupied(h) {
        s.max_hp[h] = before;
        s.hp[h] = s.hp[h].min(s.max_hp[h]);
    }
    s.affliction.max_hp_before[h] = i16::MIN;
}

/// Picks and applies the trait of a hero that just became afflicted
/// (`virtue` false) or virtuous. Always one draw.
fn onset(c: &Content, s: &mut BattleState, h: usize, virtue: bool) {
    let x = unit(s);
    let r = &c.rules.affliction;
    let hist = s.affliction.history[h];
    let weight =
        |i: usize, t: &TraitDef| onset_weight(r, t, i, virtue, hist[i.min(MAX_TRAITS - 1)]);
    let total: f64 = c
        .traits
        .values()
        .enumerate()
        .filter_map(|(i, t)| weight(i, t))
        .sum();
    if total <= 0.0 {
        s.affliction.counters.unresolved_onsets =
            s.affliction.counters.unresolved_onsets.saturating_add(1);
        return;
    }
    let target = x * total;
    let (mut acc, mut chosen) = (0.0, None);
    for (i, t) in c.traits.values().enumerate() {
        if let Some(w) = weight(i, t) {
            acc += w;
            chosen = Some(i);
            if target < acc {
                break;
            }
        }
    }
    let Some(i) = chosen else {
        return;
    };
    s.affliction.history[h][i] = s.affliction.history[h][i].saturating_add(1);
    s.affliction.counters.onsets = s.affliction.counters.onsets.saturating_add(1);
    assign(c, s, h, i, true);
}

/// Brings the module in line with the flags `sim::add_stress` set: a hero
/// that became afflicted or virtuous gets a trait ([`onset`]); a hero that
/// lost the flag (broken virtue, death) loses it. The first call records the
/// flags of the starting state as already settled (a trait set before the
/// battle by the caller is not rolled again; see [`set_trait`]). Heroes that
/// reach 100 stress before the first call (a damage-over-time tick of the
/// very first unit) are treated as settled too: their trait is unknown and
/// counted.
pub fn sync(c: &Content, s: &mut BattleState) {
    if !c.rules.affliction.enabled {
        return;
    }
    if !s.affliction.initialised {
        s.affliction.initialised = true;
        for h in 0..SIDE {
            s.affliction.seen[h] = flag_bits(s, h);
        }
        return;
    }
    for h in 0..SIDE {
        let now = flag_bits(s, h);
        let was = s.affliction.seen[h];
        if now == was {
            continue;
        }
        if was != 0 {
            drop_trait(c, s, h);
        }
        s.affliction.seen[h] = now;
        if now != 0 {
            onset(c, s, h, now & flag::VIRTUOUS != 0);
        }
    }
}

// -------------------------------------------------------------- set-up API ----

/// Why [`set_trait`] refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetTraitError {
    /// Slot is not a hero slot (0-3) or holds no hero.
    NotAHero(usize),
    /// The trait id is not in the content.
    UnknownTrait(String),
    /// The trait index is past [`MAX_TRAITS`].
    TooManyTraits(String),
}

/// Records that hero `slot` already has trait `id` (from a save or a test):
/// sets the flag, the identity and, with `apply_effects`, the buffs and max
/// HP change. A live state builder that already applied the trait's buffs
/// passes `false` (nothing is applied twice). Call before the battle starts
/// or at any point; the first [`sync`] treats the flag as settled.
pub fn set_trait(
    c: &Content,
    s: &mut BattleState,
    slot: usize,
    id: &str,
    apply_effects: bool,
) -> Result<(), SetTraitError> {
    if slot >= SIDE || !s.occupied(slot) || !s.has(slot, flag::HERO) {
        return Err(SetTraitError::NotAHero(slot));
    }
    let idx = trait_index(c, id).ok_or_else(|| SetTraitError::UnknownTrait(id.to_owned()))?;
    if idx >= MAX_TRAITS {
        return Err(SetTraitError::TooManyTraits(id.to_owned()));
    }
    let virtue = trait_def(c, idx).is_some_and(|t| t.virtue);
    s.flags[slot] &= !(flag::AFFLICTED | flag::VIRTUOUS);
    s.flags[slot] |= if virtue {
        flag::VIRTUOUS
    } else {
        flag::AFFLICTED
    };
    s.affliction.seen[slot] = flag_bits(s, slot);
    assign(c, s, slot, idx, apply_effects);
    Ok(())
}

/// Sets how often hero `slot` acquired trait `id` before this battle (the
/// roster history that raises its onset weight). Returns false for an
/// unknown trait or slot (nothing is changed).
pub fn set_history(c: &Content, s: &mut BattleState, slot: usize, id: &str, count: u8) -> bool {
    match trait_index(c, id) {
        Some(i) if i < MAX_TRAITS && slot < SIDE => {
            s.affliction.history[slot][i] = count;
            true
        }
        _ => false,
    }
}

/// The final virtue chance of a resolve check [wiki Virtue page: 25 % base,
/// -5 % per level the hero is below the dungeon level, plus trinket and buff
/// bonuses, clamped to 1-95 %]. `None` when a level is unknown (never
/// defaulted).
pub fn virtue_chance(
    r: &SimRules,
    hero_level: Option<u8>,
    dungeon_level: Option<u8>,
    bonus: f32,
) -> Option<f32> {
    let gap = f32::from(dungeon_level?.saturating_sub(hero_level?));
    let (lo, hi) = r.virtue_chance_range;
    Some((r.virtue_chance - r.affliction.virtue_chance_per_level_gap * gap + bonus).clamp(lo, hi))
}

/// Applies the level gap to hero `slot` as a permanent `VirtueChance` buff,
/// which the resolve check already sums. Returns false (nothing applied)
/// when a level is unknown, true otherwise (also when the gap is 0). Not
/// wired to scenarios yet (hero level and dungeon bracket are item A7f).
pub fn apply_level_gap(
    c: &Content,
    s: &mut BattleState,
    slot: usize,
    hero_level: Option<u8>,
    dungeon_level: Option<u8>,
) -> bool {
    let (Some(h), Some(d)) = (hero_level, dungeon_level) else {
        return false;
    };
    let gap = d.saturating_sub(h);
    if gap > 0 {
        sim::push_buff(
            s,
            slot,
            BuffInst {
                stat: StatKind::VirtueChance,
                amount: -c.rules.affliction.virtue_chance_per_level_gap * f32::from(gap),
                rounds: PERMANENT,
                stress_above: i16::MIN,
            },
        );
    }
    true
}

// ------------------------------------------------------------- turn start ----

/// What the caller of [`before_turn`] does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnFlow {
    /// The hero (or monster) acts as usual.
    Proceed,
    /// The turn is over (an act-out used it, or the hero is gone): the
    /// caller must not ask for a decision and must not end the turn again.
    Done,
}

fn count(c: &mut u16) {
    *c = c.saturating_add(1);
}

/// The single hook of `sim::advance`, called right before a unit acts (after
/// its DoT tick, duration tick and stun check): runs [`sync`] and, for a
/// hero with a trait, the act-out roll. With the switch off it does nothing.
pub fn before_turn(c: &Content, s: &mut BattleState, slot: usize) -> TurnFlow {
    if !c.rules.affliction.enabled {
        return TurnFlow::Proceed;
    }
    sync(c, s);
    if slot >= SIDE || !s.has(slot, flag::HERO) || !s.active(slot) {
        return TurnFlow::Proceed;
    }
    let flagged = flag_bits(s, slot) != 0;
    let acted = if flagged {
        roll(c, s, slot)
    } else {
        Roll::Quiet
    };
    // Spacing bookkeeping: every hero turn updates "the previous hero turn".
    let did = matches!(acted, Roll::ActedOut | Roll::TurnUsed);
    let virtue = s.has(slot, flag::VIRTUOUS);
    if !virtue {
        s.affliction.acted_out[slot] = did;
        s.affliction.prev_turn_acted_out = did;
    }
    if virtue {
        // [unverified] design choice: a virtuous hero's turn counts as "not an
        // act-out" for the back-to-back rule, so the next afflicted hero may
        // act out (virtue rows have no spacing of their own). Covered by
        // `a_virtue_turn_resets_the_back_to_back_rule`.
        s.affliction.prev_turn_acted_out = false;
    }
    if matches!(acted, Roll::TurnUsed) || !s.active(slot) {
        sim::check_end(s);
        return TurnFlow::Done;
    }
    TurnFlow::Proceed
}

enum Roll {
    /// No act-out (nothing rolled, nothing chosen, or blocked).
    Quiet,
    /// An act-out happened; the hero still decides.
    ActedOut,
    /// An act-out used the turn (the turn has been ended).
    TurnUsed,
}

fn roll(c: &Content, s: &mut BattleState, slot: usize) -> Roll {
    let r = &c.rules.affliction;
    let Some(idx) = s.affliction.trait_of(slot) else {
        count(&mut s.affliction.counters.unknown_trait_turns);
        return Roll::Quiet;
    };
    let Some(def) = trait_def(c, idx) else {
        count(&mut s.affliction.counters.unknown_trait_turns);
        return Roll::Quiet;
    };
    let rows = &def.behaviour.act_outs;
    let class = c
        .heroes
        .get(s.class[slot] as usize)
        .map_or("", |h| h.id.as_str());
    let eligible = |a: &&ActOutDef| a.classes.is_empty() || a.classes.iter().any(|k| k == class);
    let total: f64 = rows.iter().filter(eligible).map(|a| a.weight).sum();
    if def.behaviour.table_problem.is_some() || total <= 0.0 {
        count(&mut s.affliction.counters.unusable_table_turns);
        return Roll::Quiet;
    }
    let target = unit(s) * total;
    let (mut acc, mut row) = (0.0, None);
    for a in rows.iter().filter(eligible) {
        acc += a.weight;
        row = Some(a);
        if target < acc {
            break;
        }
    }
    let Some(row) = row else {
        return Roll::Quiet;
    };
    if row.kind == ActOutKind::Nothing {
        return Roll::Quiet;
    }
    if !def.virtue
        && r.act_out_spacing
        && (s.affliction.acted_out[slot] || s.affliction.prev_turn_acted_out)
    {
        count(&mut s.affliction.counters.blocked_by_spacing);
        return Roll::Quiet;
    }
    count(&mut s.affliction.counters.act_outs);
    execute(c, s, slot, row.kind)
}

fn execute(c: &Content, s: &mut BattleState, slot: usize, kind: ActOutKind) -> Roll {
    let r = &c.rules.affliction;
    match kind {
        ActOutKind::Nothing => Roll::Quiet,
        ActOutKind::BarkStress { amount } => {
            for h in 0..SIDE {
                if (h != slot || r.bark_hits_self) && s.active(h) && s.has(h, flag::HERO) {
                    sim::add_stress(c, s, h, amount);
                }
            }
            Roll::ActedOut
        }
        ActOutKind::Move { steps } => {
            sim::shift(s, slot, i32::from(steps));
            Roll::ActedOut
        }
        ActOutKind::PassTurn => {
            if r.pass_act_out_costs_stress {
                sim::add_stress(c, s, slot, c.rules.passed_turn_stress);
            }
            sim::end_turn(c, s, slot);
            Roll::TurnUsed
        }
        ActOutKind::RandomSkill => {
            if random_skill(c, s, slot) {
                Roll::TurnUsed
            } else {
                count(&mut s.affliction.counters.no_legal_skill);
                Roll::ActedOut
            }
        }
        ActOutKind::HurtSelf => {
            let dmg = (f32::from(s.max_hp[slot]) * r.self_hurt_fraction).round() as i16;
            sim::apply_damage(c, s, slot, dmg.max(1), NO_SLOT as usize, KillCause::Hit);
            Roll::ActedOut
        }
        ActOutKind::MarkSelf => {
            s.mark[slot] = s.mark[slot].max(r.mark_self_rounds);
            Roll::ActedOut
        }
        ActOutKind::HealSelf { percent } => {
            let amount = (f32::from(s.max_hp[slot]) * percent / 100.0).round() as i16;
            sim::heal(s, slot, amount);
            Roll::ActedOut
        }
        ActOutKind::AttackAlly | ActOutKind::Unsupported => {
            count(&mut s.affliction.counters.unsupported_act_outs);
            Roll::ActedOut
        }
    }
}

/// Uses a random legal skill of hero `slot` through the same legality mask
/// and application as a player action (the turn ends). False when no skill
/// is legal.
fn random_skill(c: &Content, s: &mut BattleState, slot: usize) -> bool {
    s.actor = slot as u8;
    let m = action::mask(c, s) & 0xFFFF;
    let mut entries = [0u8; 4];
    let mut n = 0usize;
    for e in 0..4u8 {
        if (m >> (e * 4)) & 0xF != 0 {
            entries[n] = e;
            n += 1;
        }
    }
    if n == 0 {
        s.actor = NO_SLOT;
        return false;
    }
    let e = entries[rng(s).below(n as u32) as usize];
    let tm = (m >> (e * 4)) & 0xF;
    let k = rng(s).below(tm.count_ones());
    let mut left = k;
    let mut t = 0u8;
    for b in 0..4u8 {
        if tm & (1 << b) != 0 {
            if left == 0 {
                t = b;
                break;
            }
            left -= 1;
        }
    }
    let ok = action::apply(c, s, e * 4 + t).is_ok();
    s.actor = NO_SLOT;
    ok
}

// ----------------------------------------------------------------- report ----

/// Fidelity report of the module for a content (the scenario-independent
/// part; `docs/design/dd-sim.md` section 11 has the ledger rows).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AfflictionReport {
    /// Approximations in effect.
    pub approximated: Vec<String>,
    /// Things not simulated.
    pub unsupported: Vec<String>,
}

/// What the module models and does not, for the loaded traits.
pub fn report(c: &Content) -> AfflictionReport {
    let mut rep = AfflictionReport::default();
    if !c.rules.affliction.enabled {
        rep.unsupported
            .push("affliction act-outs and onset (switch off: flags and buffs only)".into());
        return rep;
    }
    rep.approximated.extend(
        [
            "onset weights: base 4, +2 per acquisition linear (diminishing returns not modelled), Refracted base 3 [wiki; ids unverified]; generate_chance_modifier of the data not applied",
            "act-out roll: weights normalised by their sum; blocked roll = normal turn; spacing counted in hero turns [unverified]",
            "virtue pick: weights 4, +1 per acquisition [wiki-2nd, conflicting: research doc line 12 vs 14 guess]; exact distribution not stated",
            "an affliction never ends inside a fight; a virtue ends at 200 stress [wiki]",
            "hurt self: 10 % of max HP [wiki], not the data's number",
            "heroes already flagged at spawn have an unknown trait unless set_trait is called",
            "a broken virtue or dead hero removes one identical permanent buff per trait delta, which may be another source's buff [approximated]",
            "class- and DLC-gated afflictions (Rapturous is Flagellant-only, Refracted needs the Farmstead DLC) are NOT gated at onset [approximated]",
            "level gap as the source of the onset chance: effectiveDifficultyAfflictionOnsetModifiers may be the game's source of the level gap [unverified]",
        ]
        .map(String::from),
    );
    for (i, t) in c.traits.values().enumerate() {
        if i >= MAX_TRAITS {
            rep.unsupported.push(format!(
                "trait {}: past the {MAX_TRAITS}-trait history cap",
                t.id
            ));
        }
        if let Some(p) = &t.behaviour.table_problem {
            rep.unsupported.push(format!("trait {}: {p}", t.id));
        }
        for a in &t.behaviour.act_outs {
            if let Some(ev @ (IdEvidence::Recalled | IdEvidence::Fixture)) = id_evidence(&a.id) {
                let tag = match ev {
                    IdEvidence::Recalled => "recalled",
                    IdEvidence::Fixture => "fixture",
                };
                rep.approximated
                    .push(format!("trait {}: act-out {} [{tag} id]", t.id, a.id));
            }
            match a.kind {
                ActOutKind::Unsupported => rep.unsupported.push(format!(
                    "trait {}: act-out {} (id not understood or data unusable)",
                    t.id, a.id
                )),
                ActOutKind::AttackAlly => rep.unsupported.push(format!(
                    "trait {}: act-out {} (attack on an ally, class-specific damage; data lead: hero.affliction_combat_skill_id in crates/dd-data/src/hero.rs [unverified])",
                    t.id, a.id
                )),
                _ => {}
            }
        }
        if !t.behaviour.reactions.is_empty() {
            rep.unsupported.push(format!(
                "trait {}: {} reaction act-outs (refusals) not simulated",
                t.id,
                t.behaviour.reactions.len()
            ));
        }
        if !t.unmodelled.is_empty() {
            rep.unsupported.push(format!(
                "trait {}: buffs not modelled: {}",
                t.id,
                t.unmodelled.join(", ")
            ));
        }
    }
    rep
}
