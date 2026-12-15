//! Read-only parser for Darkest Dungeon 1 game data.
//!
//! [`load_dir`] reads an install folder (heroes, monsters, effects, buffs,
//! quirks, traits, trinkets, monster brains and `shared/rules.json`, including DLC
//! copies) into typed tables keyed by the game's internal ids, plus a
//! [`LoadReport`] listing every problem and every field or record the parser
//! did not understand.
//!
//! Design rules (see CLAUDE.md):
//! - The install folder is only read, never written (rule 1).
//! - A value that cannot be read becomes `None` and an [`Issue`] with a
//!   position; nothing is guessed or defaulted (rule 3).
//! - Unknown fields and records are kept (`extra`, `other_records`) and
//!   counted, so a later run on a real install shows what is missing.
//! - Steam library detection is not here; the caller passes the install path
//!   (see [`default_install_dir`]: `DD_GAME_DIR`; otherwise callers use Steam detection).
//!
//! [`econ`] types the economy tables (curios, traps, loot, upgrades, quests,
//! provisions) with tolerant, guessed key aliases; see
//! `docs/research/install-data-economy-schema.md`.
//!
//! Format notes and their sources are in `docs/research/darkest-format.md`.
//! The parsers were written from documented format knowledge and synthetic
//! fixtures; none of this has been run against the real files yet. Use the
//! `dd-data-check` binary on the real install to validate.

pub mod brains;
pub mod buffs;
pub mod check;
pub mod darkest;
pub mod diag;
pub mod econ;
pub mod effects;
pub mod hero;
pub mod loader;
pub mod modes;
pub mod monster;
pub mod outofcombat;
pub mod probe;
pub mod quirks;
pub mod rules;
pub mod summary;
pub mod traits;
pub mod trinkets;
pub mod values;

mod json;

pub use check::DanglingRef;
pub use darkest::{GenericRecord, Param, Params, Value};
pub use diag::{
    Diagnostics, Error, FileKind, Issue, IssueCode, LoadReport, Position, Severity, UnknownField,
    UnknownRecord, UnknownStat,
};
pub use loader::{
    GameData, INSTALL_DIR_ENV, LoadOptions, default_install_dir, load_dir, load_dir_with,
    mode_monster_max_hp_modifiers,
};
pub use probe::{ProbeOptions, ProbeReport, Verdict, probe};
pub use summary::SummaryOptions;
pub use values::{IntRange, MoveSpec, Percent, RankSet, TargetSpec};

/// Steam app ID of Darkest Dungeon 1.
pub const DD1_STEAM_APP_ID: u32 = 262_060;

#[cfg(test)]
mod tests {
    #[test]
    fn app_id_is_dd1() {
        assert_eq!(super::DD1_STEAM_APP_ID, 262_060);
    }
}
