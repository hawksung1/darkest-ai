//! Training library behind the `dd-train` binary (not shipped): masked PPO on
//! burn 0.22.1 (`flex`), behaviour cloning + DAgger from the rule Brain,
//! evaluation, checkpoints, and background-friendly process settings.
//! Design: `docs/design/dd-brain.md`.

pub mod bc;
pub mod checkpoint;
pub mod env;
pub mod eval;
pub mod kernel_gen;
pub mod planner_ab;
pub mod policy;
pub mod ppo;
pub mod system;
pub mod validate;

pub use bc::{BcConfig, Dataset, dagger_round};
pub use env::{SimVecEnv, ToyEnv, VecEnv};
pub use eval::{Agent, EvalStats, evaluate};
pub use ppo::{PpoConfig, Rollout, Trainer, UpdateStats};
