//! Folder handling and Steam detection against a real (scratch) directory tree.

mod common;

use std::fs;
use std::path::PathBuf;

use dd_save::steam::{NoRegistry, RealFs, SteamConfig, detect};
use dd_save::{FolderError, ProfileId, ProfileSelector, SaveFolder, SaveKind};

fn build_tree() -> PathBuf {
    let root = common::scratch_dir("steam");
    let steam = root.join("Steam");
    let remote = steam.join("userdata/4242/262060/remote");
    for p in ["profile_0", "profile_1"] {
        fs::create_dir_all(remote.join(p)).unwrap();
    }
    fs::create_dir_all(steam.join("steamapps/common/DarkestDungeon")).unwrap();
    common::retry_io("write the app manifest", || {
        fs::write(
            steam.join("steamapps/appmanifest_262060.acf"),
            r#""AppState" { "appid" "262060" "installdir" "DarkestDungeon" }"#,
        )
    });
    let vdf = format!(
        r#""libraryfolders" {{ "0" {{ "path" "{}" "apps" {{ "262060" "1" }} }} }}"#,
        steam.to_string_lossy().replace('\\', "\\\\")
    );
    common::retry_io("write libraryfolders.vdf", || {
        fs::write(steam.join("steamapps/libraryfolders.vdf"), &vdf)
    });
    // A save in each profile.
    for p in ["profile_0", "profile_1"] {
        let (from, to) = (
            common::fixture_path("profile1", "persist.game.json"),
            remote.join(p).join("persist.game.json"),
        );
        common::retry_io("copy the fixture save", || fs::copy(&from, &to));
    }
    root
}

#[test]
fn detects_a_real_tree_and_opens_only_the_selected_non_zero_profile() {
    let root = build_tree();
    let steam = root.join("Steam");
    let config = SteamConfig {
        steam_root: Some(steam.clone()),
        ..SteamConfig::default()
    };
    let found = detect(&config, &RealFs, &NoRegistry, &[]);
    assert_eq!(found.steam_root.as_deref(), Some(steam.as_path()));
    assert_eq!(
        found.game_dir.as_deref(),
        Some(steam.join("steamapps/common/DarkestDungeon").as_path()),
        "notes: {:?}",
        found.notes
    );
    let ids: Vec<u8> = found.profiles().iter().map(|p| p.id().0).collect();
    assert_eq!(ids, [0, 1]);

    let selector = ProfileSelector::new();
    assert!(matches!(
        selector.open(found.profiles(), ProfileId(0)),
        Err(FolderError::ProfileZeroRefused)
    ));
    let folder = selector.open(found.profiles(), ProfileId(1)).unwrap();
    assert_eq!(folder.profile(), Some(ProfileId(1)));
    let listing = folder.list().unwrap();
    assert_eq!(listing.len(), 1);
    assert_eq!(listing[0].kind, SaveKind::Game);
    assert!(listing[0].len > 0);

    let game = folder.load(&SaveKind::Game).unwrap();
    assert!(game.get(&["inraid"]).is_some());
    // A file that is not there is an error, not an empty document.
    assert!(folder.load(&SaveKind::Raid).is_err());

    // The manual override path also refuses profile_0.
    let zero = steam.join("userdata/4242/262060/remote/profile_0");
    assert!(SaveFolder::open(&zero, &selector).is_err());
    common::cleanup(&root);
}

#[test]
fn a_remote_dir_override_skips_steam_detection() {
    let root = build_tree();
    let remote = root.join("Steam/userdata/4242/262060/remote");
    let config = SteamConfig {
        remote_dir: Some(remote.clone()),
        steam_root: Some(root.join("nowhere")),
        ..SteamConfig::default()
    };
    let found = detect(&config, &RealFs, &NoRegistry, &[]);
    let ids: Vec<u8> = found.profiles().iter().map(|p| p.id().0).collect();
    assert_eq!(ids, [0, 1]);
    common::cleanup(&root);
}

