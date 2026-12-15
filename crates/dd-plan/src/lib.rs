//! Out-of-combat planner skeleton (D-072, design `docs/design/planner.md`,
//! stage S0): typed plan and decision data, legality hooks and pure stubs for
//! the modules `town`, `prep`, `dungeon`, `camp` and `campaign`.
//!
//! What this crate does **not** have, on purpose: no I/O, no game files, no
//! click path, no screen reading, no ranking logic. Every stub answers
//! [`Unresolved`] when an input is `None` (rule 3: never a guessed default),
//! and also when all inputs are present, because no module has a model yet
//! (the stub says so with [`Unresolved::NotImplemented`]).
//!
//! Dependencies: `dd-core`, `dd-data`, `dd-sim` only.

pub mod camp;
pub mod camp_skills;
pub mod campaign;
pub mod campaign_sim;
pub mod decision;
pub mod dungeon;
pub mod dungeon_live;
pub mod economy;
pub mod exped;
pub mod headline;
pub mod kernel;
pub mod ops;
pub mod party;
pub mod plan_live;
pub mod prep;
pub mod provision;
pub mod quirks;
pub mod reward;
pub mod router;
pub mod town;
pub mod town_loop;
pub mod world;

pub use decision::{ClickPlan, ClickStep, PlanDecision, PlanEntry, Task, legalize};
pub use world::WorldView;

use dd_data::outofcombat::OocDomain;

/// Which planner module owns a task or decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ModuleId {
    /// Hamlet: treatments, upgrades, recruiting.
    Town,
    /// Embark: quest, party, trinkets, provisions.
    Prep,
    /// Dungeon walking, curios, traps, retreat.
    Dungeon,
    /// Camping.
    Camp,
    /// Long-run plan and clocks.
    Campaign,
}

impl ModuleId {
    /// Stable short name (log key).
    pub fn as_str(self) -> &'static str {
        match self {
            ModuleId::Town => "town",
            ModuleId::Prep => "prep",
            ModuleId::Dungeon => "dungeon",
            ModuleId::Camp => "camp",
            ModuleId::Campaign => "campaign",
        }
    }
}

/// "No answer", with the reason. Returned instead of a guessed value
/// (rule 3). A caller shows "n/a" and sends no click for an `Unresolved`
/// decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unresolved {
    /// A required `WorldView` field is `None` (name of the field).
    MissingInput(&'static str),
    /// A required game-data table was not loaded.
    MissingData(OocDomain),
    /// The inputs say this module does not apply now (for example no raid).
    WrongPhase(&'static str),
    /// The mechanic is not modelled; strict mode reports it, never guesses.
    Unsupported(&'static str),
    /// The inputs are complete but this S0 skeleton has no ranking yet.
    NotImplemented(ModuleId),
    /// The question is not decided yet (for example the expedition is still
    /// running).
    Pending(&'static str),
    /// No legal action is left after `enforce_legal`.
    NoLegalAction,
    /// The weights cannot form a percent split (empty, negative, not
    /// finite, or all zero).
    BadWeights,
}

/// A value or the reason there is none.
pub type Resolved<T> = Result<T, Unresolved>;

/// One planner module: a pure function from a world snapshot and the legal
/// actions to a decision.
pub trait PlanModule {
    /// Which module this is.
    fn id(&self) -> ModuleId;

    /// Ranks the legal tasks. The result has already passed
    /// [`legalize`]; modules must not return anything else.
    fn rank(&self, world: &WorldView, legal: &[dd_core::Action]) -> Resolved<PlanDecision>;
}

/// Shared stub gate: all `inputs` present and all `data` domains loaded,
/// otherwise the first missing item, otherwise `NotImplemented(id)`.
pub(crate) fn stub_gate(
    id: ModuleId,
    world: &WorldView,
    inputs: &[(&'static str, bool)],
    data: &[OocDomain],
) -> Resolved<PlanDecision> {
    if let Some((name, _)) = inputs.iter().find(|(_, present)| !present) {
        return Err(Unresolved::MissingInput(name));
    }
    let loaded = world
        .data_loaded
        .as_ref()
        .ok_or(Unresolved::MissingInput("data_loaded"))?;
    if let Some(d) = data.iter().find(|d| !loaded.contains(d)) {
        return Err(Unresolved::MissingData(*d));
    }
    Err(Unresolved::NotImplemented(id))
}

#[cfg(test)]
mod tests {
    /// planner.md 2: `dd-plan` depends on dd-core, dd-data, dd-sim only.
    #[test]
    fn dependency_set_is_exactly_core_data_sim() {
        let manifest = include_str!("../Cargo.toml");
        let deps: Vec<&str> = manifest
            .split("[dependencies]")
            .nth(1)
            .unwrap()
            .lines()
            .skip(1)
            .take_while(|l| !l.starts_with('['))
            .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
            .map(|l| l.split(['.', ' ', '=']).next().unwrap())
            .collect();
        assert_eq!(deps, ["dd-core", "dd-data", "dd-sim"]);
    }
}
