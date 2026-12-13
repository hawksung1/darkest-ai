//! Shared helpers for the integration tests. Not every test file uses every
//! helper.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

use dd_save::Document;

/// `tests/fixtures/upstream`: the save files of robojumper/DarkestDungeonSaveEditor
/// (see `tests/fixtures/upstream/ATTRIBUTION.md`).
pub fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/upstream")
}

/// Every fixture file (`<set>/<file>`), sorted.
pub fn all_fixture_files() -> Vec<PathBuf> {
    let mut files = Vec::new();
    for set in fs::read_dir(fixtures_dir()).unwrap() {
        let set = set.unwrap().path();
        if set.is_dir() {
            for file in fs::read_dir(&set).unwrap() {
                files.push(file.unwrap().path());
            }
        }
    }
    files.sort();
    files
}

/// Path of one fixture, `set` being the folder name.
pub fn fixture_path(set: &str, file: &str) -> PathBuf {
    fixtures_dir().join(set).join(file)
}

/// Decode one fixture.
pub fn fixture(set: &str, file: &str) -> Document {
    Document::read(&fixture_path(set, file)).unwrap_or_else(|e| panic!("{set}/{file}: {e}"))
}

/// A unique scratch directory under the system temp dir (tests only; never a
/// game or save folder). Unique per process (pid), per call (atomic counter)
/// and by time; a clock with a coarse tick (Windows CI) gave two parallel
/// tests the same name, and one test's cleanup then deleted the other's tree
/// ("path not found", "game not found" flakes). `create_dir` (not `_all`)
/// fails loudly if the directory already exists.
pub fn scratch_dir(label: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "dd-save-test-{label}-{}-{n}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    fs::create_dir(&dir).unwrap_or_else(|e| panic!("scratch dir {dir:?}: {e}"));
    dir
}

/// Removes a scratch tree, retrying 3 times 100 ms apart: on Windows a
/// scanner can hold a handle briefly ("Access is denied", CI flake). The
/// assertions of a test are what it checks; a tree that still cannot be
/// removed is left in the temp folder.
#[allow(dead_code)]
pub fn cleanup(root: &Path) {
    for _ in 0..3 {
        if fs::remove_dir_all(root).is_ok() || !root.exists() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Runs a setup file operation, retrying up to 5 times 100 ms apart when
/// Windows reports the file busy (sharing violation 32, lock violation 33,
/// or access denied: a scanner holding a file the test just wrote). Any
/// other error, or the last try's error, panics with the operation name.
#[allow(dead_code)]
pub fn retry_io<T>(what: &str, mut op: impl FnMut() -> std::io::Result<T>) -> T {
    let mut last = None;
    for _ in 0..5 {
        match op() {
            Ok(v) => return v,
            Err(e)
                if matches!(e.raw_os_error(), Some(32 | 33))
                    || e.kind() == std::io::ErrorKind::PermissionDenied =>
            {
                last = Some(e);
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(e) => panic!("{what}: {e}"),
        }
    }
    panic!("{what}: {:?}", last)
}
