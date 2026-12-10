//! Save profiles and save folders, with the `profile_0` guard.
//!
//! DD1 keeps one folder per campaign slot, `profile_0`, `profile_1`, ... under
//! `<Steam>/userdata/<account>/262060/remote`. Slot 0 is normally the player's
//! real campaign. This module makes it impossible to reach a slot by accident:
//!
//! * There is no "pick the newest/first profile" function. Callers choose a
//!   profile explicitly with [`ProfileSelector::select`].
//! * Choosing `profile_0` fails with [`FolderError::ProfileZeroRefused`] unless
//!   the selector was built with [`ProfileSelector::allow_profile_0`].
//! * [`SaveFolder::open`] applies the same rule to any path (also following
//!   symlinks and junctions), so a manual override cannot point at `profile_0`
//!   by accident either.
//!
//! A [`SaveFolder`] only offers reads (see [`crate::fsio`]).

use std::fmt;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use crate::decode::{DecodeError, RetryPolicy};
use crate::dson::Document;
use crate::fsio;

/// Name prefix of a profile folder.
pub const PROFILE_DIR_PREFIX: &str = "profile_";

/// A profile slot number (`profile_N`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProfileId(pub u8);

impl ProfileId {
    /// The folder name, `profile_N`.
    pub fn dir_name(self) -> String {
        format!("{PROFILE_DIR_PREFIX}{}", self.0)
    }

    /// Parse a folder name such as `profile_3`.
    pub fn from_dir_name(name: &str) -> Option<ProfileId> {
        let digits = name.strip_prefix(PROFILE_DIR_PREFIX)?;
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        // No leading zeros: `profile_03` is not a game folder.
        if digits.len() > 1 && digits.starts_with('0') {
            return None;
        }
        digits.parse().ok().map(ProfileId)
    }

    /// Whether this is the slot that normally holds the real campaign.
    pub fn is_zero(self) -> bool {
        self.0 == 0
    }
}

impl fmt::Display for ProfileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{PROFILE_DIR_PREFIX}{}", self.0)
    }
}

/// A profile folder that was found on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileDir {
    /// Slot number.
    pub id: ProfileId,
    /// Full path of the folder.
    pub path: PathBuf,
}

/// Errors from profile selection and folder access.
#[derive(Debug)]
pub enum FolderError {
    /// `profile_0` was requested without an explicit opt-in.
    ProfileZeroRefused,
    /// The requested profile does not exist among the available ones.
    NoSuchProfile(ProfileId),
    /// The folder could not be read.
    Io(io::Error),
    /// The file name is not a save file name.
    NotASaveFile(String),
}

impl fmt::Display for FolderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FolderError::ProfileZeroRefused => f.write_str(
                "profile_0 is the real campaign slot and is refused unless explicitly allowed",
            ),
            FolderError::NoSuchProfile(id) => write!(f, "{id} was not found"),
            FolderError::Io(e) => write!(f, "cannot read save folder: {e}"),
            FolderError::NotASaveFile(name) => write!(f, "`{name}` is not a persist.*.json file"),
        }
    }
}

impl std::error::Error for FolderError {}

/// The explicit way to choose a profile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProfileSelector {
    allow_profile_0: bool,
}

impl ProfileSelector {
    /// A selector that refuses `profile_0`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Opt in to `profile_0` (still read-only). Meant for a user who points the
    /// tool at their own real campaign on purpose, never for defaults.
    pub fn allow_profile_0(mut self, allow: bool) -> Self {
        self.allow_profile_0 = allow;
        self
    }

    /// Pick `id` from the profiles found on disk.
    pub fn select<'a>(
        &self,
        available: &'a [ProfileDir],
        id: ProfileId,
    ) -> Result<&'a ProfileDir, FolderError> {
        if id.is_zero() && !self.allow_profile_0 {
            return Err(FolderError::ProfileZeroRefused);
        }
        available
            .iter()
            .find(|p| p.id == id)
            .ok_or(FolderError::NoSuchProfile(id))
    }

    /// The profiles this selector would accept, for showing a list to the user.
    /// It never picks one.
    pub fn selectable<'a>(&self, available: &'a [ProfileDir]) -> Vec<&'a ProfileDir> {
        available
            .iter()
            .filter(|p| self.allow_profile_0 || !p.id.is_zero())
            .collect()
    }

    /// Open the folder of a selected profile.
    pub fn open(&self, available: &[ProfileDir], id: ProfileId) -> Result<SaveFolder, FolderError> {
        let dir = self.select(available, id)?;
        Ok(SaveFolder {
            path: dir.path.clone(),
            profile: Some(dir.id),
        })
    }
}

