//! Save profiles and save folders, with the `profile_0` guard.
//!
//! DD1 keeps one folder per campaign slot, `profile_0`, `profile_1`, ... under
//! `<Steam>/userdata/<account>/262060/remote`. Slot 0 is normally the player's
//! real campaign. This module makes it impossible to reach a slot by accident:
//!
//! Project rule (CLAUDE.md rule 1, D-064): `profile_0` and every slot other
//! than the watched spare slot are never opened or read for contents. The
//! only recorded exception is a directory listing of entry names and
//! modification times by dd-advisor's `dd_app::slot_quiet` (D-064 first-click
//! gate); CI keeps `read_dir` in dd-app to that module.
//!
//! * There is no "pick the newest/first profile" function. Callers choose a
//!   profile explicitly with [`ProfileSelector::select`].
//! * Choosing `profile_0` fails with [`FolderError::ProfileZeroRefused`] unless
//!   the selector was built with the test-only `ProfileSelector::allow_profile_0`.
//! * Every way in applies the same rule to the **resolved** path, not to a
//!   claimed id: [`ProfileSelector::select`], [`ProfileSelector::open`],
//!   [`SaveFolder::open`] and again on every [`SaveFolder::list`] /
//!   [`SaveFolder::load`] (the target of a link can change between calls). The
//!   check looks at the path as given and at its canonical form (symlinks and
//!   junctions resolved, `\\?\` / UNC prefixes, on-disk case), and it ignores
//!   ASCII case and the trailing dots, spaces and `:stream` suffixes that
//!   Windows drops from file names. A path that exists but cannot be resolved
//!   is refused too (fail closed).
//! * [`ProfileDir`] has private fields and one validated constructor, so a
//!   "profile_1" label cannot be attached to the `profile_0` folder by hand.
//!
//! A [`SaveFolder`] only offers reads (see [`crate::fsio`]).

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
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
///
/// The fields are private: the only way to build one is [`ProfileDir::new`],
/// which checks that the folder name really is `profile_<id>`. Whether the
/// folder *resolves* to `profile_0` is decided when it is selected or opened,
/// against the file system as it is then.
///
/// ```compile_fail
/// use dd_save::{ProfileDir, ProfileId};
/// // Fields are private: a hand-built entry cannot label `profile_0` as slot 1.
/// let _ = ProfileDir { id: ProfileId(1), path: "/x/remote/profile_0".into() };
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileDir {
    id: ProfileId,
    path: PathBuf,
}

impl ProfileDir {
    /// A profile folder entry. Fails with [`FolderError::ProfileDirMismatch`]
    /// unless the last component of `path` is exactly `profile_<id>`.
    pub fn new(id: ProfileId, path: impl Into<PathBuf>) -> Result<Self, FolderError> {
        let path = path.into();
        let named_like_id = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == id.dir_name());
        if !named_like_id {
            return Err(FolderError::ProfileDirMismatch(id));
        }
        Ok(ProfileDir { id, path })
    }

    /// Slot number.
    pub fn id(&self) -> ProfileId {
        self.id
    }

    /// Full path of the folder.
    pub fn path(&self) -> &Path {
        &self.path
    }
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
    /// A [`ProfileDir`] was built with a path whose folder name is not
    /// `profile_<id>`.
    ProfileDirMismatch(ProfileId),
    /// A save file is a link, reparse point or hard-linked file, or its
    /// final path is in `profile_0` (checked on the opened handle).
    LinkRefused(String),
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
            FolderError::ProfileDirMismatch(id) => {
                write!(f, "the folder name does not match {id}")
            }
            FolderError::LinkRefused(why) => write!(f, "{why}"),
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

    /// Opt in to `profile_0` (still read-only). **Test-only** (CLAUDE.md
    /// rule 1 / D-052: the real campaign is never opened by the product):
    /// compiled only for this crate's unit tests and with the
    /// `test-profile-0` feature, which only dd-save's own dev-dependency
    /// enables for its integration tests.
    #[cfg(any(test, feature = "test-profile-0"))]
    pub fn allow_profile_0(mut self, allow: bool) -> Self {
        self.allow_profile_0 = allow;
        self
    }

    /// Pick `id` from the profiles found on disk. Refuses `profile_0` both by
    /// id and by where the folder really points (see the module docs).
    pub fn select<'a>(
        &self,
        available: &'a [ProfileDir],
        id: ProfileId,
    ) -> Result<&'a ProfileDir, FolderError> {
        if id.is_zero() && !self.allow_profile_0 {
            return Err(FolderError::ProfileZeroRefused);
        }
        let dir = available
            .iter()
            .find(|p| p.id == id)
            .ok_or(FolderError::NoSuchProfile(id))?;
        self.admit(dir)?;
        Ok(dir)
    }

    /// The profiles this selector would accept, for showing a list to the user.
    /// It never picks one. A folder that resolves to `profile_0` is left out
    /// whatever it is called.
    pub fn selectable<'a>(&self, available: &'a [ProfileDir]) -> Vec<&'a ProfileDir> {
        available
            .iter()
            .filter(|p| (self.allow_profile_0 || !p.id.is_zero()) && self.admit(p).is_ok())
            .collect()
    }

    /// Open the folder of a selected profile. The resolved path is checked
    /// again here (not only the id), so a link named `profile_1` that leads to
    /// `profile_0` is refused unless `profile_0` was allowed.
    pub fn open(&self, available: &[ProfileDir], id: ProfileId) -> Result<SaveFolder, FolderError> {
        let dir = self.select(available, id)?;
        Ok(SaveFolder {
            path: dir.path.clone(),
            profile: Some(dir.id),
            allow_profile_0: self.allow_profile_0,
        })
    }

    fn admit(&self, dir: &ProfileDir) -> Result<(), FolderError> {
        if self.allow_profile_0 {
            return Ok(());
        }
        verify_not_profile_zero(&dir.path)
    }
}

