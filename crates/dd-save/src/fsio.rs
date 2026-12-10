//! The only place in this crate that touches the file system.
//!
//! Everything here is read-only: files are opened with `read(true)` alone and
//! directories are only listed. There is deliberately no function that creates,
//! writes, renames or deletes anything. The `tests/read_only_by_construction.rs`
//! test scans the crate sources and fails if another module uses `std::fs`
//! directly or if any file-system mutation API appears anywhere in `src/`.
//!
//! [`ensure_read_only`] is the hard guard for callers that model an operation
//! as an [`FsOp`] first (for example a future "restore a backup" feature): it
//! refuses every operation except reads.

use std::fmt;
use std::fs::OpenOptions;
use std::io::{self, Read};
use std::path::Path;
use std::time::SystemTime;

/// Upper bound for a save file read into memory. Real saves are well under
/// 2 MiB; the bound only protects against reading a huge file by mistake.
pub const MAX_SAVE_BYTES: u64 = 32 * 1024 * 1024;

/// A file-system operation, for the write guard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FsOp {
    /// Open an existing file for reading.
    Read,
    /// List a directory.
    List,
    /// Read metadata (size, modification time).
    Stat,
    /// Create a file.
    Create,
    /// Write or append to a file.
    Write,
    /// Truncate or replace a file.
    Truncate,
    /// Delete a file or directory.
    Delete,
    /// Rename or move.
    Rename,
    /// Create a directory.
    CreateDir,
    /// Change permissions or attributes.
    SetAttributes,
}

/// Returned when a write-like operation is attempted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteRefused {
    /// The refused operation.
    pub op: FsOp,
}

impl fmt::Display for WriteRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "dd-save is read-only: refusing {:?}", self.op)
    }
}

impl std::error::Error for WriteRefused {}

/// Hard guard: `Ok` for reads, listing and metadata; an error for everything
/// else, always, with no override.
pub fn ensure_read_only(op: FsOp) -> Result<(), WriteRefused> {
    match op {
        FsOp::Read | FsOp::List | FsOp::Stat => Ok(()),
        other => Err(WriteRefused { op: other }),
    }
}

/// Read a whole file into memory through a read-only handle.
///
/// Errors with `InvalidData` if the file is larger than [`MAX_SAVE_BYTES`].
pub fn read_file(path: &Path) -> io::Result<Vec<u8>> {
    ensure_read_only(FsOp::Read).map_err(io::Error::other)?;
    let file = OpenOptions::new().read(true).open(path)?;
    let mut data = Vec::new();
    file.take(MAX_SAVE_BYTES + 1).read_to_end(&mut data)?;
    if data.len() as u64 > MAX_SAVE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "file larger than the save size limit",
        ));
    }
    Ok(data)
}

/// Read a whole file as UTF-8 text (Steam `.vdf`/`.acf` files).
pub fn read_text(path: &Path) -> io::Result<String> {
    let bytes = read_file(path)?;
    // Steam writes UTF-8; tolerate stray bytes in labels instead of failing.
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// One directory entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntryInfo {
    /// File or directory name (no parent path).
    pub name: String,
    /// Whether the entry is a directory (symlinks are followed).
    pub is_dir: bool,
    /// Size in bytes (0 for directories).
    pub len: u64,
    /// Last modification time, if the platform provides it.
    pub modified: Option<SystemTime>,
}

/// List a directory (names that are not valid UTF-8 are skipped).
pub fn list_dir(path: &Path) -> io::Result<Vec<DirEntryInfo>> {
    ensure_read_only(FsOp::List).map_err(io::Error::other)?;
    let mut out = Vec::new();
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        // An entry can vanish between listing and stat (the game rewrites
        // files); skip it rather than fail the whole listing.
        let Ok(meta) = std::fs::metadata(entry.path()) else {
            continue;
        };
        out.push(DirEntryInfo {
            name,
            is_dir: meta.is_dir(),
            len: if meta.is_dir() { 0 } else { meta.len() },
            modified: meta.modified().ok(),
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// The canonical form of `path` (symlinks and junctions resolved). Used only
/// to check where a path really points; the error tells "does not exist"
/// from "exists but cannot be resolved".
pub fn canonicalize_io(path: &Path) -> io::Result<std::path::PathBuf> {
    std::fs::canonicalize(path)
}

/// Whether `path` is an existing directory.
pub fn is_dir(path: &Path) -> bool {
    std::fs::metadata(path).map(|m| m.is_dir()).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_allows_reads_and_refuses_everything_else() {
        for op in [FsOp::Read, FsOp::List, FsOp::Stat] {
            assert!(ensure_read_only(op).is_ok(), "{op:?}");
        }
        for op in [
            FsOp::Create,
            FsOp::Write,
            FsOp::Truncate,
            FsOp::Delete,
            FsOp::Rename,
            FsOp::CreateDir,
            FsOp::SetAttributes,
        ] {
            assert_eq!(ensure_read_only(op), Err(WriteRefused { op }));
        }
    }

    #[test]
    fn reading_a_missing_file_is_an_error_not_a_panic() {
        let err = read_file(Path::new("/definitely/not/here/persist.raid.json")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }
}
