//! Combat item use (D-071, `docs/design/hud-scoring.md` 5a, fidelity ledger
//! in `docs/design/dd-sim.md` 11).
//!
//! An item use is a first-class action of the fixed action space: index
//! `ITEM_BASE + k` uses item kind `k` (an index into [`VERIFIED`]) from the
//! first inventory slot that holds it (HUD slot `slot + 1`; the `dd_core`
//! action carries the slot so the click target is part of its identity).
//! The inventory has 16 slots and a stack holds at most 8 torches, so one
//! kind usually sits in several slots: the action is per kind, not per
//! slot, and equal stacks never split a percent. Only items whose
//! **effect** is confirmed by a
//! source the repo cites are modelled ([`VERIFIED`]); every other inventory
//! entry is excluded and reported (`ItemReport::omitted`), never
//! approximated silently (hud-scoring 5a, dd-sim 1).
//!
//! What is confirmed today: the torch item raises the light meter by 25
//! (wiki.gg Torch page, as recorded in `docs/research/rules-coverage.md`,
//! row "Torch item"). Everything else about items in combat is
//! **[unverified]** and stated as such where it matters:
//! - an item use does **not** end the hero's turn (`SimRules::item_ends_turn`,
//!   default `false`; user-stated 2026-12-13, not yet measured): the same
//!   hero acts again after it, in the same turn, with the new light level
//!   already in effect. Item uses are bounded by the stack counts. With
//!   `true` the item replaces the action;
//! - the item inventory sits in numbered slots and the save's slot key is
//!   the grid position of the stack (the HUD mapping relies on it).
//!
//! The effect goes through the light model: the torch level `s.torch`
//! changes, and the light bands of `rules.json` `darkness.range_table`
//! (`sim::light`) change monster accuracy/damage/crit, hero crit/dodge and
//! stress received from the next action on. With an unknown torch level the
//! item has no modelled effect (rule 3: the level is never guessed), so it
//! is not legal.

use crate::rules::SimRules;
use crate::state::{BattleState, TORCH_MAX, TORCH_UNKNOWN};

/// Inventory slots of the game's grid (8 x 2).
pub const MAX_ITEM_SLOTS: usize = 16;
/// Item kinds the action space can address (action bits
/// `ITEM_BASE..ITEM_BASE + MAX_ITEM_KINDS`); [`VERIFIED`] must not grow
/// past it (checked at compile time). Fixed so that adding a verified item
/// does not change the action layout again.
pub const MAX_ITEM_KINDS: usize = 8;
/// "No item" marker in [`ItemStack::def`].
pub const NO_ITEM: u8 = u8::MAX;

/// What a modelled item does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemEffect {
    /// Raises the torch level by this many points (capped at the maximum).
    TorchIncrease(u8),
}

/// A modelled item and where its rule comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemRule {
    /// Internal game item id.
    pub id: &'static str,
    /// The confirmed effect.
    pub effect: ItemEffect,
    /// Source of the rule (docs paragraph, not copied text).
    pub source: &'static str,
}

/// The items whose effect is confirmed. Everything else is excluded.
pub const VERIFIED: &[ItemRule] = &[ItemRule {
    id: "torch",
    effect: ItemEffect::TorchIncrease(25),
    source: "wiki.gg Torch page via docs/research/rules-coverage.md (W-Torch): torch item +25 light",
}];

const _: () = assert!(VERIFIED.len() <= MAX_ITEM_KINDS);

/// The rule of an item id, if modelled.
pub fn rule_of(id: &str) -> Option<(u8, &'static ItemRule)> {
    VERIFIED
        .iter()
        .position(|r| r.id == id)
        .map(|i| (i as u8, &VERIFIED[i]))
}

/// One inventory slot of the state (slot `i` = the game's grid slot `i`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemStack {
    /// Index into [`VERIFIED`], or [`NO_ITEM`].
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
    /// but [`NON_COMBAT_SUPPLIES`]); the HUD note is shown only then.
    pub combat_item_excluded: bool,
    /// Modelling choices that apply when at least one item is usable.
    pub approximated: Vec<String>,
}

/// Puts the modelled items of `entries` into the state's inventory (all
/// slots are cleared first). Unmodelled entries are excluded and listed.
pub fn install(s: &mut BattleState, entries: &[InventoryEntry], rules: &SimRules) -> ItemReport {
    s.items = [ItemStack::EMPTY; MAX_ITEM_SLOTS];
    let mut rep = ItemReport::default();
    for e in entries {
        if e.count == 0 {
            continue;
        }
        let Some((def, _)) = rule_of(&e.id) else {
            rep.combat_item_excluded |= !NON_COMBAT_SUPPLIES.contains(&e.id.as_str());
            rep.omitted.push(format!(
                "item {} x{} (slot {}): rule not verified, excluded",
                e.id,
                e.count,
                e.slot.saturating_add(1)
            ));
            continue;
        };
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
        s.items[slot] = ItemStack { def, count };
    }
    if s.items.iter().any(|i| i.is_some()) {
        rep.approximated.push(if rules.item_ends_turn {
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
    }
    rep
}

/// True if using the stack in `slot` changes anything the sim models.
fn useful(s: &BattleState, slot: usize) -> bool {
    let st = s.items[slot];
    if !st.is_some() {
        return false;
    }
    match VERIFIED[st.def as usize].effect {
        ItemEffect::TorchIncrease(_) => s.torch != TORCH_UNKNOWN && s.torch < TORCH_MAX,
    }
}

/// The first inventory slot that holds item kind `kind` and whose use
/// changes something (the slot the HUD points at).
pub fn first_slot(s: &BattleState, kind: u8) -> Option<usize> {
    (0..MAX_ITEM_SLOTS).find(|&i| s.items[i].def == kind && useful(s, i))
}

/// Legal item actions as bits of the whole action space (`item_base` +
/// kind): one per kind that has a useful stack.
pub fn mask_bits(s: &BattleState, item_base: u8) -> u32 {
    let mut m = 0u32;
    for kind in 0..VERIFIED.len() {
        if first_slot(s, kind as u8).is_some() {
            m |= 1 << (u32::from(item_base) + kind as u32);
        }
    }
    m
}

/// Uses one item of kind `kind` from its first useful stack (no legality
/// check: callers use the mask). Consumes it and applies its effect.
pub fn use_item(s: &mut BattleState, kind: u8) {
    let Some(slot) = first_slot(s, kind) else {
        return;
    };
    let st = s.items[slot];
    match VERIFIED[st.def as usize].effect {
        ItemEffect::TorchIncrease(d) => {
            if s.torch != TORCH_UNKNOWN {
                s.torch = s.torch.saturating_add(d).min(TORCH_MAX);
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
pub fn id_of_kind(kind: u8) -> &'static str {
    VERIFIED.get(kind as usize).map_or("", |r| r.id)
}

/// How much better the light bands get if item kind `kind` is used now:
/// the sum of the band columns that favour the party (monster accuracy,
/// damage and crit down; hero crit and dodge up; stress received down), as
/// the difference between the band of the torch level after the item and
/// the band now. Units are the band file's (see `rules::LightBand`,
/// unverified); `0.0` when the torch is unknown, the slot is empty or the
/// data has no band. Closed form, used by the rule Brain and the feature
/// encoder.
pub fn light_gain(c: &crate::Content, s: &BattleState, kind: u8) -> f32 {
    let Some(slot) = first_slot(s, kind) else {
        return 0.0;
    };
    let ItemEffect::TorchIncrease(d) = VERIFIED[s.items[slot].def as usize].effect;
    let after = s.torch.saturating_add(d).min(TORCH_MAX);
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