/// Whether any component of `path` is `profile_0` (compared ignoring ASCII
/// case, because Windows file names are case-insensitive). Purely textual: see
/// [`points_at_profile_zero`] for a check that also follows links.
pub fn path_mentions_profile_zero(path: &Path) -> bool {
    path.components().any(|c| match c {
        Component::Normal(name) => name
            .to_str()
            .is_some_and(|n| n.eq_ignore_ascii_case("profile_0")),
        _ => false,
    })
}

/// [`path_mentions_profile_zero`] on the path as given and, when the path
/// exists, on its resolved form, so a symlink or junction named something else
/// that leads into `profile_0` is caught too.
pub fn points_at_profile_zero(path: &Path) -> bool {
    path_mentions_profile_zero(path)
        || fsio::canonicalize(path).is_some_and(|real| path_mentions_profile_zero(&real))
}

/// A folder holding `persist.*.json` files, opened read-only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveFolder {
    path: PathBuf,
    profile: Option<ProfileId>,
}

impl SaveFolder {
    /// Open an arbitrary folder (a manual override, or a copy of a profile).
    /// Refused when the path goes through `profile_0` and `selector` does not
    /// allow it.
    pub fn open(path: impl Into<PathBuf>, selector: &ProfileSelector) -> Result<Self, FolderError> {
        let path = path.into();
        if !selector.allow_profile_0 && points_at_profile_zero(&path) {
            return Err(FolderError::ProfileZeroRefused);
        }
        let profile = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(ProfileId::from_dir_name);
        Ok(SaveFolder { path, profile })
    }

    /// The folder path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The profile slot, when the folder is named `profile_N`.
    pub fn profile(&self) -> Option<ProfileId> {
        self.profile
    }

    /// The `persist.*.json` files currently in the folder.
    pub fn list(&self) -> Result<Vec<SaveFileInfo>, FolderError> {
        let entries = fsio::list_dir(&self.path).map_err(FolderError::Io)?;
        Ok(entries
            .into_iter()
            .filter(|e| !e.is_dir && crate::is_save_file_name(&e.name))
            .map(|e| SaveFileInfo {
                kind: SaveKind::from_file_name(&e.name),
                name: e.name,
                len: e.len,
                modified: e.modified,
            })
            .collect())
    }

    /// Path of a save file in this folder. `name` must be a `persist.*.json`
    /// file name (no separators), so this cannot escape the folder.
    pub fn file_path(&self, name: &str) -> Result<PathBuf, FolderError> {
        if !crate::is_save_file_name(name) || name.contains(['/', '\\']) {
            return Err(FolderError::NotASaveFile(name.to_owned()));
        }
        Ok(self.path.join(name))
    }

    /// Read and decode one save file of this folder.
    pub fn load(&self, kind: &SaveKind) -> Result<Document, LoadError> {
        let path = self
            .file_path(&kind.file_name())
            .map_err(LoadError::Folder)?;
        Document::read_with_retry(&path, RetryPolicy::default()).map_err(LoadError::Decode)
    }
}

/// Error from [`SaveFolder::load`].
#[derive(Debug)]
pub enum LoadError {
    /// The file name was not acceptable.
    Folder(FolderError),
    /// Reading or decoding failed.
    Decode(DecodeError),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Folder(e) => e.fmt(f),
            LoadError::Decode(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for LoadError {}

/// The save files this crate knows by name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SaveKind {
    /// `persist.game.json`: global flags (`inraid`, options, DLC).
    Game,
    /// `persist.roster.json`: all heroes.
    Roster,
    /// `persist.raid.json`: the current dungeon run and battle (dungeon only).
    Raid,
    /// `persist.map.json`: the dungeon map (dungeon only).
    Map,
    /// `persist.estate.json`: gold, heirlooms, trinkets.
    Estate,
    /// `persist.town.json`.
    Town,
    /// `persist.quest.json`.
    Quest,
    /// `persist.upgrades.json`.
    Upgrades,
    /// Any other `persist.<name>.json`; holds `<name>`.
    Other(String),
}

impl SaveKind {
    /// Classify a file name such as `persist.raid.json`.
    pub fn from_file_name(file_name: &str) -> SaveKind {
        let stem = file_name
            .strip_prefix(crate::SAVE_FILE_PREFIX)
            .and_then(|s| s.strip_suffix(".json"))
            .unwrap_or(file_name);
        match stem {
            "game" => SaveKind::Game,
            "roster" => SaveKind::Roster,
            "raid" => SaveKind::Raid,
            "map" => SaveKind::Map,
            "estate" => SaveKind::Estate,
            "town" => SaveKind::Town,
            "quest" => SaveKind::Quest,
            "upgrades" => SaveKind::Upgrades,
            other => SaveKind::Other(other.to_owned()),
        }
    }

    /// The file name, `persist.<name>.json`.
    pub fn file_name(&self) -> String {
        format!("{}{}.json", crate::SAVE_FILE_PREFIX, self.stem())
    }

