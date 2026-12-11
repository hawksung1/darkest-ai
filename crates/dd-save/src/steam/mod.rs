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

/// The game executable relative to the install folder, as seen on the
/// user's PC (Steam build 28385, 64-bit; 2026-12-12). Other layouts are
/// refused (review 2026-12-12 B-2).
pub const DD1_EXE_REL: &[&str] = &["_windows", "win64", "Darkest.exe"];

/// Normalizes a Windows path for comparison: `\\?\` prefix dropped,
/// separators unified, ASCII case folded.
pub fn normalize_path(p: &str) -> String {
    let p = p.strip_prefix(r"\\?\").unwrap_or(p);
    p.replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

/// The canonical text of `p` even if it does not exist yet: the deepest
/// existing ancestor is canonicalized (links resolved) and the rest
/// appended. Used to judge output paths (logs) before they are created.
pub fn canonical_text(p: &std::path::Path) -> String {
    let mut cur = p.to_path_buf();
    let mut rest = Vec::new();
    loop {
        if let Ok(mut c) = crate::fsio::canonicalize_io(&cur) {
            for r in rest.iter().rev() {
                c.push(r);
            }
            return c.to_string_lossy().into_owned();
        }
        match (cur.file_name().map(|f| f.to_owned()), cur.parent()) {
            (Some(f), Some(parent)) if !parent.as_os_str().is_empty() => {
                rest.push(f);
                cur = parent.to_path_buf();
            }
            _ => return p.to_string_lossy().into_owned(),
        }
    }
}

/// Whether `p` has a `..` component (refused for output paths: the
/// canonical check cannot see through a `..` after a missing folder).
pub fn has_parent_dir(p: &std::path::Path) -> bool {
    p.components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
        || p.to_string_lossy().split(['/', '\\']).any(|x| x == "..")
}

/// Whether `out` lies inside (or is) one of the `forbidden` folders, on
/// normalized text (callers pass canonical paths where they exist).
pub fn path_inside_any(out: &str, forbidden: &[String]) -> bool {
    let o = normalize_path(out);
    forbidden.iter().any(|f| {
        let f = normalize_path(f);
        !f.is_empty() && (o == f || o.starts_with(&format!("{f}\\")))
    })
}

/// Whether `image` (a process image path) is DD1's executable inside the
/// detected install `game_dir`.
pub fn is_dd1_image(image: &str, game_dir: &str) -> bool {
    let want =
        format!("{}\\{}", normalize_path(game_dir), DD1_EXE_REL.join("\\")).to_ascii_lowercase();
    normalize_path(image) == want
}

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
