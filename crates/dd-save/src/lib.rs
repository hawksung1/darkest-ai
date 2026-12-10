//! Read-only reader for Darkest Dungeon 1 save files.
//!
//! `dd-save` turns the game's binary `persist.*.json` files (DSON despite the
//! extension) into a dynamic tree and typed views, finds the Steam save folders,
//! and watches them for changes. It is **read-only by construction**: see
//! [Read-only guarantee](#read-only-guarantee).
//!
//! # Pieces
//!
//! | Module | What it does |
//! |---|---|
//! | [`dson`] | [`Document`], [`Node`], [`Value`], [`Object`]: the decoded tree. Every field is kept, in file order, duplicates included, so unknown fields are preserved. |
//! | [`decode`] | `Document::from_bytes`, `Document::read`, `Document::read_with_retry` (torn-read retry). |
//! | [`names`] | [`name_hash`] and [`NameTable`]: turn the 32-bit name hashes in saves back into names, only when the name is known. |
//! | [`views`] | Typed views: [`views::RaidView`] (in battle, round, turn, initiative, enemies), [`views::RosterView`] (hero hp, stress, quirks), [`views::MapView`], [`views::EstateView`], [`views::GameView`]. |
//! | [`steam`] | Our own Steam detection (registry + `libraryfolders.vdf`), app 262060, `userdata/<id>/262060/remote/profile_N`. |
//! | [`folder`] | [`ProfileSelector`] and [`SaveFolder`]: explicit profile choice, `profile_0` guard. |
//! | [`watch`] | [`SaveWatcher`] and [`Debouncer`]: which files changed and when (monotonic), with debounce. |
//! | [`redact`] | The redacted summary printed by the `dd-save-dump` binary. |
//!
//! # Example
//!
//! ```no_run
//! use dd_save::{steam, Document, ProfileId, ProfileSelector, SaveKind};
//! use dd_save::views::RaidView;
//!
//! let found = steam::detect_system(&steam::SteamConfig::default());
//! // Choosing a profile is always explicit; profile_0 is refused by default.
//! let folder = ProfileSelector::new().open(found.profiles(), ProfileId(1))?;
//! let raid_doc = folder.load(&SaveKind::Raid)?;
//! let raid = RaidView::new(&raid_doc)?;
//! if let Some(battle) = raid.battle() {
//!     println!("round {:?}, {} enemies", battle.round(), battle.enemies().len());
//! }
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # Read-only guarantee
//!
//! * There is no API in this crate that creates, writes, renames or deletes a
//!   file or registry value. All file access goes through [`fsio`], which opens
//!   files with `read(true)` only and lists directories.
//! * [`fsio::ensure_read_only`] refuses every non-read [`FsOp`] with no override.
//! * `tests/read_only_by_construction.rs` scans `src/` and fails if a mutation
//!   API (`std::fs::write`, `File::create`, `remove_file`, `rename`, registry
//!   writes, ...) appears, or if any module other than `fsio` uses `std::fs`.
//! * Profile `profile_0` (normally the real campaign) is never selected by
//!   default, and the check is made on the resolved path (links, junctions,
//!   case, UNC forms) every time a folder is selected, opened, listed, read or
//!   watched; see [`folder`]. Only [`SaveFolder`] enforces this: the public
//!   [`Document::read`] takes any path and has no guard by design.
//! * The watcher reports backend errors and lost-event overflows as errors
//!   instead of dropping them (see [`watch`]).
//! * The vendored decoder `ddsavelib` can also encode, but nothing here calls its
//!   encoding functions outside tests.
//!
//! # What is and is not verified
//!
//! Verified by tests: decoding of the 81 upstream fixture saves (build 23951 and
//! older; round trip through the vendored decoder), the typed views against
//! those fixtures, Steam detection logic on faked file systems and registries,
//! the VDF parser, the debouncer, and a real inotify watcher on Linux.
//!
//! Not verified yet: any Windows build (the registry reader in
//! `steam::registry` was only type-checked on Linux), the user's current save
//! build 25688 (needs a run of `dd-save-dump` on the user's PC), and when the
//! game rewrites `persist.raid.json` during a battle (experiments E3/E4).

pub mod decode;
pub mod dson;
pub mod folder;
pub mod fsio;
pub mod names;
pub mod redact;
pub mod steam;
pub mod views;
pub mod watch;

pub use decode::{DecodeError, RetryPolicy};
pub use dson::{Document, Node, Object, TreeStats, Value};
pub use folder::{
    FolderError, LoadError, ProfileDir, ProfileId, ProfileSelector, SaveFileInfo, SaveFolder,
    SaveKind,
};
pub use fsio::{FsOp, WriteRefused, ensure_read_only};
pub use names::{NameTable, name_hash};
pub use watch::{ChangeKind, Debouncer, SaveChange, SaveWatcher, WatchError};

/// Prefix of every DD1 save file name (`persist.*.json`).
pub const SAVE_FILE_PREFIX: &str = "persist.";

/// Whether `file_name` looks like a DD1 save file (binary DSON despite `.json`).
pub fn is_save_file_name(file_name: &str) -> bool {
    file_name.starts_with(SAVE_FILE_PREFIX) && file_name.ends_with(".json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_save_file_names() {
        assert!(is_save_file_name("persist.raid.json"));
        assert!(is_save_file_name("persist.roster.json"));
        assert!(!is_save_file_name("persist.raid.json.bak"));
        assert!(!is_save_file_name("steam_autocloud.vdf"));
    }
}
