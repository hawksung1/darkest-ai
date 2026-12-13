//! The mandatory legal-action filter (CLAUDE.md rule 2).

use crate::action::{Action, RankedAction};
use crate::state::{Observation, Phase};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Drop anything a Brain proposes that is not currently legal.
///
/// Applies to every Brain, including an optional LLM that may invent actions.
/// Every Brain output must pass through this before reaching an `Output`.
pub fn enforce_legal(ranked: Vec<RankedAction>, legal: &[Action]) -> Vec<RankedAction> {
    let legal_keys: HashSet<_> = legal.iter().map(Action::key).collect();
    ranked
        .into_iter()
        .filter(|r| legal_keys.contains(&r.action.key()))
        .collect()
}

// ---------------------------------------------------------------------------
// Stamped legality (review 2026-12-11 B-2, M-6)

/// Which observation an action was computed for. Only a [`StateClock`]
/// makes these (no public constructor, private fields), so code cannot
/// forge a newer version or rewind to an older one: versions of one clock
/// are strictly increasing, and versions of different clocks never compare
/// equal.
///
/// ```compile_fail
/// let _ = dd_core::StateVersion { clock: 1, seq: 9 };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StateVersion {
    clock: u64,
    seq: u64,
}

impl StateVersion {
    /// The observation number on its clock (1 = first observation).
    pub fn seq(self) -> u64 {
        self.seq
    }

    /// Identity of the clock that issued this version.
    pub fn clock_id(self) -> u64 {
        self.clock
    }
}

#[derive(Debug)]
struct ClockInner {
    id: u64,
    seq: AtomicU64,
}

static NEXT_CLOCK_ID: AtomicU64 = AtomicU64::new(1);

/// The observation pipeline's monotonic counter. Advanced once per new
/// observation with [`StateClock::observe`]; never goes back. Not
/// clonable: the one owner is the code that reads the game. Readers get a
/// [`StateWatch`].
#[derive(Debug)]
pub struct StateClock(Arc<ClockInner>);

impl Default for StateClock {
    fn default() -> Self {
        Self::new()
    }
}

impl StateClock {
    /// A new clock with a process-unique id, before any observation.
    pub fn new() -> Self {
        StateClock(Arc::new(ClockInner {
            id: NEXT_CLOCK_ID.fetch_add(1, Ordering::Relaxed),
            seq: AtomicU64::new(0),
        }))
    }

    /// A new observation was read: returns its (strictly newer) version.
    pub fn observe(&self) -> StateVersion {
        let seq = self.0.seq.fetch_add(1, Ordering::SeqCst) + 1;
        StateVersion {
            clock: self.0.id,
            seq,
        }
    }

    /// A read-only view of this clock.
    pub fn watch(&self) -> StateWatch {
        StateWatch(self.0.clone())
    }
}

/// Read-only view of a [`StateClock`] (clonable).
#[derive(Debug, Clone)]
pub struct StateWatch(Arc<ClockInner>);

impl StateWatch {
    /// The latest observation's version, `None` before the first one.
    pub fn current(&self) -> Option<StateVersion> {
        let seq = self.0.seq.load(Ordering::SeqCst);
        (seq > 0).then_some(StateVersion {
            clock: self.0.id,
            seq,
        })
    }

    /// Whether `v` was issued by this clock.
    pub fn issued(&self, v: StateVersion) -> bool {
        v.clock == self.0.id
    }
}

/// Proof that an action passed [`enforce_legal_at`] for one observation:
/// the action, the observation's version and its phase. Private fields,
/// no public constructor, so safety code that takes a `LegalAction` knows
/// that rule 2 was applied (CLAUDE.md).
///
/// ```compile_fail
/// let a = dd_core::Action::new("skill");
/// let _ = dd_core::LegalAction { action: a, version: todo!(), phase: dd_core::Phase::Combat };
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegalAction {
    action: Action,
    version: StateVersion,
    phase: Phase,
}