#[cfg(unix)]
#[test]
fn a_symlink_into_profile_zero_is_refused_too() {
    let root = build_tree();
    let zero = root.join("Steam/userdata/4242/262060/remote/profile_0");
    let link = root.join("innocent_name");
    std::os::unix::fs::symlink(&zero, &link).unwrap();
    assert!(matches!(
        SaveFolder::open(&link, &ProfileSelector::new()),
        Err(FolderError::ProfileZeroRefused)
    ));
    assert!(SaveFolder::open(&link, &ProfileSelector::new().allow_profile_0(true)).is_ok());
    common::cleanup(&root);
}

#[cfg(unix)]
fn detect_profiles(root: &std::path::Path) -> dd_save::steam::Detection {
    let config = SteamConfig {
        remote_dir: Some(root.join("Steam/userdata/4242/262060/remote")),
        ..SteamConfig::default()
    };
    detect(&config, &RealFs, &NoRegistry, &[])
}

/// The selector must judge the folder it would really open, not the id it was
/// given: `profile_1` is a symlink to `profile_0` (review M-8).
#[cfg(unix)]
#[test]
fn selector_refuses_a_profile_that_is_a_link_to_profile_zero() {
    let root = build_tree();
    let remote = root.join("Steam/userdata/4242/262060/remote");
    fs::remove_dir_all(remote.join("profile_1")).unwrap();
    std::os::unix::fs::symlink(remote.join("profile_0"), remote.join("profile_1")).unwrap();
    // A second, indirect route: profile_2 -> other -> profile_0.
    std::os::unix::fs::symlink(remote.join("profile_0"), remote.join("other")).unwrap();
    std::os::unix::fs::symlink(remote.join("other"), remote.join("profile_2")).unwrap();

    let found = detect_profiles(&root);
    let ids: Vec<u8> = found.profiles().iter().map(|p| p.id().0).collect();
    assert_eq!(ids, [0, 1, 2], "the links are listed by name");

    let strict = ProfileSelector::new();
    for id in [1, 2] {
        assert!(
            matches!(
                strict.open(found.profiles(), ProfileId(id)),
                Err(FolderError::ProfileZeroRefused)
            ),
            "profile_{id}"
        );
        assert!(matches!(
            strict.select(found.profiles(), ProfileId(id)),
            Err(FolderError::ProfileZeroRefused)
        ));
    }
    assert!(
        strict.selectable(found.profiles()).is_empty(),
        "no entry of this tree may be offered without the opt-in"
    );

    // With the explicit opt-in the same entries open (read-only), and list their saves.
    let allow = ProfileSelector::new().allow_profile_0(true);
    let folder = allow.open(found.profiles(), ProfileId(1)).unwrap();
    assert_eq!(folder.list().unwrap().len(), 1);
    common::cleanup(&root);
}

#[cfg(unix)]
#[test]
fn a_differently_cased_profile_zero_behind_a_link_is_refused() {
    let root = build_tree();
    let remote = root.join("Steam/userdata/4242/262060/remote");
    // The real folder is spelled in capitals; the link has an innocent name.
    fs::rename(remote.join("profile_0"), remote.join("PROFILE_0")).unwrap();
    fs::remove_dir_all(remote.join("profile_1")).unwrap();
    std::os::unix::fs::symlink(remote.join("PROFILE_0"), remote.join("profile_1")).unwrap();
    let found = detect_profiles(&root);
    assert!(matches!(
        ProfileSelector::new().open(found.profiles(), ProfileId(1)),
        Err(FolderError::ProfileZeroRefused)
    ));
    common::cleanup(&root);
}

