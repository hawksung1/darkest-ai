//! Steam install and save-folder detection for Darkest Dungeon (app 262060).
//!
//! Written for this project instead of using `steamlocate`, whose Windows
//! dependency graph compiles C/assembly (ADR 0001 section 1.1).
//!
//! The work is split so almost all of it is testable on Linux:
//!
//! * [`vdf`]: parser for `libraryfolders.vdf` / `appmanifest_*.acf`.
//! * [`locate`]: pure functions over a [`SteamFs`] (a read-only view of the file
//!   system, faked in tests) and a [`RegistrySource`] (the Windows registry,
//!   faked in tests): find the Steam root, the library that holds the game, the
//!   `userdata/<account>/262060/remote/profile_N` folders.
//! * `registry`: the real Windows registry reader (`cfg(windows)`, read-only
//!   `RegOpenKeyExW`/`RegQueryValueExW`; unverified on a Windows build so far).
//!
//! Detection never picks a profile; see [`crate::folder::ProfileSelector`].

pub mod locate;
pub mod vdf;

#[cfg(windows)]
pub mod registry;

use std::path::PathBuf;

pub use locate::{
    Account, Detection, DetectionNote, Library, NoRegistry, RealFs, RegistrySource, SteamConfig,
    SteamFs, detect,
};

/// Steam app id of Darkest Dungeon 1.
pub const DD1_APP_ID: u32 = 262_060;

/// The registry source for this platform: the real registry on Windows,
/// nothing elsewhere.
pub fn platform_registry() -> Box<dyn RegistrySource> {
    #[cfg(windows)]
    {
        Box::new(registry::WindowsRegistry)
    }
    #[cfg(not(windows))]
    {
        Box::new(NoRegistry)
    }
}

/// Detect with the real file system and the platform registry.
pub fn detect_system(config: &SteamConfig) -> Detection {
    detect(
        config,
        &RealFs,
        platform_registry().as_ref(),
        &default_roots(),
    )
}

/// Steam install folders to try when neither the config nor the registry
/// names one. Windows defaults first; the Linux locations only matter for
/// development on Linux.
pub fn default_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(base) = std::env::var_os(var) {
            roots.push(PathBuf::from(base).join("Steam"));
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        roots.push(home.join(".steam").join("steam"));
        roots.push(home.join(".local").join("share").join("Steam"));
    }
    roots
}
