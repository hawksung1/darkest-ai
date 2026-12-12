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

/// Why a file was refused at the handle level (review 2026-12-12 B-1): it is
/// (Project rule, CLAUDE.md rule 1 / D-064: other slots are never opened or
/// read for contents; the only exception is the names-and-times listing in
/// `dd_app::slot_quiet`.)
///
/// a link or reparse point, has more than one hard link, or its final path
/// leads into `profile_0`. A path check on the folder cannot see any of
/// these, so they are checked on the opened handle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkRefused(pub &'static str);

impl fmt::Display for LinkRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "save file refused: {}", self.0)
    }
}

impl std::error::Error for LinkRefused {}

/// Whether `e` is a [`LinkRefused`] refusal (never retried).
pub fn is_link_refusal(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|inner| inner.is::<LinkRefused>())
}

fn refuse(why: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, LinkRefused(why))
}

/// Opens `path` read-only without following a final link: `O_NOFOLLOW` on
/// Unix, `FILE_FLAG_OPEN_REPARSE_POINT` on Windows (the link itself is
/// opened and then refused by [`check_handle`]).
fn open_no_follow(path: &Path) -> io::Result<std::fs::File> {
    let mut o = OpenOptions::new();
    o.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT
        o.custom_flags(0x0020_0000);
    }
    match o.open(path) {
        // O_NOFOLLOW on a link fails with ELOOP.
        #[cfg(unix)]
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => Err(refuse("the file is a link")),
        other => other,
    }
}

/// Handle-level checks: a regular file, exactly one hard link, not a
/// reparse point, and (Windows) a final path that does not lead into
/// `profile_0` unless `allow_profile_0` was passed explicitly by the caller
/// (only the test-only `ProfileSelector::allow_profile_0`; never inferred
/// from the path text).
#[cfg_attr(not(windows), allow(unused_variables))]
fn check_handle(file: &std::fs::File, allow_profile_0: bool) -> io::Result<()> {
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(refuse("not a regular file"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return Err(refuse("the file has more than one hard link"));
        }
    }
    #[cfg(windows)]
    {
        let (links, attrs, final_path) = win_handle::info(file)?;
        // FILE_ATTRIBUTE_REPARSE_POINT
        if attrs & 0x400 != 0 {
            return Err(refuse("the file is a link or reparse point"));
        }
        if links != 1 {
            return Err(refuse("the file has more than one hard link"));
        }
        if !allow_profile_0 && crate::folder::path_mentions_profile_zero(Path::new(&final_path)) {
            return Err(refuse("the file's final path is in profile_0"));
        }
    }
    Ok(())
}

/// Windows handle queries (type-checked on Linux with `win32-typecheck`).
#[cfg(any(windows, feature = "win32-typecheck"))]
#[cfg_attr(not(windows), allow(dead_code))]
mod win_handle {
    use std::io;

    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_NAME_NORMALIZED, GetFileInformationByHandle,
        GetFinalPathNameByHandleW,
    };

    /// (number of links, attributes, final path) of an open file.
    #[cfg(windows)]
    pub fn info(file: &std::fs::File) -> io::Result<(u32, u32, String)> {
        use std::os::windows::io::AsRawHandle;
        info_raw(file.as_raw_handle() as HANDLE)
    }

    pub fn info_raw(h: HANDLE) -> io::Result<(u32, u32, String)> {
        // SAFETY: `h` is an open file handle owned by the caller; both calls
        // only read its metadata into our buffers.
        unsafe {
            let mut bi: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
            if GetFileInformationByHandle(h, &mut bi) == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut buf = vec![0u16; 1024];
            let n = GetFinalPathNameByHandleW(
                h,
                buf.as_mut_ptr(),
                buf.len() as u32,
                FILE_NAME_NORMALIZED,
            );
            if n == 0 || n as usize >= buf.len() {
                return Err(io::Error::last_os_error());
            }
            Ok((
                bi.nNumberOfLinks,
                bi.dwFileAttributes,
                String::from_utf16_lossy(&buf[..n as usize]),
            ))
        }
    }
}

/// Read a whole save file through a read-only handle that refuses links,
/// reparse points, hard-linked files and (Windows) final paths in
/// `profile_0`; see [`LinkRefused`].
///
/// Errors with `InvalidData` if the file is larger than [`MAX_SAVE_BYTES`].
pub fn read_file(path: &Path) -> io::Result<Vec<u8>> {
    read_file_with(path, false)
}

/// [`read_file`] with an explicit `profile_0` opt-in for the final-path
/// check (Windows). Links, reparse points and hard links are refused
/// either way.
pub fn read_file_with(path: &Path, allow_profile_0: bool) -> io::Result<Vec<u8>> {
    ensure_read_only(FsOp::Read).map_err(io::Error::other)?;
    let file = open_no_follow(path)?;
    check_handle(&file, allow_profile_0)?;
    read_capped(file)
}

fn read_capped(file: std::fs::File) -> io::Result<Vec<u8>> {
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

/// Read a whole file as UTF-8 text (Steam `.vdf`/`.acf` files). Steam's
/// own files are not saves: links are followed here.
///
/// A file another program holds open for a moment (an antivirus scan of a
/// file Steam just wrote; Windows sharing violation or "access denied") is
/// retried twice, 50 ms apart (CI showed `detect` missing the game folder
/// once in a while on Windows runners).
pub fn read_text(path: &Path) -> io::Result<String> {
    ensure_read_only(FsOp::Read).map_err(io::Error::other)?;
    let mut tries = 0;
    let file = loop {
        match OpenOptions::new().read(true).open(path) {
            Ok(f) => break f,
            Err(e) if tries < 2 && is_transient_open_error(&e) => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(e) => return Err(e),
        }
    };
    let bytes = read_capped(file)?;
    // Steam writes UTF-8; tolerate stray bytes in labels instead of failing.
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Sharing violation / lock violation (Windows 32/33) or access denied:
/// worth one more try for a file someone else has open for a moment.
fn is_transient_open_error(e: &io::Error) -> bool {
    matches!(e.raw_os_error(), Some(32 | 33)) || e.kind() == io::ErrorKind::PermissionDenied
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
