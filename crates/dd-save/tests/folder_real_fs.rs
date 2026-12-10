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
    fs::write(
        steam.join("steamapps/appmanifest_262060.acf"),
        r#""AppState" { "appid" "262060" "installdir" "DarkestDungeon" }"#,
    )
    .unwrap();
    fs::write(
        steam.join("steamapps/libraryfolders.vdf"),
        format!(
            r#""libraryfolders" {{ "0" {{ "path" "{}" "apps" {{ "262060" "1" }} }} }}"#,
            steam.to_string_lossy().replace('\\', "\\\\")
        ),
    )
    .unwrap();
    // A save in each profile.
    for p in ["profile_0", "profile_1"] {
        fs::copy(
            common::fixture_path("profile1", "persist.game.json"),
            remote.join(p).join("persist.game.json"),
        )
        .unwrap();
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
        Some(steam.join("steamapps/common/DarkestDungeon").as_path())
    );
    let ids: Vec<u8> = found.profiles().iter().map(|p| p.id.0).collect();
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
    fs::remove_dir_all(&root).unwrap();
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
    let ids: Vec<u8> = found.profiles().iter().map(|p| p.id.0).collect();
    assert_eq!(ids, [0, 1]);
    fs::remove_dir_all(&root).unwrap();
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
    fs::remove_dir_all(&root).unwrap();
}
