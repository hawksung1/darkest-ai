//! The watcher against a real directory (inotify on Linux, ReadDirectoryChangesW
//! on Windows). The test itself writes into a scratch folder in the system temp
//! directory; the crate under test only observes.

mod common;

use std::fs;
use std::thread::sleep;
use std::time::{Duration, Instant};

use dd_save::{ChangeKind, ProfileSelector, SaveFolder, SaveKind, SaveWatcher};

fn collect(watcher: &mut SaveWatcher, want: usize, within: Duration) -> Vec<dd_save::SaveChange> {
    let deadline = Instant::now() + within;
    let mut got = Vec::new();
    while got.len() < want && Instant::now() < deadline {
        got.extend(watcher.next_changes(Duration::from_millis(100)).unwrap());
    }
    got
}

#[test]
fn reports_each_changed_save_once_with_monotonic_times() {
    let root = common::scratch_dir("watch");
    let profile = root.join("profile_7");
    fs::create_dir_all(&profile).unwrap();
    let folder = SaveFolder::open(&profile, &ProfileSelector::new()).unwrap();

    let mut watcher = SaveWatcher::new(&folder, Duration::from_millis(60)).unwrap();
    let epoch = watcher.epoch();

    // A burst of writes to one file, then another file, plus a file we do not care about.
    for i in 0..3 {
        fs::write(profile.join("persist.raid.json"), format!("burst {i}")).unwrap();
        sleep(Duration::from_millis(5));
    }
    sleep(Duration::from_millis(30));
    fs::write(profile.join("persist.map.json"), b"x").unwrap();
    fs::write(profile.join("novelty_tracker.json"), b"x").unwrap();
    fs::write(profile.join("persist.raid.json.tmp"), b"x").unwrap();

    let changes = collect(&mut watcher, 2, Duration::from_secs(5));
    let names: Vec<_> = changes.iter().map(|c| c.file.as_str()).collect();
    assert_eq!(
        names,
        ["persist.raid.json", "persist.map.json"],
        "{changes:?}"
    );
    assert_eq!(changes[0].kind, SaveKind::Raid);
    assert!(changes[0].raw_events >= 3, "burst merged: {:?}", changes[0]);
    assert!(changes.iter().all(|c| c.change == ChangeKind::Written));
    // Monotonic: first events ordered, last >= first, offsets from the epoch.
    assert!(changes[0].first_event <= changes[1].first_event);
    for c in &changes {
        assert!(c.last_event >= c.first_event);
        assert!(c.first_event >= epoch);
    }
    assert!(changes[0].first_event_since(epoch) < Duration::from_secs(5));
    // The burst on the raid file lasted at least the 3 writes' spacing.
    assert!(
        changes[0].last_event.duration_since(changes[0].first_event) >= Duration::from_millis(5)
    );

    // Nothing else is pending.
    assert!(
        watcher
            .next_changes(Duration::from_millis(250))
            .unwrap()
            .is_empty()
    );

    // A later write is a new change; removal is reported as such.
    fs::write(profile.join("persist.map.json"), b"y").unwrap();
    let again = collect(&mut watcher, 1, Duration::from_secs(5));
    assert_eq!(again.len(), 1);
    assert!(again[0].first_event > changes[1].last_event);
    fs::remove_file(profile.join("persist.map.json")).unwrap();
    let removed = collect(&mut watcher, 1, Duration::from_secs(5));
    assert_eq!(removed[0].change, ChangeKind::Removed);

    drop(watcher);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn reading_a_save_does_not_look_like_a_change() {
    let root = common::scratch_dir("watch-read");
    let profile = root.join("profile_8");
    fs::create_dir_all(&profile).unwrap();
    fs::copy(
        common::fixture_path("profile1", "persist.game.json"),
        profile.join("persist.game.json"),
    )
    .unwrap();
    let folder = SaveFolder::open(&profile, &ProfileSelector::new()).unwrap();
    let mut watcher = SaveWatcher::new(&folder, Duration::from_millis(40)).unwrap();
    // Decode through the public API (opens and closes the file for reading).
    folder.load(&SaveKind::Game).unwrap();
    assert!(
        watcher
            .next_changes(Duration::from_millis(300))
            .unwrap()
            .is_empty()
    );
    drop(watcher);
    fs::remove_dir_all(&root).unwrap();
}
