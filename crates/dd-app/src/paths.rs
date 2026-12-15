//! Path helpers shared by the dd-advisor binary and the diagnostic binary
//! `dd-bgprobe`: install detection, the output-folder guard and the Steam
//! save-root check (moved out of `main.rs` unchanged).

use std::path::{Path, PathBuf};

/// The game install from `$DD_GAME_DIR`, else Steam detection (registry +
/// `libraryfolders.vdf`); empty when neither finds it (then `Session::new`
/// reports it).
pub fn default_game_dir() -> PathBuf {
    std::env::var_os("DD_GAME_DIR")
        .map(PathBuf::from)
        .or_else(|| detection().game_dir)
        .unwrap_or_default()
}

pub fn detection() -> dd_save::steam::Detection {
    dd_save::steam::detect_system(&dd_save::steam::SteamConfig::default())
}

pub fn canon_text(p: &Path) -> String {
    dd_save::steam::canonical_text(p)
}

/// The nearest ancestor of `p` that holds a `.git` entry.
pub fn git_root(p: &Path) -> Option<PathBuf> {
    p.ancestors()
        .find(|a| a.join(".git").exists())
        .map(Path::to_path_buf)
}

/// Refuses an output folder inside the Steam save tree, any `profile_N`
/// folder, the save folder being read or the game install (review
/// 2026-12-12 M-5: rule 1, nothing is written there).
pub fn check_out_dir(out: &Path, save_dir: Option<&Path>, game_dir: &Path) -> Result<(), String> {
    let det = detection();
    let mut forbidden: Vec<String> = det
        .accounts
        .iter()
        .filter_map(|a| a.remote_dir.as_deref().map(canon_text))
        .collect();
    if let Some(s) = save_dir {
        forbidden.push(canon_text(s));
        if let Some(remote) = s.parent() {
            forbidden.push(canon_text(remote));
        }
    }
    if !game_dir.as_os_str().is_empty() {
        forbidden.push(canon_text(game_dir));
    }
    if dd_save::steam::has_parent_dir(out) {
        return Err(format!("--out-dir {} must not contain '..'", out.display()));
    }
    let o = canon_text(out);
    // Inside a git working tree, output only under a `logs` folder (git-
    // ignored), so frames and logs cannot end up in a commit.
    if let Some(root) = git_root(Path::new(&o))
        && !Path::new(&o)
            .strip_prefix(&root)
            .ok()
            .is_some_and(|rel| rel.components().any(|c| c.as_os_str() == "logs"))
    {
        return Err(format!(
            "--out-dir {} is inside a git working tree but not under a logs folder",
            out.display()
        ));
    }
    let mentions_save_tree = dd_save::folder::path_mentions_profile_zero(out)
        || o.to_ascii_lowercase().contains("262060");
    if mentions_save_tree || dd_save::steam::path_inside_any(&o, &forbidden) {
        return Err(format!(
            "--out-dir {} is inside the save or game folders; choose another folder",
            out.display()
        ));
    }
    Ok(())
}

/// D-064: the watched slot's parent folder, if it is the save folder of an
/// account that Steam detection reports (canonical paths compared).
/// Anything else (a copy, another folder) keeps the first-click gate shut.
pub fn detected_slot_root(save_dir: &Path) -> Option<PathBuf> {
    let parent = std::fs::canonicalize(save_dir.parent()?).ok()?;
    let det = dd_save::steam::detect_system(&dd_save::steam::SteamConfig::default());
    det.accounts
        .iter()
        .filter_map(|a| a.remote_dir.as_deref())
        .filter_map(|d| std::fs::canonicalize(d).ok())
        .any(|d| d == parent)
        .then_some(parent)
}
