//! Pure detection logic (see the module docs of [`crate::steam`]).

use std::path::{Path, PathBuf};

use super::DD1_APP_ID;
use super::vdf::{self, VdfValue};
use crate::folder::{ProfileDir, ProfileId};
use crate::fsio;

/// Read-only file-system view used by detection, so tests can fake it.
pub trait SteamFs {
    /// Contents of a text file, if it can be read.
    fn read_text(&self, path: &Path) -> Option<String>;
    /// Whether `path` is an existing directory.
    fn is_dir(&self, path: &Path) -> bool;
    /// Names of the entries of a directory (empty if unreadable).
    fn list_names(&self, path: &Path) -> Vec<String>;
}

/// The real file system, read-only.
#[derive(Clone, Copy, Debug, Default)]
pub struct RealFs;

impl SteamFs for RealFs {
    fn read_text(&self, path: &Path) -> Option<String> {
        fsio::read_text(path).ok()
    }

    fn is_dir(&self, path: &Path) -> bool {
        fsio::is_dir(path)
    }

    fn list_names(&self, path: &Path) -> Vec<String> {
        fsio::list_dir(path)
            .map(|v| v.into_iter().map(|e| e.name).collect())
            .unwrap_or_default()
    }
}

/// Where Steam records its install folder and the signed-in account.
pub trait RegistrySource {
    /// Steam install folder (`HKCU\Software\Valve\Steam\SteamPath`, falling back
    /// to the machine-wide `InstallPath`).
    fn steam_path(&self) -> Option<PathBuf>;
    /// Account id of the signed-in Steam user
    /// (`HKCU\Software\Valve\Steam\ActiveProcess\ActiveUser`), 0 when nobody is.
    fn active_user(&self) -> Option<u32>;
}

/// A registry source that knows nothing (non-Windows hosts).
#[derive(Clone, Copy, Debug, Default)]
pub struct NoRegistry;

impl RegistrySource for NoRegistry {
    fn steam_path(&self) -> Option<PathBuf> {
        None
    }

    fn active_user(&self) -> Option<u32> {
        None
    }
}

/// Manual overrides. Anything set here wins over detection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SteamConfig {
    /// Steam install folder.
    pub steam_root: Option<PathBuf>,
    /// DD1 install folder (`.../steamapps/common/DarkestDungeon`).
    pub game_dir: Option<PathBuf>,
    /// Folder that directly contains the `profile_N` folders (the `remote`
    /// folder). With this set, account detection is skipped.
    pub remote_dir: Option<PathBuf>,
    /// Steam account folder name under `userdata` to use (the numeric id).
    pub account: Option<String>,
}

/// A Steam library (an install location for games).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Library {
    /// Library root (contains `steamapps`).
    pub path: PathBuf,
    /// App ids that `libraryfolders.vdf` lists for this library (may be empty
    /// in the old file format).
    pub apps: Vec<u32>,
}

/// A Steam account folder under `userdata`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    /// Numeric account id (the folder name).
    pub id: String,
    /// `userdata/<id>/262060/remote`, if it exists.
    pub remote_dir: Option<PathBuf>,
    /// The `profile_N` folders found there (possibly empty), ascending.
    pub profiles: Vec<ProfileDir>,
    /// Whether this is the account the registry says is signed in.
    pub active: bool,
}

/// Something worth telling the user about how detection went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DetectionNote {
    /// No Steam install folder was found.
    SteamRootNotFound,
    /// Steam was found but `libraryfolders.vdf` could not be read or parsed.
    LibraryFoldersUnreadable,
    /// The game's app manifest was not found in any library.
    GameNotFound,
    /// A manually configured folder does not exist.
    ConfiguredFolderMissing(PathBuf),
    /// More than one Steam account has DD1 saves and none was chosen: the
    /// caller must pick (no guess is made).
    MultipleAccounts,
}

/// The result of [`detect`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Detection {
    /// Steam install folder.
    pub steam_root: Option<PathBuf>,
    /// All libraries.
    pub libraries: Vec<Library>,
    /// DD1 install folder.
    pub game_dir: Option<PathBuf>,
    /// Accounts with their save folders (only the one account when a remote dir
    /// or account was configured).
    pub accounts: Vec<Account>,
    /// Notes for diagnostics.
    pub notes: Vec<DetectionNote>,
}