/// Whether `path` has a `profile_0` component, compared the way Windows would
/// resolve names: ASCII case is ignored, trailing dots and spaces are dropped
/// from each piece, and `\\`, `/` and `:` all separate pieces (so `PROFILE_0.`,
/// `profile_0::$INDEX_ALLOCATION`, `C:profile_0`, `\\?\C:\...\profile_0` and
/// `\\server\share\...\Profile_0` all count). The split is done on the text
/// instead of with [`Path::components`] so the same answer comes out on every
/// platform. It errs on the side of refusing: `profile_0/../profile_1` is
/// refused too. Purely textual: [`verify_not_profile_zero`] also follows links.
pub fn path_mentions_profile_zero(path: &Path) -> bool {
    path.to_string_lossy().split(['/', '\\', ':']).any(|piece| {
        piece
            .trim_end_matches(['.', ' '])
            .eq_ignore_ascii_case("profile_0")
    })
}

/// Fail-closed check that `path` is not (a link to, or inside) `profile_0`.
///
/// * `Err(ProfileZeroRefused)`: the path as given, or its canonical form
///   (symlinks, junctions, `\\?\` and UNC prefixes resolved, on-disk case),
///   has a `profile_0` component.
/// * `Err(Io)`: the path exists but cannot be resolved (permission, link loop,
///   ...), so where it leads cannot be shown to be safe.
/// * `Ok`: it resolves somewhere else, or it does not exist (yet); callers that
///   open it later check again at that time.
pub fn verify_not_profile_zero(path: &Path) -> Result<(), FolderError> {
    if path_mentions_profile_zero(path) {
        return Err(FolderError::ProfileZeroRefused);
    }
    match fsio::canonicalize_io(path) {
        Ok(real) if path_mentions_profile_zero(&real) => Err(FolderError::ProfileZeroRefused),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(FolderError::Io(e)),
    }
}

/// [`verify_not_profile_zero`] as a yes/no answer: `true` when the path is
/// refused, either because it leads into `profile_0` or because it could not
/// be verified.
pub fn points_at_profile_zero(path: &Path) -> bool {
    verify_not_profile_zero(path).is_err()
}

/// A folder holding `persist.*.json` files, opened read-only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveFolder {
    path: PathBuf,
    profile: Option<ProfileId>,
    allow_profile_0: bool,
}

impl SaveFolder {
    /// Open an arbitrary folder (a manual override, or a copy of a profile).
    /// Refused when the path goes through `profile_0` and `selector` does not
    /// allow it.
    pub fn open(path: impl Into<PathBuf>, selector: &ProfileSelector) -> Result<Self, FolderError> {
        let path = path.into();
        if !selector.allow_profile_0 {
            verify_not_profile_zero(&path)?;
        }
        let profile = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(ProfileId::from_dir_name);
        Ok(SaveFolder {
            path,
            profile,
            allow_profile_0: selector.allow_profile_0,
        })
    }

