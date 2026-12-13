//! Combat item use (D-071, D-077, `docs/design/hud-scoring.md` 5a, fidelity
//! ledger in `docs/design/dd-sim.md` 11).
//!
//! An item use is a first-class action of the fixed action space: index
//! `ITEM_BASE + k` uses item kind `k` (an index into [`Content::items`])
//! from the first inventory slot that holds it (HUD slot `slot + 1`; the
//! `dd_core` action carries the slot so the click target is part of its
//! identity, and the hero it is used on when the item needs one). The
//! inventory has 16 slots and a stack holds at most 8 torches, so one kind
//! usually sits in several slots: the action is per kind, not per slot, and
//! equal stacks never split a percent. At most [`MAX_ITEM_KINDS`] kinds
//! (the u32 legality mask leaves room for 10; 8 are used so the action
//! layout stays 30 wide).
//!
//! **Where the rules come from.** Only items whose effect is known are
//! modelled; every other inventory entry is excluded and reported
//! (`ItemReport::omitted`), never approximated silently (hud-scoring 5a,
//! dd-sim 1):
//! - the **torch** is the one item with no effect record in the game data
//!   (the light gain is hard-coded in the game): its +25 light is the wiki
//!   figure recorded in `docs/research/rules-coverage.md` (W-Torch), an
//!   approximation reported as such ([`TORCH_ITEM_LIGHT`]);
//! - **supplies** (bandage, antivenom, medicinal herbs, holy water, dog
//!   treats, ...) are `effect:` records of `effects/*.effects.darkest` named
//!   after the item id and flagged `.item` (measured on the install,
//!   2026-12-13, format only). They are compiled by `Content` from the
//!   loaded data ([`Content::items`]) and applied with the same operation
//!   kinds as skill effects, no number is written in this crate. An item
//!   whose effect record has a field the compiler does not understand
//!   (`clear`, `sequential_use_effects`, a chance below 100%, ...) is not in
//!   the catalog: it is excluded and the reason is listed
//!   (`Content::report.item_exclusions`).
//!
//! Everything else about items in combat is **[unverified]** and stated as
//! such where it matters:
//! - an item use does **not** end the hero's turn (`SimRules::item_ends_turn`,
//!   default `false`; user-stated 2026-12-13, not yet measured): the same
//!   hero acts again after it, in the same turn, with the new state
//!   already in effect. Item uses are bounded by the stack counts. With
//!   `true` the item replaces the action;
//! - **targets.** A supply effect with `.target "target"` is used on one
//!   hero: the action then carries that hero's rank (a second click on the
//!   hero after the inventory slot). The action space has one action per
//!   kind, so the sim picks the hero (largest modelled benefit, ties go to
//!   the frontmost): a policy of the sim, not a game rule, reported as
//!   approximated; the game lets the player choose. `.target "performer"`
//!   means the acting hero and needs no second click [reading unverified];
//! - an item is legal only when it changes something the sim models (a
//!   bleed to cure, a debuff to clear, a buff not already active, a torch
//!   level below the maximum); an identical buff is refreshed to the new
//!   duration, never stacked, and is not legal while it has at least as
//!   many rounds left [unverified]. `clear_debuff` removes the timed stat changes that hurt
//!   the unit, never the battle-long ones (diseases, quirks, trinkets), and
//!   is a [`crate::SimRules`] switch (`clear_debuff_timed`);
//! - the item inventory sits in numbered slots and the save's slot key is
//!   the grid position of the stack (the HUD mapping relies on it);
//! - district overrides: Crimson Court has `district_<item>_override`
//!   effects; they are not modelled, the base effect is used and the
//!   catalog says so.
//!
//! The torch goes through the light model: the torch level `s.torch`
//! changes, and the light bands of `rules.json` `darkness.range_table`
//! (`sim::light`) change monster accuracy/damage/crit, hero crit/dodge and
//! stress received from the next action on. With an unknown torch level the
//! item has no modelled effect (rule 3: the level is never guessed), so it
//! is not legal.