impl Detection {
    /// The account to read saves from: the configured one, else the signed-in
    /// one, else the only one with saves. `None` when ambiguous.
    pub fn account(&self) -> Option<&Account> {
        let with_saves: Vec<&Account> = self
            .accounts
            .iter()
            .filter(|a| a.remote_dir.is_some())
            .collect();
        if let [only] = with_saves.as_slice() {
            return Some(only);
        }
        let active: Vec<&Account> = with_saves.iter().copied().filter(|a| a.active).collect();
        match active.as_slice() {
            [one] => Some(one),
            _ => None,
        }
    }

    /// The selectable profile folders of [`Detection::account`].
    pub fn profiles(&self) -> &[ProfileDir] {
        self.account().map_or(&[], |a| a.profiles.as_slice())
    }
}

/// Find the Steam install, the game and the save profiles.
///
/// `fallback_roots` are tried after the config and the registry (see
/// [`super::default_roots`]).
pub fn detect(
    config: &SteamConfig,
    fs: &dyn SteamFs,
    registry: &dyn RegistrySource,
    fallback_roots: &[PathBuf],
) -> Detection {
    let mut out = Detection::default();

    // 1. Steam root.
    let mut candidates: Vec<PathBuf> = Vec::new();
    candidates.extend(config.steam_root.clone());
    candidates.extend(registry.steam_path());
    candidates.extend(fallback_roots.iter().cloned());
    if let Some(configured) = &config.steam_root
        && !fs.is_dir(configured)
    {
        out.notes
            .push(DetectionNote::ConfiguredFolderMissing(configured.clone()));
    }
    out.steam_root = candidates.into_iter().find(|c| is_steam_root(fs, c));
    if out.steam_root.is_none() && config.remote_dir.is_none() && config.game_dir.is_none() {
        out.notes.push(DetectionNote::SteamRootNotFound);
    }

    // 2. Libraries and the game folder.
    if let Some(root) = &out.steam_root {
        out.libraries = read_libraries(fs, root);
        if out.libraries.is_empty() {
            out.notes.push(DetectionNote::LibraryFoldersUnreadable);
        }
    }
    if let Some(game) = &config.game_dir {
        if fs.is_dir(game) {
            out.game_dir = Some(game.clone());
        } else {
            out.notes
                .push(DetectionNote::ConfiguredFolderMissing(game.clone()));
        }
    } else {
        out.game_dir = out
            .libraries
            .iter()
            .find_map(|lib| find_game_dir(fs, &lib.path, DD1_APP_ID));
        if out.game_dir.is_none() && out.steam_root.is_some() {
            out.notes.push(DetectionNote::GameNotFound);
        }
    }

    // 3. Save folders.
    if let Some(remote) = &config.remote_dir {
        if fs.is_dir(remote) {
            out.accounts.push(Account {
                id: config.account.clone().unwrap_or_default(),
                remote_dir: Some(remote.clone()),
                profiles: list_profiles(fs, remote),
                active: true,
            });
        } else {
            out.notes
                .push(DetectionNote::ConfiguredFolderMissing(remote.clone()));
        }
    } else if let Some(root) = &out.steam_root {
        let active_id = registry
            .active_user()
            .filter(|&id| id != 0)
            .map(|id| id.to_string());
        out.accounts = list_accounts(fs, root, DD1_APP_ID, active_id.as_deref());
        if let Some(wanted) = &config.account {
            out.accounts.retain(|a| &a.id == wanted);
            for a in &mut out.accounts {
                a.active = true;
            }
        }
        let with_saves = out
            .accounts
            .iter()
            .filter(|a| a.remote_dir.is_some())
            .count();
        if with_saves > 1 && out.account().is_none() {
            out.notes.push(DetectionNote::MultipleAccounts);
        }
    }
    out
}

/// A Steam root has a `steamapps` folder.
pub fn is_steam_root(fs: &dyn SteamFs, path: &Path) -> bool {
    fs.is_dir(&path.join("steamapps"))
}

/// Libraries named in `<root>/steamapps/libraryfolders.vdf`; the root itself is
/// always the first library.
pub fn read_libraries(fs: &dyn SteamFs, steam_root: &Path) -> Vec<Library> {
    let file = steam_root.join("steamapps").join("libraryfolders.vdf");
    let mut libraries = fs
        .read_text(&file)
        .and_then(|text| parse_library_folders(&text).ok())
        .unwrap_or_default();
    if !libraries.iter().any(|l| same_path(&l.path, steam_root)) {
        libraries.insert(
            0,
            Library {
                path: steam_root.to_path_buf(),
                apps: Vec::new(),
            },
        );
    }
    libraries
}

fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        p.to_string_lossy()
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_ascii_lowercase()
    };
    norm(a) == norm(b)
}

