//! The test-slot guard (review B-5). Auto-play development runs only on a
//! user-designated spare slot, never `profile_0` (CLAUDE.md, HANDOFF). The
//! game does not record which profile it has loaded, so the guard derives
//! it from what the game writes:
//! - at arming, the designated slot is resolved through `dd-save`'s
//!   `ProfileSelector` (which refuses `profile_0` by id and by resolved
//!   path); `profile_0` is refused here too, with no opt-in;
//! - the size and modification time of every file in every `profile_*`
//!   folder of the save folder is recorded;
//! - every check rescans: any change outside the designated slot (any
//!   write to `profile_0` included) is a **violation** and latches the
//!   stop; until the game has written the designated slot at least once
//!   since arming (dungeon load writes `persist.map/raid/roster`
//!   [reported, E3]) the guard is not ready.
//!
//! Read-only: metadata only, no file is opened. Which files the game
//! touches on slot load is still an experiment on the user's PC (rule 8,
//! `docs/phase0-recon.md`).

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

/// Size and modification time of one file.
type Stamp = (u64, Option<SystemTime>);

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
    remote: PathBuf,
    designated: String,
    designated_path: PathBuf,
    baseline: BTreeMap<(String, String), Stamp>,
    written: bool,
}

fn is_profile_like(name: &str) -> bool {
    name.get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("profile_"))
}

/// Every file of every `profile_*` folder (by folder and file name).
fn scan(remote: &Path) -> std::io::Result<BTreeMap<(String, String), Stamp>> {
    let mut out = BTreeMap::new();
    for entry in std::fs::read_dir(remote)? {
        let entry = entry?;
        let dir_name = entry.file_name().to_string_lossy().into_owned();
        if !is_profile_like(&dir_name) || !entry.file_type()?.is_dir() {
            continue;
        }
        for file in std::fs::read_dir(entry.path())? {
            let file = file?;
            let meta = file.metadata()?;
            if !meta.is_file() {
                continue;
            }
            out.insert(
                (
                    dir_name.clone(),
                    file.file_name().to_string_lossy().into_owned(),
                ),
                (meta.len(), meta.modified().ok()),
            );
        }
    }
    Ok(out)
}

impl TestSlotGuard {
    /// Designates `slot` inside the save folder `remote` (already found).
    pub(crate) fn arm_at(remote: &Path, slot: ProfileId) -> Result<Self, SlotError> {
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
        let baseline = scan(&remote).map_err(SlotError::Io)?;
        Ok(TestSlotGuard {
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
        let now = match scan(&self.remote) {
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
    pub fn arm(&self, config: &SteamConfig, slot: ProfileId) -> Result<(), SlotError> {
        if slot.is_zero() {
            return Err(SlotError::ProfileZero);
        }
        let detection = detect_system(config);
        let remote = detection
            .account()
            .and_then(|a| a.remote_dir.clone())
            .ok_or(SlotError::NoSaveFolder)?;
        let guard = TestSlotGuard::arm_at(&remote, slot)?;
        self.env.arm_slot(Some(guard));
        Ok(())
    }

    /// No test slot: preconditions fail.
    pub fn disarm(&self) {
        self.env.arm_slot(None);
    }
}
