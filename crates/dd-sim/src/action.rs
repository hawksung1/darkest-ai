//! Fixed action space, legality mask and the `dd_core` mapping (design 6).
//!
//! Indices: `0..16` skill entry `i` (0-3) at target index `t` (0-3) as
//! `i * 4 + t`; `16..20` move to rank 1-4; `20` pass; `21` retreat;
//! `22..30` use item kind `a - 22` (`Content::items`) (D-071, `items`
//! module; breaking change to the 22-action layout of D-032, so models
//! trained on it are incompatible). Area and self skills use target index 0. [`mask`] is the only legality function;
//! [`legal_core_actions`] is derived from it, so `dd_core::enforce_legal`
//! over core actions and the training mask always agree.

use dd_core::Action;

use crate::content::{Content, NONE16, Side};
use crate::items::{self, MAX_ITEM_KINDS};
use crate::sim::{self, move_mask, skill_target_mask};
use crate::state::{BattleState, NO_SLOT, Outcome};

/// First item action (item kind 0).
pub const ITEM_BASE: u8 = 22;
/// One past the last item action.
const ITEM_END: u8 = ITEM_BASE + MAX_ITEM_KINDS as u8;
/// Number of actions.
pub const NUM_ACTIONS: usize = ITEM_BASE as usize + MAX_ITEM_KINDS;
/// First move action (rank 1).
pub const MOVE_BASE: u8 = 16;
/// Pass.
pub const PASS: u8 = 20;
const _: () = assert!(NUM_ACTIONS <= 32, "the legality mask is a u32");
/// Retreat.
pub const RETREAT: u8 = 21;

/// Decoded action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimAction {
    /// Skill entry and target index (rank - 1; 0 for area/self).
    Skill { entry: u8, target: u8 },
    /// Move to rank (1-4).
    Move { rank: u8 },
    /// Pass the turn.
    Pass,
    /// Try to retreat.
    Retreat,
    /// Use item kind `item` (index into `Content::items`) from its first
    /// useful inventory stack.
    UseItem { item: u8 },
}

impl SimAction {
    /// Decodes an index (`None` if out of range).
    pub fn decode(a: u8) -> Option<Self> {
        Some(match a {
            0..16 => SimAction::Skill {
                entry: a / 4,
                target: a % 4,
            },
            16..20 => SimAction::Move { rank: a - 15 },
            PASS => SimAction::Pass,
            RETREAT => SimAction::Retreat,
            ITEM_BASE..ITEM_END => SimAction::UseItem {
                item: a - ITEM_BASE,
            },
            _ => return None,
        })
    }
}

/// Legal actions of the acting hero as a bit mask (bit `a` = action `a`).
/// Zero when no hero is acting or the battle is over.
pub fn mask(c: &Content, s: &BattleState) -> u32 {
    if s.outcome != Outcome::Ongoing || s.actor == NO_SLOT {
        return 0;
    }
    let actor = s.actor as usize;
    let mut m = 0u32;
    for entry in 0..4 {
        m |= u32::from(skill_target_mask(c, s, actor, entry)) << (entry * 4);
    }
    m |= u32::from(move_mask(c, s, actor)) << MOVE_BASE;
    m |= 1 << PASS;
    if c.rules.allow_retreat && s.retreat_allowed && !crate::surprise::blocks_retreat(s) {
        m |= 1 << RETREAT;
    }
    m |= items::mask_bits(c, s, ITEM_BASE);
    m
}

/// Error from applying an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionError {
    /// No hero is waiting for an action.
    NotHeroTurn,
    /// The action is not in the mask.
    Illegal(u8),
}

/// Applies a hero action and ends the hero's turn (does not advance); an
/// item use ends it only with `SimRules::item_ends_turn` [unverified]; the
/// acting hero stays `s.actor` after a turn-keeping item use.
pub fn apply(c: &Content, s: &mut BattleState, a: u8) -> Result<(), ActionError> {
    if s.actor == NO_SLOT || s.outcome != Outcome::Ongoing {
        return Err(ActionError::NotHeroTurn);
    }
    if a as usize >= NUM_ACTIONS || mask(c, s) & (1 << a) == 0 {
        return Err(ActionError::Illegal(a));
    }
    let actor = s.actor as usize;
    match SimAction::decode(a).ok_or(ActionError::Illegal(a))? {
        SimAction::Skill { entry, target } => {
            let aim = aim_of(c, s, actor, entry, target);
            sim::use_skill(c, s, actor, entry as usize, aim);
        }
        SimAction::Move { rank } => {
            let delta = i32::from(rank) - i32::from(s.rank_of(actor));
            sim::shift(s, actor, delta);
        }
        SimAction::Pass => {
            sim::add_stress(c, s, actor, c.rules.passed_turn_stress);
        }
        SimAction::UseItem { item } => {
            items::use_item(c, s, item);
            if !c.rules.item_ends_turn {
                // User-stated, not measured: the item is a separate action
                // and the same hero acts again. The actor stays set (the
                // caller must not advance; `env::step` checks), and the use
                // consumed an item, so this cannot repeat forever.
                return Ok(());
            }
        }
        SimAction::Retreat => {
            s.retreat_attempts = s.retreat_attempts.saturating_add(1);
            if s.rng.combat.chance(c.rules.retreat_chance) {
                s.outcome = Outcome::Retreat;
            }
        }
    }
    sim::end_turn(c, s, actor);
    s.actor = NO_SLOT;
    sim::check_end(s);
    Ok(())
}

