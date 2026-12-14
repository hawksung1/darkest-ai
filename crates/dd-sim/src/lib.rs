//! Deterministic, data-driven Darkest Dungeon 1 combat simulator (v0).
//!
//! Design, RNG contract and the fidelity ledger: `docs/design/dd-sim.md`.
//! - [`content`]: tables compiled once from `dd_data::GameData`.
//! - [`state::BattleState`]: fixed-size, `Copy` per-battle state.
//! - [`sim`]: turn loop and skill resolution (no heap allocation).
//! - [`action`]: fixed action space (22 combat actions + 8 item slots), legality mask, `dd_core` mapping.
//! - [`obs`], [`reward`]: hooks for the Brain/trainer.
//! - [`scenario`], [`synthetic`]: scenario builders; invented test content.
//! - [`env`], [`batch`]: single-env API, simple policies, Rayon batches.

// Struct-of-arrays code indexes several arrays by the same slot index.
#![allow(clippy::needless_range_loop)]

pub mod action;
pub mod affliction;
pub mod batch;
pub mod camp;
pub mod content;
pub mod env;
pub mod items;
pub mod mode;
pub mod obs;
pub mod obstacle;
pub mod reward;
pub mod rng;
pub mod rules;
pub mod scenario;
pub mod sim;
pub mod stall;
pub mod state;
pub mod surprise;
pub mod synthetic;

#[cfg(test)]
mod tests;

pub use action::{
    ITEM_BASE, NUM_ACTIONS, SimAction, action_targets, legal_core_actions, mask, to_core_action,
};
pub use batch::BatchEnv;
pub use content::Content;
pub use env::{Env, ScriptedPolicy, StepResult, random_legal, step};
pub use obs::{BasicEncoder, ObsEncoder, Preview, preview};
pub use reward::{DefaultReward, RewardFn};
pub use rng::{Pcg32, Seed};
pub use rules::{DamageRounding, DurationTick, SimRules};
pub use scenario::{CompiledScenario, HeroSpec, Scenario, ScenarioError, compile};
pub use state::{BattleState, Outcome};