use crate::content::{BuffDelta, Content, NONE16, Op, StatKind};
use crate::sim;
use crate::state::{
    BattleState, BuffInst, Dot, MAX_DOTS, NO_SLOT, PERMANENT, SIDE, TORCH_MAX, TORCH_UNKNOWN, flag,
};

/// Inventory slots of the game's grid (8 x 2).
pub const MAX_ITEM_SLOTS: usize = 16;
/// Item kinds the action space can address (action bits
/// `ITEM_BASE..ITEM_BASE + MAX_ITEM_KINDS`). The `u32` mask holds
/// `32 - 22 = 10` at most; 8 keeps the 30-wide layout of D-071 (the model
/// output and encoder sizes do not change). Kinds beyond it are excluded
/// and reported by `Content`.
pub const MAX_ITEM_KINDS: usize = 8;
/// "No item" marker in [`ItemStack::def`].
pub const NO_ITEM: u8 = u8::MAX;
/// Internal id of the torch item.
pub const TORCH_ID: &str = "torch";
/// Light a torch item adds [wiki W-Torch via `docs/research/rules-coverage.md`;
/// no torch effect record exists in the game data, so the figure is an
/// approximation of a hard-coded game rule].
pub const TORCH_ITEM_LIGHT: u8 = 25;

/// Who an item is used on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemTarget {
    /// The party / the light: no hero to choose (torch).
    None,
    /// One hero chosen by the user (`.target "target"`): the action carries
    /// the hero's rank and the click flow has a second step.
    Hero,
    /// The acting hero (`.target "performer"`).
    User,
}

/// A modelled item kind (an entry of [`Content::items`]).
#[derive(Debug, Clone, PartialEq)]
pub struct ItemDef {
    /// Internal game item id.
    pub id: String,
    /// Index into `Content::effects` of the effect it applies, or
    /// [`NONE16`] for the torch (hard-coded light gain).
    pub effect: u16,
    /// Who it is used on.
    pub target: ItemTarget,
    /// True when the item has buff operations and every one of them is a
    /// buff-library entry (`buff_ids`), none an effect stat key. Only then
    /// does a save that carries the item's buff show it with the library's
    /// stat type, sub-type and amount, so "is it already active" can be
    /// read from the save (see [`StateKnowledge::library_buff_stats`]).
    pub buffs_from_library: bool,
    /// Modelling choices that apply whenever this item is usable.
    pub approximated: Vec<String>,
}

impl ItemDef {
    /// The torch entry (kind 0 of every catalog).
    pub fn torch() -> ItemDef {
        ItemDef {
            id: TORCH_ID.into(),
            effect: NONE16,
            target: ItemTarget::None,
            buffs_from_library: false,
            approximated: vec![format!(
                "torch item: +{TORCH_ITEM_LIGHT} light [wiki W-Torch; the game data has no torch effect record, the gain is hard-coded in the game]"
            )],
        }
    }

    /// True for the torch.
    pub fn is_torch(&self) -> bool {
        self.effect == NONE16
    }
}

/// One inventory slot of the state (slot `i` = the game's grid slot `i`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemStack {
    /// Index into [`Content::items`], or [`NO_ITEM`].
    pub def: u8,
    /// Items left in the stack.
    pub count: u8,
}

impl ItemStack {
    /// An empty slot.
    pub const EMPTY: ItemStack = ItemStack {
        def: NO_ITEM,
        count: 0,
    };

    /// True if the slot holds usable items.
    pub fn is_some(self) -> bool {
        self.def != NO_ITEM && self.count > 0
    }
}

impl Default for ItemStack {
    fn default() -> Self {
        ItemStack::EMPTY
    }
}

/// One inventory stack as read from the save.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InventoryEntry {
    /// 0-based inventory slot (the save's slot key).
    pub slot: u32,
    /// Internal item id.
    pub id: String,
    /// Stack size.
    pub count: u32,
}