impl LegalAction {
    /// The action that passed the legality check.
    pub fn action(&self) -> &Action {
        &self.action
    }

    /// The observation version used for the legality check.
    pub fn version(&self) -> StateVersion {
        self.version
    }

    /// Phase of the observation the action is legal in.
    pub fn phase(&self) -> Phase {
        self.phase
    }
}

/// A ranked action that passed [`enforce_legal_at`].
#[derive(Debug, Clone, PartialEq)]
pub struct LegalRanked {
    /// The action together with its legality proof.
    pub legal: LegalAction,
    /// The score assigned to the action.
    pub score: f32,
    /// A message key explaining the ranking.
    pub reason: String,
}

/// [`enforce_legal`] stamped with the observation it was computed for:
/// the only way to make a [`LegalAction`]. `version` must be the version
/// returned by [`StateClock::observe`] for `obs`.
///
/// Returns only ranked actions whose action keys are present in `legal`,
/// stamped with the supplied observation version and phase.
pub fn enforce_legal_at(
    ranked: Vec<RankedAction>,
    legal: &[Action],
    obs: &Observation,
    version: StateVersion,
) -> Vec<LegalRanked> {
    enforce_legal(ranked, legal)
        .into_iter()
        .map(|r| LegalRanked {
            legal: LegalAction {
                action: r.action,
                version,
                phase: obs.phase,
            },
            score: r.score,
            reason: r.reason,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn smite(target: i64) -> Action {
        Action::new("skill")
            .with("id", "smite")
            .with("target", target)
    }

    #[test]
    fn enforce_legal_drops_invented_actions() {
        let legal = vec![smite(1)];
        let ranked = vec![
            RankedAction::new(smite(1), 0.9),
            RankedAction::new(smite(4), 0.8),
        ];
        let out = enforce_legal(ranked, &legal);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].action.params["target"], 1.into());
    }

    #[test]
    fn enforce_legal_drops_an_item_use_that_is_not_legal() {
        let legal = vec![smite(1), Action::use_item("torch", 0)];
        let ranked = vec![
            RankedAction::new(Action::use_item("torch", 0), 0.5),
            RankedAction::new(Action::use_item("torch", 1), 0.4),
            RankedAction::new(Action::use_item("holy_water", 0), 0.3),
        ];
        let out = enforce_legal(ranked, &legal);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].action.item_slot(), Some(0));
    }

    /// D-077: the hero an item is used on is part of the action identity: an
    /// item use on another hero, or without the target step when the legal
    /// action has one (and the reverse), is not legal.
    #[test]
    fn enforce_legal_checks_the_hero_target_of_an_item_use() {
        let legal = vec![Action::use_item_on("bandage", 3, 2), smite(1)];
        let ranked = vec![
            RankedAction::new(Action::use_item_on("bandage", 3, 2), 0.5),
            RankedAction::new(Action::use_item_on("bandage", 3, 4), 0.4),
            RankedAction::new(Action::use_item("bandage", 3), 0.3),
            RankedAction::new(Action::use_item_on("bandage", 2, 2), 0.2),
        ];
        let out = enforce_legal(ranked, &legal);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].action.item_target(), Some(2));
        // The other way round: a legal use without a target step does not
        // admit one with a target.
        let legal = vec![Action::use_item("torch", 0)];
        let out = enforce_legal(
            vec![RankedAction::new(Action::use_item_on("torch", 0, 1), 0.9)],
            &legal,
        );
        assert!(out.is_empty());
    }

    /// The out-of-combat kinds go through the same identity rule: only an
    /// action present in the legal set (same kind, same params) survives;
    /// a new kind in a different spelling, an unknown kind, or the right
    /// kind with other params is dropped (CLAUDE.md rule 2).
    #[test]
    fn enforce_legal_covers_the_planner_kinds() {
        let treat = |hero: i64, slot: i64| {
            Action::new("treat")
                .with("building", "abbey")
                .with("hero", hero)
                .with("slot", slot)
        };
        let legal = vec![
            treat(1, 0),
            Action::new("navigate").with("screen", "abbey"),
            Action::new("provision")
                .with("item", "torch")
                .with("count", 4),
            Action::new("embark"),
            Action::new("meal").with("tier", 2),
            Action::new("end_camp"),
        ];
        let ranked = vec![
            RankedAction::new(treat(1, 0), 0.9),
            RankedAction::new(treat(2, 0), 0.8), // other hero
            RankedAction::new(treat(1, 1), 0.7), // other slot
            RankedAction::new(Action::new("Treat"), 0.6), // wrong spelling
            RankedAction::new(Action::new("treat "), 0.6),
            RankedAction::new(Action::new("teleport").with("to", "town"), 0.5),
            RankedAction::new(
                Action::new("provision")
                    .with("item", "torch")
                    .with("count", 5),
                0.4,
            ), // above what is legal
            RankedAction::new(
                Action::new("provision")
                    .with("item", "torch")
                    .with("count", 4),
                0.4,
            ),
            RankedAction::new(Action::new("set_party").with("hero", 1), 0.3), // not legal now
            RankedAction::new(Action::new("choose_quest").with("quest", "q1"), 0.3),
            RankedAction::new(Action::new("embark"), 0.2),
            RankedAction::new(Action::new("meal").with("tier", 3), 0.2),
            RankedAction::new(Action::new("end_camp"), 0.1),
        ];
        let out = enforce_legal(ranked, &legal);
        let kinds: Vec<_> = out.iter().map(|r| r.action.kind.as_str()).collect();
        assert_eq!(kinds, ["treat", "provision", "embark", "end_camp"]);
        assert_eq!(out[0].action, treat(1, 0));
        assert_eq!(out[1].action.params["count"], 4.into());
        // Nothing legal: nothing survives, whatever the kind.
        let all_new: Vec<_> = crate::ActionKind::ALL
            .iter()
            .map(|k| RankedAction::new(Action::new(k.name()), 1.0))
            .collect();
        assert!(enforce_legal(all_new, &[]).is_empty());
    }

    #[test]
    fn enforce_legal_ignores_labels() {
        let mut labelled = smite(2);
        labelled.label = "advice.skill.smite".into();
        let out = enforce_legal(vec![RankedAction::new(labelled, 1.0)], &[smite(2)]);
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn enforce_legal_keeps_order_and_handles_empty_legal_set() {
        let ranked = vec![
            RankedAction::new(smite(2), 0.1),
            RankedAction::new(smite(1), 0.9),
        ];
        let out = enforce_legal(ranked.clone(), &[smite(1), smite(2)]);
        assert_eq!(out, ranked);
        assert!(enforce_legal(ranked, &[]).is_empty());
    }

    #[test]
    fn clock_versions_are_strictly_increasing_and_per_clock() {
        let c = StateClock::new();
        let w = c.watch();
        assert_eq!(w.current(), None);
        let v1 = c.observe();
        let v2 = c.observe();
        assert!(v2.seq() > v1.seq());
        assert_eq!(w.current(), Some(v2));
        let other = StateClock::new();
        let o1 = other.observe();
        assert_ne!(o1, v1);
        assert!(!w.issued(o1));
        assert!(w.issued(v1));
    }

    #[test]
    fn enforce_legal_at_stamps_version_and_phase() {
        let c = StateClock::new();
        let v = c.observe();
        let obs = Observation::empty(Phase::Combat);
        let out = enforce_legal_at(
            vec![
                RankedAction::new(smite(1), 0.9),
                RankedAction::new(smite(4), 0.1),
            ],
            &[smite(1)],
            &obs,
            v,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].legal.action(), &smite(1));
        assert_eq!(out[0].legal.version(), v);
        assert_eq!(out[0].legal.phase(), Phase::Combat);
    }
}