/// Parse `libraryfolders.vdf` in both the current format (numbered blocks with
/// `path` and `apps`) and the pre-2021 format (`"1" "D:\\Games"`).
pub fn parse_library_folders(text: &str) -> Result<Vec<Library>, vdf::VdfError> {
    let top = vdf::parse(text)?;
    let Some(folders) = vdf::get(&top, "libraryfolders").and_then(VdfValue::as_block) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (key, value) in folders {
        if key.is_empty() || !key.bytes().all(|b| b.is_ascii_digit()) {
            continue; // old format also has `TimeNextStatsReport` etc.
        }
        match value {
            VdfValue::Str(path) if !path.is_empty() => out.push(Library {
                path: PathBuf::from(path),
                apps: Vec::new(),
            }),
            VdfValue::Block(_) => {
                let Some(path) = value.get("path").and_then(VdfValue::as_str) else {
                    continue;
                };
                let apps = value
                    .get("apps")
                    .and_then(VdfValue::as_block)
                    .map(|apps| apps.iter().filter_map(|(id, _)| id.parse().ok()).collect())
                    .unwrap_or_default();
                out.push(Library {
                    path: PathBuf::from(path),
                    apps,
                });
            }
            VdfValue::Str(_) => {}
        }
    }
    Ok(out)
}

/// `<library>/steamapps/common/<installdir>` for `app_id`, from its manifest.
pub fn find_game_dir(fs: &dyn SteamFs, library: &Path, app_id: u32) -> Option<PathBuf> {
    let manifest = library
        .join("steamapps")
        .join(format!("appmanifest_{app_id}.acf"));
    let text = fs.read_text(&manifest)?;
    let top = vdf::parse(&text).ok()?;
    let state = vdf::get(&top, "AppState")?;
    let install_dir = state.get("installdir")?.as_str()?;
    // The manifest names a folder, never a path: refuse anything that could
    // leave `steamapps/common`.
    if install_dir.is_empty()
        || install_dir.contains(['/', '\\'])
        || install_dir == ".."
        || install_dir == "."
    {
        return None;
    }
    let dir = library.join("steamapps").join("common").join(install_dir);
    fs.is_dir(&dir).then_some(dir)
}

/// Accounts under `<root>/userdata` (numeric folder names, `0` excluded).
pub fn list_accounts(
    fs: &dyn SteamFs,
    steam_root: &Path,
    app_id: u32,
    active_id: Option<&str>,
) -> Vec<Account> {
    let userdata = steam_root.join("userdata");
    let mut names: Vec<String> = fs
        .list_names(&userdata)
        .into_iter()
        .filter(|n| n != "0" && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|id| {
            let remote = userdata.join(&id).join(app_id.to_string()).join("remote");
            let (remote_dir, profiles) = if fs.is_dir(&remote) {
                let profiles = list_profiles(fs, &remote);
                (Some(remote), profiles)
            } else {
                (None, Vec::new())
            };
            Account {
                active: active_id == Some(id.as_str()),
                id,
                remote_dir,
                profiles,
            }
        })
        .collect()
}