/// Supplies that are used outside combat (obstacles, doors, camp), so
/// leaving them out of the combat action space says nothing worth a HUD
/// note: the shovel and the key from the provisioning rows of
/// `docs/research/rules-coverage.md` / `docs/design/planner.md`, firewood
/// (camp fuel; not cited in the repo, only decides whether a note shows).
pub const NON_COMBAT_SUPPLIES: &[&str] = &["shovel", "skeleton_key", "firewood"];

/// What [`install`] did not model.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemReport {
    /// Entries excluded from the action space, with the reason (full
    /// detail, for the log). Not an approximation: the excluded item simply
    /// is not an action.
    pub omitted: Vec<String>,
    /// True if an excluded entry could have been a combat item (anything
    /// but [`NON_COMBAT_SUPPLIES`]) and was left out because its rule is not
    /// known; the HUD note is shown only then. (A supply left out because
    /// hero state is unread has [`ItemReport::state_unread_excluded`].)
    pub combat_item_excluded: bool,
    /// Modelling choices that apply when at least one item is usable.
    pub approximated: Vec<String>,
    /// True if a supply was excluded because its legality depends on hero
    /// state the caller does not know (see [`StateKnowledge`]); the HUD
    /// says so with its own note.
    pub state_unread_excluded: bool,
}

/// Which hero state the caller actually knows. A supply is legal only when
/// it changes something (a bleed to cure, a debuff to clear, a buff not
/// already active); with that state unread the legality is unknown, so the
/// item is excluded and reported, not offered on a guess (rule 3). The
/// simulator itself knows everything ([`StateKnowledge::ALL`]); the live
/// state builder fills in only what the save reading can show (partly true,
/// [`StateKnowledge::NONE`] when nothing).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateKnowledge {
    /// Bleed and blight stacks of every hero are known.
    pub dots: bool,
    /// Every stat buff and debuff of every hero is known (what an effect
    /// stat-key buff and `clear_debuff` need).
    pub buffs: bool,
    /// Bit set ([`StatKind::bit`]) of the stats whose active buffs on every
    /// hero are known for the items whose buffs are buff-library entries
    /// ([`ItemDef::buffs_from_library`]): such an item needs only the stats
    /// it buffs, not every buff. Ignored when [`StateKnowledge::buffs`] is
    /// set.
    pub library_buff_stats: u32,
}

impl StateKnowledge {
    /// Everything known (simulation, tests).
    pub const ALL: StateKnowledge = StateKnowledge {
        dots: true,
        buffs: true,
        library_buff_stats: u32::MAX,
    };
    /// Nothing known (a caller that reads no hero effects).
    pub const NONE: StateKnowledge = StateKnowledge {
        dots: false,
        buffs: false,
        library_buff_stats: 0,
    };

    /// What the legality of `def` needs and the caller does not know (the
    /// words for the exclusion line), or `None` when everything it reads
    /// is known.
    fn missing_for(&self, c: &Content, def: &ItemDef) -> Option<&'static str> {
        if def.is_torch() {
            return None;
        }
        let e = &c.effects[def.effect as usize];
        let ops = &e.ops[..e.n_ops as usize];
        if !self.dots
            && ops
                .iter()
                .any(|o| matches!(o, Op::CureBleed | Op::CureBlight | Op::Cure))
        {
            return Some("the hero's bleed/blight");
        }
        if self.buffs {
            return None;
        }
        // `clear_debuff` reads every timed debuff; an effect stat-key buff
        // is not stored in a form the save is known to show.
        let needs_buffs = ops.iter().any(|o| match o {
            Op::ClearDebuff => true,
            Op::Buff { delta, .. } => {
                !(def.buffs_from_library && self.library_buff_stats & delta.stat.bit() != 0)
            }
            _ => false,
        });
        needs_buffs.then_some("the hero's buffs")
    }
}

