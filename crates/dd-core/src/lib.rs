//! Shared types for every layer of DD-Advisor:
//! `StateSource -> Observation -> Brain -> RankedActions -> enforce_legal -> Output`.
//!
//! The schema is a first draft ported from the Python prototype; Phase 0/1
//! findings will reshape it. Values the state source could not read are `None`,
//! never guessed (CLAUDE.md rule 3).

pub mod action;
pub mod io;
pub mod legal;
pub mod score;
pub mod state;

pub use action::{
    AUTO_NAVIGATE_PANELS, AUTO_NAVIGATE_SCREENS, Action, ActionKind, ParamValue, RankedAction,
};
pub use io::{Brain, Output, StateSource};
pub use legal::{
    LegalAction, LegalRanked, StateClock, StateVersion, StateWatch, enforce_legal, enforce_legal_at,
};
pub use state::{Observation, Phase, Screen, Unit};