/// The `profile_N` folders directly inside `remote`, ascending by N.
pub fn list_profiles(fs: &dyn SteamFs, remote: &Path) -> Vec<ProfileDir> {
    let mut profiles: Vec<ProfileDir> = fs
        .list_names(remote)
        .into_iter()
        .filter_map(|name| {
            let id = ProfileId::from_dir_name(&name)?;
            let path = remote.join(&name);
            fs.is_dir(&path)
                .then(|| ProfileDir::new(id, path).ok())
                .flatten()
        })
        .collect();
    profiles.sort_by_key(ProfileDir::id);
    profiles
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;
    use crate::folder::ProfileSelector;

    /// An in-memory file system.
    #[derive(Default)]
    struct FakeFs {
        files: BTreeMap<PathBuf, String>,
        dirs: BTreeSet<PathBuf>,
    }

    impl FakeFs {
        fn dir(mut self, p: &str) -> Self {
            let mut path = PathBuf::from(p);
            loop {
                self.dirs.insert(path.clone());
                if !path.pop() {
                    break;
                }
            }
            self
        }

        fn file(mut self, p: &str, text: &str) -> Self {
            let path = PathBuf::from(p);
            if let Some(parent) = path.parent() {
                self = self.dir(&parent.to_string_lossy());
            }
            self.files.insert(path, text.to_owned());
            self
        }
    }

    impl SteamFs for FakeFs {
        fn read_text(&self, path: &Path) -> Option<String> {
            self.files.get(path).cloned()
        }

        fn is_dir(&self, path: &Path) -> bool {
            self.dirs.contains(path)
        }

        fn list_names(&self, path: &Path) -> Vec<String> {
            let mut names = BTreeSet::new();
            for p in self.dirs.iter().chain(self.files.keys()) {
                if p.parent() == Some(path)
                    && let Some(n) = p.file_name()
                {
                    names.insert(n.to_string_lossy().into_owned());
                }
            }
            names.into_iter().collect()
        }
    }

    struct FakeRegistry {
        path: Option<&'static str>,
        user: Option<u32>,
    }

    impl RegistrySource for FakeRegistry {
        fn steam_path(&self) -> Option<PathBuf> {
            self.path.map(PathBuf::from)
        }

        fn active_user(&self) -> Option<u32> {
            self.user
        }
    }

    const LIBRARIES: &str = r#""libraryfolders"
{
    "0" { "path" "/steam" "apps" { "228980" "1" } }
    "1" { "path" "/lib2" "apps" { "262060" "99" } }
}"#;

    const MANIFEST: &str = r#""AppState" { "appid" "262060" "installdir" "DarkestDungeon" }"#;

    fn world() -> FakeFs {
        FakeFs::default()
            .file("/steam/steamapps/libraryfolders.vdf", LIBRARIES)
            .file("/lib2/steamapps/appmanifest_262060.acf", MANIFEST)
            .dir("/lib2/steamapps/common/DarkestDungeon")
            .dir("/steam/userdata/111/262060/remote/profile_0")
            .dir("/steam/userdata/111/262060/remote/profile_1")
            .dir("/steam/userdata/111/262060/remote/profile_9")
            .dir("/steam/userdata/111/262060/remote/not_a_profile")
            .dir("/steam/userdata/111/config")
            .dir("/steam/userdata/222/228980/remote")
    }

    #[test]
    fn finds_steam_game_and_profiles_from_the_registry_path() {
        let reg = FakeRegistry {
            path: Some("/steam"),
            user: Some(111),
        };
        let d = detect(&SteamConfig::default(), &world(), &reg, &[]);
        assert_eq!(d.steam_root.as_deref(), Some(Path::new("/steam")));
        assert_eq!(
            d.game_dir.as_deref(),
            Some(Path::new("/lib2/steamapps/common/DarkestDungeon"))
        );
        let account = d.account().unwrap();
        assert_eq!(account.id, "111");
        let ids: Vec<u8> = d.profiles().iter().map(|p| p.id().0).collect();
        assert_eq!(ids, [0, 1, 9]);
        assert!(d.notes.is_empty(), "{:?}", d.notes);
    }

    #[test]
    fn detection_lists_profile_zero_but_the_selector_refuses_it() {
        let reg = FakeRegistry {
            path: Some("/steam"),
            user: None,
        };
        let d = detect(&SteamConfig::default(), &world(), &reg, &[]);
        let selector = ProfileSelector::new();
        let names: Vec<String> = selector
            .selectable(d.profiles())
            .iter()
            .map(|p| p.id().to_string())
            .collect();
        assert_eq!(names, ["profile_1", "profile_9"]);
        assert!(selector.open(d.profiles(), ProfileId(0)).is_err());
    }

    #[test]
    fn falls_back_to_default_roots_without_a_registry() {
        let d = detect(
            &SteamConfig::default(),
            &world(),
            &NoRegistry,
            &[PathBuf::from("/nope"), PathBuf::from("/steam")],
        );
        assert_eq!(d.steam_root.as_deref(), Some(Path::new("/steam")));
    }

    #[test]
    fn nothing_found_is_reported_not_invented() {
        let d = detect(
            &SteamConfig::default(),
            &FakeFs::default(),
            &NoRegistry,
            &[PathBuf::from("/nope")],
        );
        assert_eq!(d.steam_root, None);
        assert_eq!(d.game_dir, None);
        assert!(d.accounts.is_empty());
        assert_eq!(d.notes, [DetectionNote::SteamRootNotFound]);
    }

    #[test]
    fn config_overrides_win() {
        let fs = world().dir("/custom/remote/profile_2").dir("/custom/game");
        let config = SteamConfig {
            steam_root: Some(PathBuf::from("/steam")),
            game_dir: Some(PathBuf::from("/custom/game")),
            remote_dir: Some(PathBuf::from("/custom/remote")),
            account: None,
        };
        let reg = FakeRegistry {
            path: Some("/other"),
            user: Some(111),
        };
        let d = detect(&config, &fs, &reg, &[]);
        assert_eq!(d.game_dir.as_deref(), Some(Path::new("/custom/game")));
        let ids: Vec<u8> = d.profiles().iter().map(|p| p.id().0).collect();
        assert_eq!(ids, [2]);
    }

    #[test]
    fn missing_configured_folders_are_noted() {
        let config = SteamConfig {
            remote_dir: Some(PathBuf::from("/gone")),
            game_dir: Some(PathBuf::from("/gone2")),
            ..SteamConfig::default()
        };
        let d = detect(
            &config,
            &world(),
            &FakeRegistry {
                path: Some("/steam"),
                user: None,
            },
            &[],
        );
        assert!(
            d.notes
                .contains(&DetectionNote::ConfiguredFolderMissing(PathBuf::from(
                    "/gone"
                )))
        );
        assert!(
            d.notes
                .contains(&DetectionNote::ConfiguredFolderMissing(PathBuf::from(
                    "/gone2"
                )))
        );
        assert_eq!(d.game_dir, None);
    }

    #[test]
    fn several_accounts_with_saves_are_never_guessed() {
        let fs = world().dir("/steam/userdata/333/262060/remote/profile_1");
        let d = detect(
            &SteamConfig::default(),
            &fs,
            &FakeRegistry {
                path: Some("/steam"),
                user: None,
            },
            &[],
        );
        assert!(d.account().is_none());
        assert!(d.profiles().is_empty());
        assert!(d.notes.contains(&DetectionNote::MultipleAccounts));
        // The signed-in account resolves the tie.
        let d = detect(
            &SteamConfig::default(),
            &fs,
            &FakeRegistry {
                path: Some("/steam"),
                user: Some(333),
            },
            &[],
        );
        assert_eq!(d.account().unwrap().id, "333");
        // So does an explicit choice.
        let config = SteamConfig {
            account: Some("111".into()),
            ..SteamConfig::default()
        };
        let d = detect(&config, &fs, &NoRegistry, &[PathBuf::from("/steam")]);
        assert_eq!(d.account().unwrap().id, "111");
    }

    #[test]
    fn old_style_libraryfolders_file_is_understood() {
        let text = r#""LibraryFolders" { "TimeNextStatsReport" "1" "ContentStatsID" "7" "1" "D:\\Games\\Steam" "2" "/lib3" }"#;
        let libs = parse_library_folders(text).unwrap();
        let paths: Vec<_> = libs
            .iter()
            .map(|l| l.path.to_string_lossy().into_owned())
            .collect();
        assert_eq!(paths, [r"D:\Games\Steam", "/lib3"]);
    }

    #[test]
    fn root_is_always_a_library_even_when_the_vdf_is_missing_or_broken() {
        let fs = FakeFs::default().dir("/steam/steamapps");
        assert_eq!(
            read_libraries(&fs, Path::new("/steam"))[0].path,
            Path::new("/steam")
        );
        let fs = fs.file("/steam/steamapps/libraryfolders.vdf", "\"a\" {");
        assert_eq!(read_libraries(&fs, Path::new("/steam")).len(), 1);
    }

    #[test]
    fn manifest_install_dir_cannot_escape_steamapps_common() {
        for evil in ["..", "../x", "a/b", "a\\b", ""] {
            let manifest = format!(r#""AppState" {{ "installdir" "{evil}" }}"#);
            let fs = FakeFs::default()
                .file("/lib/steamapps/appmanifest_262060.acf", &manifest)
                .dir("/lib/steamapps/common/x")
                .dir("/lib/steamapps/x");
            assert_eq!(
                find_game_dir(&fs, Path::new("/lib"), 262_060),
                None,
                "{evil:?}"
            );
        }
    }

    #[test]
    fn game_dir_must_exist() {
        let fs = FakeFs::default().file("/lib/steamapps/appmanifest_262060.acf", MANIFEST);
        assert_eq!(find_game_dir(&fs, Path::new("/lib"), 262_060), None);
    }

    #[test]
    fn userdata_zero_and_non_numeric_folders_are_not_accounts() {
        let fs = FakeFs::default()
            .dir("/s/userdata/0")
            .dir("/s/userdata/anonymous")
            .dir("/s/userdata/42/262060/remote");
        let accounts = list_accounts(&fs, Path::new("/s"), 262_060, Some("42"));
        assert_eq!(accounts.len(), 1);
        assert!(accounts[0].active);
    }

    #[test]
    fn windows_style_paths_in_vdf_survive_parsing() {
        let libs = parse_library_folders(
            r#""libraryfolders" { "0" { "path" "F:\\steam" "apps" { "262060" "5" } } }"#,
        )
        .unwrap();
        assert_eq!(libs[0].path.to_string_lossy(), r"F:\steam");
        assert_eq!(libs[0].apps, [262_060]);
    }
}