/// Puts the modelled items of `entries` into the state's inventory (all
/// slots are cleared first). Unmodelled entries are excluded and listed.
pub fn install(c: &Content, s: &mut BattleState, entries: &[InventoryEntry]) -> ItemReport {
    install_with(c, s, entries, StateKnowledge::ALL)
}

/// [`install`] for a caller that may not know the heroes' dots and buffs: a
/// supply whose legality reads state the caller does not know is excluded
/// and listed with the reason ([`ItemReport::state_unread_excluded`]).
pub fn install_with(
    c: &Content,
    s: &mut BattleState,
    entries: &[InventoryEntry],
    known: StateKnowledge,
) -> ItemReport {
    s.items = [ItemStack::EMPTY; MAX_ITEM_SLOTS];
    let mut rep = ItemReport::default();
    for e in entries {
        if e.count == 0 {
            continue;
        }
        let Some(def) = c.items.iter().position(|d| d.id == e.id) else {
            rep.combat_item_excluded |= !NON_COMBAT_SUPPLIES.contains(&e.id.as_str());
            let why = c.report.item_exclusions.get(&e.id).map_or(
                "no supply effect record flagged .item in the loaded data (rule not verified)",
                String::as_str,
            );
            rep.omitted.push(format!(
                "item {} x{} (slot {}): {why}, excluded",
                e.id,
                e.count,
                e.slot.saturating_add(1)
            ));
            continue;
        };
        if let Some(what) = known.missing_for(c, &c.items[def]) {
            rep.state_unread_excluded = true;
            rep.omitted.push(format!(
                "item {} x{} (slot {}): whether it changes anything depends on {what}, which the save reading does not provide, excluded",
                e.id,
                e.count,
                e.slot.saturating_add(1)
            ));
            continue;
        }
        let Some(slot) = usize::try_from(e.slot).ok().filter(|&i| i < MAX_ITEM_SLOTS) else {
            rep.omitted.push(format!(
                "item {} x{} (slot {}): beyond the {MAX_ITEM_SLOTS} inventory slots, excluded",
                e.id,
                e.count,
                e.slot.saturating_add(1)
            ));
            continue;
        };
        if s.items[slot].is_some() {
            rep.combat_item_excluded = true;
            rep.omitted.push(format!(
                "item {} x{} (slot {}): slot listed twice, excluded",
                e.id,
                e.count,
                e.slot.saturating_add(1)
            ));
            continue;
        }
        // A stack the state cannot hold is excluded, not clamped: a clamped
        // count would be a made-up number (rule 3).
        let Ok(count) = u8::try_from(e.count) else {
            rep.combat_item_excluded = true;
            rep.omitted.push(format!(
                "item {} (slot {}): stack of {} exceeds {}, excluded",
                e.id,
                e.slot.saturating_add(1),
                e.count,
                u8::MAX
            ));
            continue;
        };
        s.items[slot] = ItemStack {
            def: def as u8,
            count,
        };
    }
    if s.items.iter().any(|i| i.is_some()) {
        rep.approximated.push(if c.rules.item_ends_turn {
            "item use ends the hero's turn (SimRules::item_ends_turn on; turn cost not measured) [unverified]"
                .into()
        } else {
            "item use does not end the hero's turn, the hero acts again (SimRules::item_ends_turn off; user-stated 2026-12-13, not measured) [unverified]"
                .into()
        });
        rep.approximated.push(
            "inventory slot = the save's slot key (grid position not confirmed) [unverified]"
                .into(),
        );
        let mut hero_target = false;
        for kind in 0..c.items.len() {
            if !s
                .items
                .iter()
                .any(|i| i.is_some() && i.def as usize == kind)
            {
                continue;
            }
            let def = &c.items[kind];
            hero_target |= def.target == ItemTarget::Hero;
            for n in &def.approximated {
                if !rep.approximated.contains(n) {
                    rep.approximated.push(n.clone());
                }
            }
        }
        if hero_target {
            rep.approximated.push(
                "item target: the sim picks the hero with the largest modelled benefit (ties: frontmost); the game lets the player choose (a policy of the sim, not a game rule) [unverified]"
                    .into(),
            );
        }
    }
    rep
}