/// Slot a skill entry of `actor` is aimed at for target index `target`
/// (the slot at rank `target + 1` on the skill's side; the actor for self
/// skills). May be `NO_SLOT` for an empty rank.
fn aim_of(c: &Content, s: &BattleState, actor: usize, entry: u8, target: u8) -> usize {
    let skill = &c.skills[s.skills[actor][entry as usize] as usize];
    match skill.side {
        Side::SelfOnly => actor,
        Side::Enemy => s.at_rank(1, target + 1) as usize,
        Side::Ally => s.at_rank(0, target + 1) as usize,
    }
}

/// Units that skill action `a` of the current actor would affect, after
/// guard redirection: the same list [`apply`] resolves (`out[..n]` are
/// slots). Empty for non-skill actions, empty skill entries or when no hero
/// is acting; legality is not checked (use [`mask`]).
pub fn action_targets(c: &Content, s: &BattleState, a: u8) -> ([u8; 4], usize) {
    let empty = ([NO_SLOT; 4], 0);
    if s.actor == NO_SLOT {
        return empty;
    }
    let actor = s.actor as usize;
    let Some(SimAction::Skill { entry, target }) = SimAction::decode(a) else {
        return empty;
    };
    let skill = s.skills[actor][entry as usize];
    if skill == NONE16 {
        return empty;
    }
    let aim = aim_of(c, s, actor, entry, target);
    sim::targets(c, s, actor, skill, aim)
}

/// The `dd_core` form of an action index for the current actor
/// (`skill{id,target}`, `move{target}`, `pass`, `retreat`; target 0 = area/self).
pub fn to_core_action(c: &Content, s: &BattleState, a: u8) -> Action {
    let actor = s.actor as usize;
    match SimAction::decode(a) {
        Some(SimAction::Skill { entry, target }) => {
            let idx = if actor < 8 {
                s.skills[actor][entry as usize]
            } else {
                NONE16
            };
            if idx == NONE16 {
                return Action::new("skill")
                    .with("id", "")
                    .with("target", i64::from(target) + 1);
            }
            let sk = &c.skills[idx as usize];
            let t = if sk.area || sk.side == Side::SelfOnly {
                if target == 0 { 0 } else { -i64::from(target) }
            } else {
                i64::from(target) + 1
            };
            Action::new("skill")
                .with("id", sk.id.as_str())
                .with("level", i64::from(sk.level))
                .with("target", t)
        }
        Some(SimAction::Move { rank }) => Action::new("move").with("target", i64::from(rank)),
        Some(SimAction::Pass) => Action::new("pass"),
        Some(SimAction::Retreat) => Action::new("retreat"),
        Some(SimAction::UseItem { item }) => {
            // The slot the click goes to: the first useful stack of the
            // kind. No useful stack means the action is not legal, so there
            // is no click to describe (an invalid action, never slot 0).
            match items::first_slot(c, s, item) {
                Some(slot) => {
                    let id = items::id_of_kind(c, item);
                    // A hero-target item carries the hero's rank: the click
                    // flow has a second step on that hero.
                    match items::target_slot(c, s, item) {
                        Some(h) => Action::use_item_on(id, slot as u8, s.rank_of(h)),
                        None => Action::use_item(id, slot as u8),
                    }
                }
                None => Action::new("invalid").with("index", i64::from(a)),
            }
        }
        None => Action::new("invalid").with("index", i64::from(a)),
    }
}

/// Legal actions as `dd_core` actions, built from [`mask`].
pub fn legal_core_actions(c: &Content, s: &BattleState) -> Vec<Action> {
    let m = mask(c, s);
    (0..NUM_ACTIONS as u8)
        .filter(|a| m & (1 << a) != 0)
        .map(|a| to_core_action(c, s, a))
        .collect()
}