    /// The middle part of the file name.
    pub fn stem(&self) -> &str {
        match self {
            SaveKind::Game => "game",
            SaveKind::Roster => "roster",
            SaveKind::Raid => "raid",
            SaveKind::Map => "map",
            SaveKind::Estate => "estate",
            SaveKind::Town => "town",
            SaveKind::Quest => "quest",
            SaveKind::Upgrades => "upgrades",
            SaveKind::Other(s) => s,
        }
    }
}

/// A save file seen in a folder listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveFileInfo {
    /// Classified file kind.
    pub kind: SaveKind,
    /// File name.
    pub name: String,
    /// Size in bytes.
    pub len: u64,
    /// Last modification time.
    pub modified: Option<SystemTime>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs(ids: &[u8]) -> Vec<ProfileDir> {
        ids.iter()
            .map(|&n| ProfileDir {
                id: ProfileId(n),
                path: PathBuf::from(format!("/fake/remote/profile_{n}")),
            })
            .collect()
    }

    #[test]
    fn profile_dir_names_parse_strictly() {
        assert_eq!(ProfileId::from_dir_name("profile_0"), Some(ProfileId(0)));
        assert_eq!(ProfileId::from_dir_name("profile_12"), Some(ProfileId(12)));
        for bad in [
            "profile_",
            "profile_03",
            "profile_x",
            "Profile_1",
            "profile_1.bak",
            "profile_300",
        ] {
            assert_eq!(ProfileId::from_dir_name(bad), None, "{bad}");
        }
    }

    #[test]
    fn profile_zero_is_refused_by_default_even_if_it_exists() {
        let available = dirs(&[0, 1, 9]);
        let selector = ProfileSelector::new();
        assert!(matches!(
            selector.select(&available, ProfileId(0)),
            Err(FolderError::ProfileZeroRefused)
        ));
        assert!(selector.open(&available, ProfileId(0)).is_err());
        assert_eq!(
            selector.select(&available, ProfileId(1)).unwrap().id,
            ProfileId(1)
        );
        let listed: Vec<_> = selector
            .selectable(&available)
            .iter()
            .map(|p| p.id)
            .collect();
        assert_eq!(listed, [ProfileId(1), ProfileId(9)]);
    }

    #[test]
    fn profile_zero_needs_an_explicit_opt_in() {
        let available = dirs(&[0, 1]);
        let selector = ProfileSelector::new().allow_profile_0(true);
        assert_eq!(
            selector.select(&available, ProfileId(0)).unwrap().id,
            ProfileId(0)
        );
        assert_eq!(selector.selectable(&available).len(), 2);
    }

    #[test]
    fn missing_profile_is_reported_not_substituted() {
        let available = dirs(&[1]);
        assert!(matches!(
            ProfileSelector::new().select(&available, ProfileId(2)),
            Err(FolderError::NoSuchProfile(ProfileId(2)))
        ));
    }

    #[test]
    fn manual_paths_through_profile_zero_are_refused() {
        let selector = ProfileSelector::new();
        for p in [
            "/x/remote/profile_0",
            "C:/steam/remote/profile_0/backup",
            "profile_0",
        ] {
            assert!(
                matches!(
                    SaveFolder::open(p, &selector),
                    Err(FolderError::ProfileZeroRefused)
                ),
                "{p}"
            );
        }
        // Look-alikes are fine.
        for p in [
            "/x/remote/profile_1",
            "/x/profile_00",
            "/x/my_profile_0",
            "/x/profile_0x",
        ] {
            assert!(SaveFolder::open(p, &selector).is_ok(), "{p}");
        }
        assert!(SaveFolder::open("/x/profile_0", &selector.allow_profile_0(true)).is_ok());
    }

    #[test]
    fn folder_remembers_its_slot() {
        let f = SaveFolder::open("/x/remote/profile_3", &ProfileSelector::new()).unwrap();
        assert_eq!(f.profile(), Some(ProfileId(3)));
        let f = SaveFolder::open("/x/copy", &ProfileSelector::new()).unwrap();
        assert_eq!(f.profile(), None);
    }

    #[test]
    fn file_paths_cannot_escape_the_folder() {
        let f = SaveFolder::open("/x/remote/profile_3", &ProfileSelector::new()).unwrap();
        assert!(f.file_path("persist.raid.json").is_ok());
        for bad in [
            "../persist.raid.json",
            "persist.a/b.json",
            "persist..\\x.json",
            "other.json",
            "persist.raid.json.bak",
        ] {
            assert!(f.file_path(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn save_kinds_round_trip_through_file_names() {
        for name in [
            "persist.game.json",
            "persist.raid.json",
            "persist.tutorial.json",
        ] {
            assert_eq!(SaveKind::from_file_name(name).file_name(), name);
        }
        assert_eq!(
            SaveKind::from_file_name("persist.tutorial.json"),
            SaveKind::Other("tutorial".into())
        );
    }
}