/// True if `h` is a hero that can be the target of an item.
fn hero_can_receive(s: &BattleState, h: usize) -> bool {
    h < SIDE && s.active(h) && s.has(h, flag::HERO)
}

/// Remaining damage of a DoT array.
fn dot_remaining(dots: &[Dot; MAX_DOTS]) -> f32 {
    dots.iter()
        .filter(|d| d.rounds > 0)
        .map(|d| f32::from(d.amount.max(0)) * f32::from(d.rounds))
        .sum()
}

/// True if a stat change hurts its owner (a debuff). Polarity by stat: more
/// stress received or more crit received is bad, a lower value of every
/// other stat is bad [unverified reading; the buff library has no flag the
/// sim reads].
pub fn harmful(stat: StatKind, amount: f32) -> bool {
    match stat {
        StatKind::StressMult | StatKind::CritReceived => amount > 0.0,
        _ => amount < 0.0,
    }
}

/// Timed buffs of `h` that `clear_debuff` removes.
fn clearable(b: &BuffInst) -> bool {
    b.rounds != PERMANENT && harmful(b.stat, b.amount)
}

/// Removes the timed harmful stat changes of `slot` (`clear_debuff`).
pub fn clear_debuffs(s: &mut BattleState, slot: usize) {
    for b in s.buffs[slot].iter_mut() {
        if b.as_ref().is_some_and(clearable) {
            *b = None;
        }
    }
}

/// Removes every bleed stack of `slot` (`cure_bleed`).
pub fn cure_bleed(s: &mut BattleState, slot: usize) {
    s.bleed[slot] = [Dot::default(); MAX_DOTS];
}

/// Removes every blight stack of `slot` (`cure_poison`).
pub fn cure_blight(s: &mut BattleState, slot: usize) {
    s.blight[slot] = [Dot::default(); MAX_DOTS];
}

/// Index of the buff of `h` that is the same stat change as `delta`.
fn matching_buff(s: &BattleState, h: usize, delta: &BuffDelta) -> Option<usize> {
    let stress_above = delta.stress_above.unwrap_or(i16::MIN);
    s.buffs[h].iter().position(|b| {
        b.is_some_and(|b| {
            b.stat == delta.stat
                && (b.amount - delta.amount).abs() < 1e-6
                && b.stress_above == stress_above
        })
    })
}

/// Applies a buff of an item: the same stat change already on the hero is
/// refreshed to the new duration (never longer than a battle-long one),
/// not stacked [unverified: the game's stacking rule for items is not
/// sourced]; otherwise it is added.
fn refresh_or_push(s: &mut BattleState, h: usize, delta: &BuffDelta, rounds: u8) {
    match matching_buff(s, h, delta) {
        Some(i) => {
            if let Some(b) = s.buffs[h][i].as_mut() {
                b.rounds = b.rounds.max(rounds);
            }
        }
        None => sim::push_buff(
            s,
            h,
            BuffInst {
                stat: delta.stat,
                amount: delta.amount,
                rounds,
                stress_above: delta.stress_above.unwrap_or(i16::MIN),
            },
        ),
    }
}