/// Where a folder leads can change after it was opened; every read re-checks.
#[cfg(unix)]
#[test]
fn a_folder_retargeted_to_profile_zero_after_open_is_refused_on_every_read() {
    let root = build_tree();
    let remote = root.join("Steam/userdata/4242/262060/remote");
    let found = detect_profiles(&root);
    let folder = ProfileSelector::new()
        .open(found.profiles(), ProfileId(1))
        .unwrap();
    assert!(folder.load(&SaveKind::Game).is_ok());
    assert!(folder.verify().is_ok());

    // Swap profile_1 for a link to profile_0 behind the open handle's back.
    fs::remove_dir_all(remote.join("profile_1")).unwrap();
    std::os::unix::fs::symlink(remote.join("profile_0"), remote.join("profile_1")).unwrap();

    assert!(matches!(
        folder.load(&SaveKind::Game),
        Err(dd_save::LoadError::Folder(FolderError::ProfileZeroRefused))
    ));
    assert!(matches!(
        folder.list(),
        Err(FolderError::ProfileZeroRefused)
    ));
    assert!(matches!(
        folder.verify(),
        Err(FolderError::ProfileZeroRefused)
    ));
    assert!(matches!(
        dd_save::SaveWatcher::new(&folder, std::time::Duration::from_millis(10)),
        Err(dd_save::WatchError::Folder(FolderError::ProfileZeroRefused))
    ));
    // A folder opened with the opt-in keeps working (it is explicitly allowed).
    let allowed = SaveFolder::open(
        remote.join("profile_1"),
        &ProfileSelector::new().allow_profile_0(true),
    )
    .unwrap();
    assert!(allowed.load(&SaveKind::Game).is_ok());
    common::cleanup(&root);
}

/// A link loop cannot be resolved, so where it leads is unknown: refuse.
#[cfg(unix)]
#[test]
fn a_profile_that_cannot_be_resolved_is_refused_not_trusted() {
    let root = build_tree();
    let remote = root.join("Steam/userdata/4242/262060/remote");
    let loop_path = remote.join("profile_3");
    std::os::unix::fs::symlink(&loop_path, &loop_path).unwrap();
    assert!(matches!(
        SaveFolder::open(&loop_path, &ProfileSelector::new()),
        Err(FolderError::Io(_))
    ));
    assert!(dd_save::folder::points_at_profile_zero(&loop_path));
    common::cleanup(&root);
}

/// Review 2026-12-12 B-1: a save *file* in the spare slot that is a link to
/// (or a hard link of) a `profile_0` file is refused at the handle level,
/// although the folder itself passes every path check.
#[cfg(unix)]
#[test]
fn file_links_into_profile_zero_are_refused_on_the_handle() {
    use dd_save::LoadError;
    let root = build_tree();
    let remote = root.join("Steam/userdata/4242/262060/remote");
    let zero = remote.join("profile_0/persist.game.json");
    let one = remote.join("profile_1");
    let folder = SaveFolder::open(&one, &ProfileSelector::new()).unwrap();
    // The plain file in profile_1 loads.
    assert!(folder.load(&SaveKind::Game).is_ok());
    let refused = |r: Result<dd_save::Document, LoadError>| {
        matches!(r, Err(LoadError::Folder(FolderError::LinkRefused(_))))
    };
    // Symbolic link to profile_0's file.
    fs::remove_file(one.join("persist.game.json")).unwrap();
    std::os::unix::fs::symlink(&zero, one.join("persist.game.json")).unwrap();
    assert!(refused(folder.load(&SaveKind::Game)));
    // Hard link of profile_0's file (no path check can see it).
    fs::remove_file(one.join("persist.game.json")).unwrap();
    fs::hard_link(&zero, one.join("persist.game.json")).unwrap();
    assert!(refused(folder.load(&SaveKind::Game)));
    // Also refused through the plain decoder entry point, without retries.
    let e = dd_save::Document::read(&one.join("persist.game.json")).unwrap_err();
    assert!(!e.is_retryable());
    common::cleanup(&root);
}

