//! D-064: are the other save slots quiet?
//!
//! The ONLY place in the project that lists folders of save slots other than
//! the watched spare slot (CI keeps `read_dir` in dd-app and dd-ui to this
//! file, plus dd-ui's test-only lister). It reads directory entry names and
//! modification times only, never sizes or file contents, and opens nothing
//! for reading. Used by dd-advisor's first-click gate: the game must not
//! have written any other slot (`profile_0`, the user's real campaign, or
//! any other campaign) since the advisor started.
//!
//! [`GuardLister`] is the same listing handed to the Actuator's test-slot
//! guard (`dd_ui::control::SlotLister`, security review B2 of PR #86): it
//! is the only way that guard learns what the game wrote, it lists names
//! and modification times only, and it refuses at or after the D-064
//! expiry ([`D064_EXPIRES_MS`], the same instant as the gates of
//! `main.rs`; a test pins the equality), so the guard denies from then on
//! unless D-064 is renewed and this constant moved.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// D-064 listing exception expiry: 2026-12-26 00:00 KST (unix ms). The
/// same value as `FIRST_CLICK_EXPIRES_MS` in `main.rs`.
pub const D064_EXPIRES_MS: u128 = 1_798_210_800_000;

fn mtime_ms(t: std::io::Result<SystemTime>) -> Option<u128> {
    t.ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_millis())
}