/// Modelled benefit of using supply effect `effect` on hero `h`, in
/// fractions of the hero's max HP for cures and a small constant per
/// favourable stat change or removed debuff. `0.0` means the use changes
/// nothing the sim models (the action is then not legal).
fn supply_value(c: &Content, s: &BattleState, effect: u16, h: usize) -> f32 {
    let e = &c.effects[effect as usize];
    let max_hp = f32::from(s.max_hp[h].max(1));
    let mut v = 0.0;
    for op in &e.ops[..e.n_ops as usize] {
        match *op {
            Op::CureBleed => v += dot_remaining(&s.bleed[h]) / max_hp,
            Op::CureBlight => v += dot_remaining(&s.blight[h]) / max_hp,
            Op::Cure => v += (dot_remaining(&s.bleed[h]) + dot_remaining(&s.blight[h])) / max_hp,
            Op::ClearDebuff => {
                let n = s.buffs[h].iter().flatten().filter(|b| clearable(b)).count();
                v += 0.05 * n as f32;
            }
            Op::Buff { delta, rounds } => {
                // Already active with as many rounds left: nothing to gain.
                // With fewer left, a use refreshes it ([`refresh_or_push`]).
                let active = matching_buff(s, h, &delta)
                    .is_some_and(|i| s.buffs[h][i].is_some_and(|b| b.rounds >= rounds));
                if !harmful(delta.stat, delta.amount) && delta.amount != 0.0 && !active {
                    v += 0.05;
                }
            }
            _ => {}
        }
    }
    v
}

/// Where and on whom item kind `kind` would be used now: the stack slot and
/// the hero slot (`None` for the torch). `None` when nothing is modelled to
/// change, the kind is out of range or no stack of it is left.
fn plan(c: &Content, s: &BattleState, kind: u8) -> Option<(usize, Option<usize>)> {
    let def = c.items.get(kind as usize)?;
    let slot = (0..MAX_ITEM_SLOTS).find(|&i| s.items[i].is_some() && s.items[i].def == kind)?;
    if def.is_torch() {
        return (s.torch != TORCH_UNKNOWN && s.torch < TORCH_MAX).then_some((slot, None));
    }
    let hero = match def.target {
        ItemTarget::None => return None,
        ItemTarget::User => {
            let a = s.actor as usize;
            (s.actor != NO_SLOT
                && hero_can_receive(s, a)
                && supply_value(c, s, def.effect, a) > 0.0)
                .then_some(a)?
        }
        ItemTarget::Hero => {
            let mut best: Option<(usize, f32)> = None;
            for rank in 1..=SIDE as u8 {
                let h = s.at_rank(0, rank);
                if h == NO_SLOT || !hero_can_receive(s, h as usize) {
                    continue;
                }
                let v = supply_value(c, s, def.effect, h as usize);
                if v > 0.0 && best.is_none_or(|(_, b)| v > b) {
                    best = Some((h as usize, v));
                }
            }
            best?.0
        }
    };
    Some((slot, Some(hero)))
}

/// The first inventory slot that holds item kind `kind` and whose use
/// changes something (the slot the HUD points at).
pub fn first_slot(c: &Content, s: &BattleState, kind: u8) -> Option<usize> {
    plan(c, s, kind).map(|p| p.0)
}

/// The hero slot item kind `kind` would be used on now, for kinds that need
/// a target step (`ItemTarget::Hero`); `None` for the torch and for the
/// acting-hero kind (no second click) or when the item is not usable.
pub fn target_slot(c: &Content, s: &BattleState, kind: u8) -> Option<usize> {
    let def = c.items.get(kind as usize)?;
    if def.target != ItemTarget::Hero {
        return None;
    }
    plan(c, s, kind)?.1
}

/// Legal item actions as bits of the whole action space (`item_base` +
/// kind): one per kind that has a useful stack.
pub fn mask_bits(c: &Content, s: &BattleState, item_base: u8) -> u32 {
    let mut m = 0u32;
    for kind in 0..c.items.len().min(MAX_ITEM_KINDS) {
        if plan(c, s, kind as u8).is_some() {
            m |= 1 << (u32::from(item_base) + kind as u32);
        }
    }
    m
}