/// Output-path helpers (review follow-up): a not-yet-existing path is
/// judged by its canonical deepest ancestor; `..` is flagged.
#[test]
fn output_path_helpers_resolve_missing_tails_and_flag_parent_dirs() {
    use dd_save::steam::{canonical_text, has_parent_dir, path_inside_any};
    let root = build_tree();
    let remote = root.join("Steam/userdata/4242/262060/remote");
    let inside = remote.join("profile_1/new/logs");
    let canon_remote = canonical_text(&remote);
    assert!(path_inside_any(
        &canonical_text(&inside),
        std::slice::from_ref(&canon_remote)
    ));
    assert!(!path_inside_any(
        &canonical_text(&root.join("elsewhere/logs")),
        &[canon_remote]
    ));
    assert!(has_parent_dir(&root.join("a/../b")));
    assert!(has_parent_dir(std::path::Path::new(r"C:\x\..\y")));
    assert!(!has_parent_dir(&root.join("a/b")));
    common::cleanup(&root);
}

/// Windows counterpart of the link tests (review of PR #14): a hard link of
/// a `profile_0` save placed in the spare slot is refused on the handle, and
/// so are file and directory symbolic links into `profile_0`. Creating a
/// symbolic link needs a privilege (or developer mode) on Windows; when it
/// is not permitted that part is skipped, the hard-link part always runs.
#[cfg(windows)]
#[test]
fn windows_links_into_profile_zero_are_refused() {
    use dd_save::LoadError;
    let root = build_tree();
    let remote = root.join("Steam/userdata/4242/262060/remote");
    let zero = remote.join("profile_0/persist.game.json");
    let one = remote.join("profile_1");
    let folder = SaveFolder::open(&one, &ProfileSelector::new()).unwrap();
    // The plain file loads. A file this test has just written can be held
    // briefly by a scanner on the Windows runner (seen once on CI): a few
    // tries, and the error is shown if it never loads.
    let mut plain = folder.load(&SaveKind::Game);
    for _ in 0..5 {
        if plain.is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        plain = folder.load(&SaveKind::Game);
    }
    if let Err(e) = &plain {
        panic!("the plain profile_1 save did not load: {e:?}");
    }
    let refused = |r: Result<dd_save::Document, LoadError>| {
        matches!(r, Err(LoadError::Folder(FolderError::LinkRefused(_))))
    };
    // A skipped part is counted and printed; on CI (where the runner may
    // create symlinks) a skip fails the test instead of passing silently.
    let mut skipped = 0u32;
    let skip = |n: &mut u32, what: &str, e: &std::io::Error| {
        if std::env::var_os("CI").is_some() {
            panic!("{what} part skipped on CI: {e}");
        }
        *n += 1;
        eprintln!("skipped {what} part: {e}");
    };
    // Hard link (no privilege needed on NTFS).
    fs::remove_file(one.join("persist.game.json")).unwrap();
    fs::hard_link(&zero, one.join("persist.game.json")).unwrap();
    assert!(refused(folder.load(&SaveKind::Game)));
    let e = dd_save::Document::read(&one.join("persist.game.json")).unwrap_err();
    assert!(!e.is_retryable());
    fs::remove_file(one.join("persist.game.json")).unwrap();
    // File symbolic link.
    match std::os::windows::fs::symlink_file(&zero, one.join("persist.game.json")) {
        Ok(()) => assert!(refused(folder.load(&SaveKind::Game))),
        Err(e) => skip(&mut skipped, "file symlink", &e),
    }
    // Directory symbolic link with an innocent name pointing at profile_0.
    let link = root.join("innocent_name");
    match std::os::windows::fs::symlink_dir(remote.join("profile_0"), &link) {
        Ok(()) => assert!(matches!(
            SaveFolder::open(&link, &ProfileSelector::new()),
            Err(FolderError::ProfileZeroRefused)
        )),
        Err(e) => skip(&mut skipped, "directory symlink", &e),
    }
    eprintln!("windows_links_into_profile_zero_are_refused: {skipped} part(s) skipped");
    common::cleanup(&root);
}
