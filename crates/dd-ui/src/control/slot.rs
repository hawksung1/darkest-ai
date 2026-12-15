//! The test-slot guard (review B-5). Auto-play development runs only on a
//! user-designated spare slot, never `profile_0` (CLAUDE.md, HANDOFF). The
//! game does not record which profile it has loaded, so the guard derives
//! it from what the game writes:
//! - at arming, the designated slot is resolved through `dd-save`'s
//!   `ProfileSelector` (which refuses `profile_0` by id and by resolved
//!   path); `profile_0` is refused here too, with no opt-in;
//! - the entry names and modification times (never sizes, never contents)
//!   of every `profile_*` folder of the save folder are recorded;
//! - every check lists again: any change outside the designated slot (any
//!   write to `profile_0` included) is a **violation** and latches the
//!   stop; until the game has written the designated slot at least once
//!   since arming (dungeon load writes `persist.map/raid/roster`
//!   [reported, E3]) the guard is not ready.
//!
//! **This module lists nothing itself** (security review B2 of PR #86,
//! CLAUDE.md rule 1, D-064). The listing is a [`SlotLister`] handed in by
//! the entry point: `dd_app::slot_quiet` is the only implementation (the
//! one place that lists slot folders, entry names and modification times
//! only, never contents, and only before the D-064 expiry; at or after it
//! the lister fails and the guard denies, fail closed). CI keeps directory listing
//! out of this crate except the test-only lister.
//!
//! Which files the game touches on slot load is still an experiment on
//! the user's PC (rule 8, `docs/phase0-recon.md`).

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use dd_save::folder::verify_not_profile_zero;
use dd_save::steam::locate::list_profiles;
use dd_save::steam::{DD1_APP_ID, RealFs, SteamConfig, detect_system};
use dd_save::{FolderError, ProfileId, ProfileSelector};

use super::env::Env;

/// Why a slot could not be designated.
#[derive(Debug)]
pub enum SlotError {
    /// `profile_0` (or a folder that resolves to it) is never a test slot.
    ProfileZero,
    /// No unambiguous DD1 save folder was found.
    NoSaveFolder,
    /// The save folder is not `.../<account>/262060/remote`.
    NotASaveFolder(PathBuf),
    /// `dd-save` refused or could not find the slot.
    Folder(FolderError),
    /// The slot folder is not directly inside the save folder.
    OutsideSaveFolder,
    /// File system error while taking the baseline.
    Io(std::io::Error),
}

impl fmt::Display for SlotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SlotError::ProfileZero => f.write_str("profile_0 is never a test slot"),
            SlotError::NoSaveFolder => f.write_str("no unambiguous DD1 save folder found"),
            SlotError::NotASaveFolder(_) => f.write_str("not a DD1 save folder"),
            SlotError::Folder(e) => write!(f, "{e}"),
            SlotError::OutsideSaveFolder => f.write_str("slot folder is outside the save folder"),
            SlotError::Io(e) => write!(f, "cannot read the save folder: {e}"),
        }
    }
}

impl std::error::Error for SlotError {}

/// Modification time of one entry (never a size, never contents).
type Stamp = Option<SystemTime>;

/// Entry names and modification times of every `profile_*` folder of a
/// save folder: key `(folder name, entry name)`; the folder's own time is
/// the entry `"."`.
pub type SlotStamps = BTreeMap<(String, String), Stamp>;

/// The only way the test-slot guard learns what the game wrote. An
/// implementation lists entry names and modification times only (never
/// opens a file, never reads sizes or contents) and must refuse once the
/// D-064 listing exception has expired (`Err`: the guard then denies).
/// The shipped implementation is `dd_app::slot_quiet::GuardLister`.
pub trait SlotLister: Send + Sync + fmt::Debug {
    /// Lists every `profile_*` folder directly inside `remote`.
    fn list(&self, remote: &Path) -> std::io::Result<SlotStamps>;
}

/// Result of one guard check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SlotState {
    Ready,
    NotYetWritten,
    /// A file outside the designated slot changed (which slot folder).
    Violation(String),
    /// The scan failed (deny, no stop).
    Error(String),
}