/// Uses one item of kind `kind` from its first useful stack (no legality
/// check: callers use the mask). Consumes it and applies its effect.
pub fn use_item(c: &Content, s: &mut BattleState, kind: u8) {
    let Some((slot, hero)) = plan(c, s, kind) else {
        return;
    };
    let st = s.items[slot];
    let def = &c.items[kind as usize];
    match hero {
        None => {
            if s.torch != TORCH_UNKNOWN {
                s.torch = s.torch.saturating_add(TORCH_ITEM_LIGHT).min(TORCH_MAX);
            }
        }
        Some(h) => {
            let e = &c.effects[def.effect as usize];
            for op in &e.ops[..e.n_ops as usize] {
                match *op {
                    Op::CureBleed => cure_bleed(s, h),
                    Op::CureBlight => cure_blight(s, h),
                    Op::Cure => {
                        cure_bleed(s, h);
                        cure_blight(s, h);
                    }
                    Op::ClearDebuff => clear_debuffs(s, h),
                    Op::Buff { delta, rounds } => refresh_or_push(s, h, &delta, rounds),
                    _ => {}
                }
            }
        }
    }
    let left = st.count - 1;
    s.items[slot] = if left == 0 {
        ItemStack::EMPTY
    } else {
        ItemStack {
            def: st.def,
            count: left,
        }
    };
}

/// Items consumed between two states of one battle (start minus end).
pub fn consumed(start: &BattleState, end: &BattleState) -> u32 {
    (0..MAX_ITEM_SLOTS)
        .map(|i| {
            let a = if start.items[i].is_some() {
                u32::from(start.items[i].count)
            } else {
                0
            };
            let b = if end.items[i].def == start.items[i].def {
                u32::from(end.items[i].count)
            } else {
                0
            };
            a.saturating_sub(b)
        })
        .sum()
}

/// The id of item kind `kind` (`""` if out of range).
pub fn id_of_kind(c: &Content, kind: u8) -> &str {
    c.items.get(kind as usize).map_or("", |d| d.id.as_str())
}

/// How much better the light bands get if the torch (kind `kind`) is used
/// now: the sum of the band columns that favour the party (monster accuracy,
/// damage and crit down; hero crit and dodge up; stress received down), as
/// the difference between the band of the torch level after the item and
/// the band now. Units are the band file's (see `rules::LightBand`,
/// unverified); `0.0` for any other kind, when the torch is unknown, the
/// slot is empty or the data has no band. Closed form, used by the rule
/// Brain and the feature encoder.
pub fn light_gain(c: &Content, s: &BattleState, kind: u8) -> f32 {
    if first_slot(c, s, kind).is_none() || !c.items[kind as usize].is_torch() {
        return 0.0;
    }
    let after = s.torch.saturating_add(TORCH_ITEM_LIGHT).min(TORCH_MAX);
    let (Some(b0), Some(b1)) = (c.rules.light_band(s.torch), c.rules.light_band(after)) else {
        return 0.0;
    };
    (b0.monster_acc - b1.monster_acc)
        + (b0.monster_dmg - b1.monster_dmg)
        + (b0.monster_crit - b1.monster_crit)
        + (b1.hero_crit - b0.hero_crit)
        + (b1.hero_dodge - b0.hero_dodge)
        + (b0.hero_stress - b1.hero_stress)
}

/// A scalar worth of using item kind `kind` now, for the rule Brain and the
/// feature encoder (a heuristic of the Brain, not a game rule; rollouts
/// evaluate the real effect): the torch's [`light_gain`]; for a supply a
/// quarter of its modelled benefit on the target hero (a cure is a share of
/// max HP), capped at 0.1 so that it scores like a torch gain. `0.0` when
/// the item is not usable.
pub fn gain(c: &Content, s: &BattleState, kind: u8) -> f32 {
    let Some(def) = c.items.get(kind as usize) else {
        return 0.0;
    };
    if def.is_torch() {
        return light_gain(c, s, kind);
    }
    match plan(c, s, kind) {
        Some((_, Some(h))) => (0.25 * supply_value(c, s, def.effect, h)).min(0.1),
        _ => 0.0,
    }
}
