//! Test-only [`SlotLister`]: the one `read_dir` of this crate (CI exempts
//! exactly this file). It lists entry names and modification times of every
//! `profile_*` folder, like `dd_app::slot_quiet::GuardLister`, with an
//! injectable expiry so the fail-closed path is testable. Compiled for
//! tests only; the shipped guard never lists anything itself.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::slot::{SlotLister, SlotStamps};

/// Lists with the file system; `expired` makes every call fail (the
/// D-064 expiry), `calls` counts the listings.
#[derive(Debug, Default)]
pub(crate) struct FsLister {
    pub expired: AtomicBool,
    pub calls: AtomicUsize,
}

impl SlotLister for FsLister {
    #[allow(clippy::disallowed_methods)] // the one test listing (CI-exempt file)
    fn list(&self, remote: &Path) -> std::io::Result<SlotStamps> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.expired.load(Ordering::SeqCst) {
            return Err(std::io::Error::other("D-064 listing expired"));
        }
        let mut out = SlotStamps::new();
        for entry in std::fs::read_dir(remote)? {
            let entry = entry?;
            let dir_name = entry.file_name().to_string_lossy().into_owned();
            if !dir_name.to_ascii_lowercase().starts_with("profile_")
                || !entry.file_type()?.is_dir()
            {
                continue;
            }
            out.insert(
                (dir_name.clone(), ".".into()),
                std::fs::metadata(entry.path())?.modified().ok(),
            );
            for file in std::fs::read_dir(entry.path())? {
                let file = file?;
                out.insert(
                    (
                        dir_name.clone(),
                        file.file_name().to_string_lossy().into_owned(),
                    ),
                    file.metadata()?.modified().ok(),
                );
            }
        }
        Ok(out)
    }
}