    /// Check again that the folder does not lead into `profile_0` (a link can
    /// be retargeted after [`SaveFolder::open`]). Always `Ok` for a folder
    /// opened with `allow_profile_0`. [`SaveFolder::list`], [`SaveFolder::load`]
    /// and the watcher call this themselves.
    pub fn verify(&self) -> Result<(), FolderError> {
        if self.allow_profile_0 {
            return Ok(());
        }
        verify_not_profile_zero(&self.path)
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
        self.verify()?;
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
        self.verify().map_err(LoadError::Folder)?;
        let path = self
            .file_path(&kind.file_name())
            .map_err(LoadError::Folder)?;
        Document::read_with_retry_opts(&path, RetryPolicy::default(), self.allow_profile_0).map_err(
            |e| match e {
                crate::DecodeError::Io(io) if fsio::is_link_refusal(&io) => {
                    LoadError::Folder(FolderError::LinkRefused(io.to_string()))
                }
                other => LoadError::Decode(other),
            },
        )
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
    /// `persist.upgrades.json` (binary DSON before build 28385, plain-text JSON
    /// in it).
    Upgrades,
    /// `persist.loading_screen.json` (plain-text JSON in build 28385).
    LoadingScreen,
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
            "loading_screen" => SaveKind::LoadingScreen,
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
            SaveKind::LoadingScreen => "loading_screen",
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
            .map(|&n| ProfileDir::new(ProfileId(n), format!("/fake/remote/profile_{n}")).unwrap())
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

    #[test]
    fn profile_dir_new_checks_the_folder_name_against_the_id() {
        let ok = ProfileDir::new(ProfileId(1), "/x/remote/profile_1").unwrap();
        assert_eq!(
            (ok.id(), ok.path()),
            (ProfileId(1), Path::new("/x/remote/profile_1"))
        );
        assert!(ProfileDir::new(ProfileId(0), "/x/remote/profile_0").is_ok());
        for (id, path) in [
            (1, "/x/remote/profile_0"),
            (1, "/x/remote/profile_2"),
            (0, "/x/remote/profile_1"),
            (1, "/x/remote/profile_1/.."),
            (1, "/x/remote/Profile_1"),
            (1, "/x/remote"),
            (1, ""),
        ] {
            assert!(
                matches!(
                    ProfileDir::new(ProfileId(id), path),
                    Err(FolderError::ProfileDirMismatch(ProfileId(i))) if i == id
                ),
                "{id} {path}"
            );
        }
    }

    #[test]
    fn textual_profile_zero_check_follows_windows_name_rules() {
        for p in [
            "/x/remote/profile_0",
            "/x/remote/PROFILE_0",
            "/x/remote/Profile_0/persist.game.json",
            "/x/remote/profile_0.",
            "/x/remote/profile_0 ",
            "/x/remote/profile_0::$INDEX_ALLOCATION",
            "C:profile_0",
            r"C:\steam\userdata\1\262060\remote\PROFILE_0",
            r"\\?\C:\steam\userdata\1\262060\remote\profile_0",
            r"\\?\UNC\server\share\remote\Profile_0\persist.raid.json",
            r"\\server\share\remote\profile_0",
            "/x/remote/profile_1/../profile_0",
        ] {
            assert!(path_mentions_profile_zero(Path::new(p)), "{p}");
            assert!(verify_not_profile_zero(Path::new(p)).is_err(), "{p}");
            assert!(points_at_profile_zero(Path::new(p)), "{p}");
        }
        for p in [
            "/x/remote/profile_1",
            "/x/remote/profile_00",
            "/x/remote/profile_10",
            "/x/remote/xprofile_0",
            "/x/remote/profile_0x",
            "/x/remote/profile_",
            r"\\?\C:\steam\remote\profile_1",
            r"\\server\share\remote\profile_2",
        ] {
            assert!(!path_mentions_profile_zero(Path::new(p)), "{p}");
        }
    }

    #[test]
    fn a_hand_built_label_cannot_reach_profile_zero_through_the_selector() {
        // The only constructor refuses a mismatched id/path pair, so the
        // selector never sees "profile_1" pointing at ".../profile_0".
        assert!(ProfileDir::new(ProfileId(1), "/x/remote/profile_0").is_err());
        // A profile_0 entry hidden under another id's folder name is refused by
        // the resolved-path check even without a link (nested folder).
        let nested = ProfileDir::new(ProfileId(1), "/x/remote/profile_0/profile_1").unwrap();
        let available = [nested];
        assert!(matches!(
            ProfileSelector::new().open(&available, ProfileId(1)),
            Err(FolderError::ProfileZeroRefused)
        ));
        assert!(ProfileSelector::new().selectable(&available).is_empty());
        assert!(
            ProfileSelector::new()
                .allow_profile_0(true)
                .open(&available, ProfileId(1))
                .is_ok()
        );
    }
}