/// One slot folder is quiet when its own modification time and every
/// entry's modification time are older than `since_ms`, and it has no raid
/// file (`persist.raid.json`: an expedition in progress). Fails closed on any
/// error.
#[allow(clippy::disallowed_methods)] // the one allowed listing (D-064)
fn slot_folder_quiet(dir: &Path, since_ms: u128) -> bool {
    let Some(own) = std::fs::metadata(dir)
        .ok()
        .and_then(|m| mtime_ms(m.modified()))
    else {
        return false;
    };
    if own >= since_ms {
        return false;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    for e in entries {
        let Ok(e) = e else { return false };
        if e.file_name()
            .to_string_lossy()
            .eq_ignore_ascii_case("persist.raid.json")
        {
            return false;
        }
        let Some(m) = e.metadata().ok().and_then(|m| mtime_ms(m.modified())) else {
            return false;
        };
        if m >= since_ms {
            return false;
        }
    }
    true
}

/// D-065: the watched slot itself is idle: its folder's and every entry's
/// modification time are older than `since_ms` (the game has not written
/// it since the advisor started, as when it waits for a first action). Its
/// raid file is expected and allowed. Names and times only; fails closed.
#[allow(clippy::disallowed_methods)] // the one allowed listing (D-064)
pub fn watched_slot_idle(dir: &Path, since_ms: u128) -> bool {
    let Some(own) = std::fs::metadata(dir)
        .ok()
        .and_then(|m| mtime_ms(m.modified()))
    else {
        return false;
    };
    if own >= since_ms {
        return false;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    for e in entries {
        let Ok(e) = e else { return false };
        let Some(m) = e.metadata().ok().and_then(|m| mtime_ms(m.modified())) else {
            return false;
        };
        if m >= since_ms {
            return false;
        }
    }
    true
}

/// Every `profile_N` folder under `remote_dir` other than `watched`
/// (a folder name like `profile_1`) is quiet (see [`slot_folder_quiet`]),
/// and `profile_0` exists (a missing `profile_0` fails closed: the folder
/// layout is not the one the gate was designed for). Fails closed on any
/// listing error.
#[allow(clippy::disallowed_methods)] // the one allowed listing (D-064)
pub fn other_slots_quiet(remote_dir: &Path, watched: &str, since_ms: u128) -> bool {
    let Ok(entries) = std::fs::read_dir(remote_dir) else {
        return false;
    };
    let mut saw_zero = false;
    for e in entries {
        let Ok(e) = e else { return false };
        let name = e.file_name().to_string_lossy().to_ascii_lowercase();
        if !name.starts_with("profile_") || name == watched.to_ascii_lowercase() {
            continue;
        }
        if name == "profile_0" {
            saw_zero = true;
        }
        if !slot_folder_quiet(&e.path(), since_ms) {
            return false;
        }
    }
    saw_zero
}

/// Entry names and modification times of every `profile_*` folder
/// directly inside `remote_dir` (the folder's own time under the entry
/// name `"."`), for the test-slot guard. Never sizes, never contents; no
/// file is opened. Refused (`Err`) at or after [`D064_EXPIRES_MS`] and on
/// any listing or metadata error (fail closed). `profile_0` is listed
/// exactly as [`other_slots_quiet`] lists it (names and times), nothing
/// more.
#[allow(clippy::disallowed_methods)] // the one allowed listing (D-064)
pub fn guard_stamps(
    remote_dir: &Path,
    now_ms: u128,
) -> std::io::Result<BTreeMap<(String, String), Option<SystemTime>>> {
    if now_ms >= D064_EXPIRES_MS {
        return Err(std::io::Error::other(
            "the D-064 slot listing exception has expired",
        ));
    }
    let mut out = BTreeMap::new();
    for entry in std::fs::read_dir(remote_dir)? {
        let entry = entry?;
        let dir_name = entry.file_name().to_string_lossy().into_owned();
        if !dir_name.to_ascii_lowercase().starts_with("profile_") || !entry.file_type()?.is_dir() {
            continue;
        }
        out.insert(
            (dir_name.clone(), ".".to_string()),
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

/// The test-slot guard's lister: [`guard_stamps`] with the system clock.
#[derive(Debug, Default, Clone, Copy)]
pub struct GuardLister;

impl dd_ui::control::SlotLister for GuardLister {
    fn list(&self, remote: &Path) -> std::io::Result<dd_ui::control::SlotStamps> {
        guard_stamps(remote, mtime_ms(Ok(SystemTime::now())).unwrap_or(u128::MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn now_ms() -> u128 {
        mtime_ms(Ok(SystemTime::now())).unwrap()
    }

    fn tree(tag: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("dd-app-slots-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for p in ["profile_0", "profile_1", "profile_9"] {
            fs::create_dir_all(root.join(p)).unwrap();
            fs::write(root.join(p).join("persist.game.json"), b"x").unwrap();
        }
        root
    }

    #[test]
    fn quiet_only_when_every_other_slot_is_old_and_without_a_raid_file() {
        let root = tree("a");
        let later = now_ms() + 60_000;
        assert!(other_slots_quiet(&root, "profile_1", later));
        // Changed since the start: profile_0 entry, another campaign's entry.
        assert!(!other_slots_quiet(&root, "profile_1", 0));
        // The watched slot itself may change (it is skipped).
        fs::write(root.join("profile_1").join("persist.raid.json"), b"x").unwrap();
        assert!(other_slots_quiet(&root, "profile_1", later));
        // A raid file in profile_0 or in another campaign.
        fs::write(root.join("profile_0").join("persist.raid.json"), b"x").unwrap();
        assert!(!other_slots_quiet(&root, "profile_1", later));
        fs::remove_file(root.join("profile_0").join("persist.raid.json")).unwrap();
        fs::write(root.join("profile_9").join("persist.raid.json"), b"x").unwrap();
        assert!(!other_slots_quiet(&root, "profile_1", later));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_changed_after_the_start_is_not_quiet() {
        let root = tree("b");
        // The start: just after everything in the tree was written.
        let newest = ["profile_0", "profile_1", "profile_9"]
            .iter()
            .flat_map(|p| {
                let d = root.join(p);
                [d.clone(), d.join("persist.game.json")]
            })
            .filter_map(|p| mtime_ms(fs::metadata(p).and_then(|m| m.modified())))
            .max()
            .unwrap();
        let start = newest + 1;
        assert!(other_slots_quiet(&root, "profile_1", start));
        std::thread::sleep(std::time::Duration::from_millis(50));
        // A new entry in profile_9 after `start` changes its mtime and adds
        // a new entry time.
        fs::write(root.join("profile_9").join("persist.estate.json"), b"x").unwrap();
        assert!(!other_slots_quiet(&root, "profile_1", start));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_watched_slot_is_idle_only_while_nothing_in_it_changed() {
        let root = tree("d");
        let p1 = root.join("profile_1");
        fs::write(p1.join("persist.raid.json"), b"x").unwrap();
        let newest = [
            p1.clone(),
            p1.join("persist.game.json"),
            p1.join("persist.raid.json"),
        ]
        .iter()
        .filter_map(|p| mtime_ms(fs::metadata(p).and_then(|m| m.modified())))
        .max()
        .unwrap();
        let start = newest + 1;
        // A raid file is fine; nothing changed since the start.
        assert!(watched_slot_idle(&p1, start));
        std::thread::sleep(std::time::Duration::from_millis(50));
        // The game writes the raid file again: no longer idle.
        fs::write(p1.join("persist.raid.json"), b"y").unwrap();
        assert!(!watched_slot_idle(&p1, start));
        assert!(!watched_slot_idle(&root.join("profile_7"), start));
        let _ = fs::remove_dir_all(&root);
    }

    /// Sets a folder's modification time (the folder itself, not an entry).
    fn touch_dir(dir: &Path, t: SystemTime) {
        #[cfg(windows)]
        let f = {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_WRITE_ATTRIBUTES, FILE_FLAG_BACKUP_SEMANTICS (directories).
            fs::OpenOptions::new()
                .access_mode(0x100)
                .custom_flags(0x0200_0000)
                .open(dir)
                .unwrap()
        };
        #[cfg(not(windows))]
        let f = fs::File::open(dir).unwrap();
        f.set_modified(t).unwrap();
    }

    #[allow(clippy::disallowed_methods)] // test helper in the allowed module
    fn start_after(dir: &Path) -> u128 {
        let mut newest = mtime_ms(fs::metadata(dir).and_then(|m| m.modified())).unwrap();
        for e in fs::read_dir(dir).unwrap() {
            let e = e.unwrap();
            newest = newest.max(mtime_ms(e.metadata().and_then(|m| m.modified())).unwrap());
        }
        newest + 1
    }

    #[test]
    fn watched_slot_changes_by_added_or_deleted_entries_or_folder_time() {
        let root = tree("e");
        let p1 = root.join("profile_1");
        fs::write(p1.join("persist.raid.json"), b"x").unwrap();
        // Only an entry added.
        let start = start_after(&p1);
        assert!(watched_slot_idle(&p1, start));
        std::thread::sleep(std::time::Duration::from_millis(50));
        fs::write(p1.join("persist.extra.json"), b"x").unwrap();
        assert!(!watched_slot_idle(&p1, start));
        // Only an entry deleted (changes the folder's own time).
        let start = start_after(&p1);
        assert!(watched_slot_idle(&p1, start));
        std::thread::sleep(std::time::Duration::from_millis(50));
        fs::remove_file(p1.join("persist.extra.json")).unwrap();
        assert!(!watched_slot_idle(&p1, start));
        // Only the folder's own time changed (entries untouched).
        let start = start_after(&p1);
        assert!(watched_slot_idle(&p1, start));
        touch_dir(&p1, SystemTime::now() + std::time::Duration::from_secs(5));
        assert!(!watched_slot_idle(&p1, start));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_profile_zero_or_an_unreadable_root_fails_closed() {
        let root = tree("c");
        let later = now_ms() + 60_000;
        fs::remove_dir_all(root.join("profile_0")).unwrap();
        assert!(!other_slots_quiet(&root, "profile_1", later));
        assert!(!other_slots_quiet(&root.join("nope"), "profile_1", later));
        let file = root.join("a_file");
        fs::write(&file, b"x").unwrap();
        assert!(!other_slots_quiet(&file, "profile_1", later));
        let _ = fs::remove_dir_all(&root);
    }

    /// Security review B2 (PR #86): the guard's listing is names and
    /// modification times only, covers every profile folder like the
    /// quiet check, and is refused at the D-064 expiry (no listing at all).
    #[test]
    fn the_guard_listing_is_names_and_times_and_stops_at_the_d064_expiry() {
        let root = tree("g");
        let before = D064_EXPIRES_MS - 1;
        let stamps = guard_stamps(&root, before).unwrap();
        for p in ["profile_0", "profile_1", "profile_9"] {
            assert!(
                stamps.contains_key(&(p.to_string(), ".".to_string())),
                "{p}"
            );
            assert!(
                stamps.contains_key(&(p.to_string(), "persist.game.json".to_string())),
                "{p}"
            );
        }
        assert_eq!(stamps.len(), 6);
        // At and after the expiry: nothing is listed, whatever the folder.
        assert!(guard_stamps(&root, D064_EXPIRES_MS).is_err());
        assert!(guard_stamps(&root, D064_EXPIRES_MS + 86_400_000).is_err());
        assert!(guard_stamps(&root.join("missing"), before).is_err());
        // A rewrite of an entry changes its time only (not read, no size).
        std::thread::sleep(std::time::Duration::from_millis(30));
        fs::write(root.join("profile_0").join("persist.game.json"), b"y").unwrap();
        let after = guard_stamps(&root, before).unwrap();
        let k = ("profile_0".to_string(), "persist.game.json".to_string());
        assert_ne!(stamps[&k], after[&k]);
        // The expiry is the one of the gates in main.rs.
        assert_eq!(D064_EXPIRES_MS, 1_798_210_800_000);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_guard_lister_uses_the_clock_and_the_expiry() {
        use dd_ui::control::SlotLister;
        let root = tree("h");
        // Today (before the expiry on this clock only while the trial runs):
        // the lister agrees with guard_stamps for the current time.
        let now = mtime_ms(Ok(SystemTime::now())).unwrap();
        assert_eq!(
            GuardLister.list(&root).is_ok(),
            now < D064_EXPIRES_MS,
            "the lister is open exactly before the expiry"
        );
        let _ = fs::remove_dir_all(&root);
    }
}