#[derive(Debug)]
pub(crate) struct TestSlotGuard {
    lister: Arc<dyn SlotLister>,
    remote: PathBuf,
    designated: String,
    designated_path: PathBuf,
    baseline: BTreeMap<(String, String), Stamp>,
    written: bool,
}

impl TestSlotGuard {
    /// Designates `slot` inside the save folder `remote` (already found).
    pub(crate) fn arm_at(
        remote: &Path,
        slot: ProfileId,
        lister: Arc<dyn SlotLister>,
    ) -> Result<Self, SlotError> {
        if slot.is_zero() {
            return Err(SlotError::ProfileZero);
        }
        let remote = std::fs::canonicalize(remote).map_err(SlotError::Io)?;
        let named = |p: &Path, n: &str| p.file_name().and_then(|x| x.to_str()) == Some(n);
        let app = DD1_APP_ID.to_string();
        if !named(&remote, "remote") || !remote.parent().is_some_and(|p| named(p, &app)) {
            return Err(SlotError::NotASaveFolder(remote));
        }
        let profiles = list_profiles(&RealFs, &remote);
        let dir = ProfileSelector::new()
            .select(&profiles, slot)
            .map_err(|e| match e {
                FolderError::ProfileZeroRefused => SlotError::ProfileZero,
                e => SlotError::Folder(e),
            })?;
        let real = std::fs::canonicalize(dir.path()).map_err(SlotError::Io)?;
        if real.parent() != Some(remote.as_path()) {
            return Err(SlotError::OutsideSaveFolder);
        }
        let designated = slot.dir_name();
        if !named(&real, &designated) {
            return Err(SlotError::OutsideSaveFolder);
        }
        let baseline = lister.list(&remote).map_err(SlotError::Io)?;
        Ok(TestSlotGuard {
            lister,
            remote,
            designated,
            designated_path: real,
            baseline,
            written: false,
        })
    }

    /// The designated profile number (`profile_N` with N >= 1).
    pub(crate) fn slot_number(&self) -> Option<u8> {
        self.designated
            .strip_prefix("profile_")?
            .parse::<u8>()
            .ok()
            .filter(|n| *n != 0)
    }

    pub(crate) fn check(&mut self) -> SlotState {
        if verify_not_profile_zero(&self.designated_path).is_err() {
            return SlotState::Violation("designated slot now resolves to profile_0".into());
        }
        let now = match self.lister.list(&self.remote) {
            Ok(n) => n,
            Err(e) => return SlotState::Error(e.to_string()),
        };
        let mut keys: Vec<&(String, String)> = self.baseline.keys().collect();
        keys.extend(now.keys().filter(|k| !self.baseline.contains_key(*k)));
        for k in keys {
            if self.baseline.get(k) == now.get(k) {
                continue;
            }
            if k.0 == self.designated {
                self.written = true;
            } else {
                return SlotState::Violation(format!("a file in {} changed", k.0));
            }
        }
        if self.written {
            SlotState::Ready
        } else {
            SlotState::NotYetWritten
        }
    }
}

/// The settings window's capability to designate the test slot (not
/// clonable).
#[derive(Debug)]
pub struct SlotControl {
    env: Arc<Env>,
}

impl SlotControl {
    pub(crate) fn new(env: Arc<Env>) -> Self {
        SlotControl { env }
    }

    /// Designates `slot` of the DD1 save folder that `dd-save` detects
    /// with `config` (the signed-in account, or the configured one).
    /// `profile_0` is always refused. Replaces any earlier designation.
    /// `lister` is the entry point's only listing capability (see
    /// [`SlotLister`]); there is no default.
    pub fn arm(
        &self,
        config: &SteamConfig,
        slot: ProfileId,
        lister: Arc<dyn SlotLister>,
    ) -> Result<(), SlotError> {
        if slot.is_zero() {
            return Err(SlotError::ProfileZero);
        }
        let detection = detect_system(config);
        let remote = detection
            .account()
            .and_then(|a| a.remote_dir.clone())
            .ok_or(SlotError::NoSaveFolder)?;
        let guard = TestSlotGuard::arm_at(&remote, slot, lister)?;
        self.env.arm_slot(Some(guard));
        Ok(())
    }

    /// No test slot: preconditions fail.
    pub fn disarm(&self) {
        self.env.arm_slot(None);
    }
}
