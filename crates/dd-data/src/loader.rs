//! Install-directory loading: discovery, decoding and merging.
//!
//! Nothing here writes to the install folder: files are only listed and read
//! (CLAUDE.md rule 1).

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fs;
use std::path::{Path, PathBuf};

use crate::brains::{self, Brain};
use crate::buffs::{self, Buff};
use crate::diag::{Diagnostics, Error, FileKind, IssueCode, LoadReport};
use crate::effects::{self, Effect};
use crate::hero::{self, HeroClass};
use crate::monster::{self, Monster};
use crate::quirks::{self, Quirk};
use crate::rules::{self, Rules};
use crate::traits::{self, Trait};
use crate::trinkets::{self, Trinket};

/// Environment variable naming the install directory.
pub const INSTALL_DIR_ENV: &str = "DD_GAME_DIR";

/// The install directory from `DD_GAME_DIR`, if set. There is no built-in
/// default path (no user's drive layout in the code); callers fall back to
/// Steam detection (`dd_save::steam::detect_system`).
pub fn default_install_dir() -> Option<PathBuf> {
    std::env::var_os(INSTALL_DIR_ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Options for [`load_dir_with`].
#[derive(Debug, Clone, Default)]
pub struct LoadOptions {
    /// Fail with [`Error::Strict`] if any error-level issue was found.
    pub strict: bool,
    /// Also treat unknown fields and records as errors (implies a failure in
    /// strict mode).
    pub deny_unknown: bool,
}

/// Everything loaded from an install, keyed by the game's internal ids.
///
/// When an id appears in several files (base game and DLC copies), the first
/// definition wins (base game before `dlc/`, then by path) and a
/// [`IssueCode::DuplicateId`] warning is recorded.
#[derive(Debug, Clone, Default)]
pub struct GameData {
    /// The directory that was loaded.
    pub root: PathBuf,
    /// Hero classes by class id (`crusader`).
    pub heroes: BTreeMap<String, HeroClass>,
    /// Monsters by variant id (`skeleton_common_A`).
    pub monsters: BTreeMap<String, Monster>,
    /// Effects by name (the key skills refer to).
    pub effects: BTreeMap<String, Effect>,
    /// Effects from `effects/mode.effects.darkest` (outside `modes/`): the
    /// install keeps a second definition of about 26 base effects there,
    /// 11 of them with other numbers [confirmed-install]. Which of the two
    /// the game uses in the default mode is not known [guess: the mode
    /// file overrides]; they are kept apart and not merged into
    /// [`GameData::effects`].
    pub mode_effects: BTreeMap<String, Effect>,
    /// Buffs by id.
    pub buffs: BTreeMap<String, Buff>,
    /// Quirks (and diseases) by id.
    pub quirks: BTreeMap<String, Quirk>,
    /// Overstress traits by id.
    pub traits: BTreeMap<String, Trait>,
    /// Trinkets by id (`trinkets/*.json`; written against the documented
    /// format, not yet checked on a real install [unverified]).
    pub trinkets: BTreeMap<String, Trinket>,
    /// Monster brains by id.
    pub brains: BTreeMap<String, Brain>,
    /// `shared/rules.json`, if present and readable.
    pub rules: Option<Rules>,
    /// Counts, issues and unknown fields found while loading.
    pub report: LoadReport,
}

/// Loads an install directory, recovering from per-file and per-field
/// problems (see [`GameData::report`]). Equivalent to [`load_dir_with`] with
/// default options.
pub fn load_dir(path: impl AsRef<Path>) -> Result<GameData, Error> {
    load_dir_with(path, &LoadOptions::default())
}

/// Directories that never hold data this crate reads.
const SKIP_DIRS: &[&str] = &[
    // Per-mode override layers (`modes/radiant`, `modes/new_game_plus`,
    // `dlc/**/modes/bloodmoon`): copies of base effects, rules and monsters
    // with other numbers [confirmed-install]. Merging them into the base
    // set would replace or duplicate base definitions; they are not loaded.
    "modes",
    "mods",
    "addons",
    "tools",
    "localization",
    "_windows",
    "_windowsnosteam",
    "audio",
    "fonts",
    "images",
    "overlays",
    "panels",
    "shaders",
    "video",
    "maps",
    "scripts",
    "dungeons",
    "campaign",
    "curios",
    "loot",
    "upgrades",
    "inventory",
    "fx",
    "colours",
    "cursors",
    "dlc_mod",
];

const MAX_DEPTH: usize = 12;
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// Like [`load_dir`] with explicit options.
pub fn load_dir_with(path: impl AsRef<Path>, opts: &LoadOptions) -> Result<GameData, Error> {
    let root = path.as_ref();
    let meta = fs::metadata(root).map_err(|source| Error::BadRoot {
        path: root.to_path_buf(),
        source,
    })?;
    if !meta.is_dir() {
        return Err(Error::BadRoot {
            path: root.to_path_buf(),
            source: std::io::Error::new(std::io::ErrorKind::NotADirectory, "not a directory"),
        });
    }

    let mut data = GameData {
        root: root.to_path_buf(),
        ..GameData::default()
    };
    let (found, walk_diag) = discover(root);
    data.report.absorb(walk_diag, Path::new(""));

    for f in &found {
        let mut diag = Diagnostics::new();
        let abs = root.join(&f.rel);
        let Some(text) = read_text(&abs, &mut diag) else {
            data.report.absorb(diag, &f.rel);
            continue;
        };
        match f.kind {
            FileKind::Hero => {
                let h = hero::parse_hero(&f.id, &text, &mut diag);
                insert_unique(&mut data.heroes, h.id.clone(), h, "hero class", &mut diag);
            }
            FileKind::Monster => {
                let mut m = monster::parse_monster(&f.id, &text, &mut diag);
                m.family = f.family.clone();
                insert_unique(&mut data.monsters, m.id.clone(), m, "monster", &mut diag);
            }
            FileKind::Effects => {
                let (list, _other) = effects::parse_effects(&text, &mut diag);
                let is_mode_file = f.id.eq_ignore_ascii_case("mode.effects.darkest");
                let map = if is_mode_file {
                    &mut data.mode_effects
                } else {
                    &mut data.effects
                };
                for e in list {
                    insert_unique(map, e.name.clone(), e, "effect", &mut diag);
                }
            }
            FileKind::Buffs => {
                for b in buffs::parse_buffs(&text, &mut diag) {
                    insert_unique(&mut data.buffs, b.id.clone(), b, "buff", &mut diag);
                }
            }
            FileKind::Quirks => {
                for q in quirks::parse_quirks(&text, &mut diag) {
                    insert_unique(&mut data.quirks, q.id.clone(), q, "quirk", &mut diag);
                }
            }
            FileKind::Traits => {
                for t in traits::parse_traits(&text, &mut diag) {
                    insert_unique(&mut data.traits, t.id.clone(), t, "trait", &mut diag);
                }
            }
            FileKind::Trinkets => {
                for t in trinkets::parse_trinkets(&text, &mut diag) {
                    insert_unique(&mut data.trinkets, t.id.clone(), t, "trinket", &mut diag);
                }
            }
            FileKind::Brains => {
                for b in brains::parse_brains(&text, &mut diag) {
                    insert_unique(
                        &mut data.brains,
                        b.id.clone(),
                        b,
                        "monster brain",
                        &mut diag,
                    );
                }
            }
            FileKind::Rules => {
                if let Some(r) = rules::parse_rules(&text, &mut diag)
                    && data.rules.is_none()
                {
                    data.rules = Some(r);
                }
            }
        }
        *data.report.files.entry(f.kind).or_insert(0) += 1;
        data.report.absorb(diag, &f.rel);
    }

    if found.is_empty() {
        return Err(Error::NoData(root.to_path_buf()));
    }
    let errors = data.report.error_count();
    let unknown = data.report.unknown_fields.len() + data.report.unknown_records.len();
    if opts.strict && (errors > 0 || (opts.deny_unknown && unknown > 0)) {
        let first = data
            .report
            .issues
            .iter()
            .find(|i| i.severity == crate::diag::Severity::Error)
            .cloned()
            .unwrap_or_else(|| crate::diag::Issue {
                severity: crate::diag::Severity::Error,
                code: IssueCode::BadValue,
                file: None,
                pos: None,
                path: None,
                message: format!("{unknown} unknown field/record kinds (deny_unknown)"),
            });
        return Err(Error::Strict {
            count: errors + usize::from(errors == 0),
            first: Box::new(first),
        });
    }
    Ok(data)
}

/// A data file found under the install root.
pub(crate) struct Found {
    pub(crate) rel: PathBuf,
    pub(crate) kind: FileKind,
    pub(crate) id: String,
    pub(crate) family: Option<String>,
}

/// Lists the data files under `root` in load order: base game first, DLC
/// after, each group sorted by path. Read-only; problems go to the returned
/// diagnostics.
pub(crate) fn discover(root: &Path) -> (Vec<Found>, Diagnostics) {
    let mut found = Vec::new();
    let mut diag = Diagnostics::new();
    walk(root, Path::new(""), 0, &mut found, &mut diag);
    found.sort_by(|a, b| {
        let a_dlc = a.rel.starts_with("dlc");
        let b_dlc = b.rel.starts_with("dlc");
        a_dlc.cmp(&b_dlc).then_with(|| a.rel.cmp(&b.rel))
    });
    (found, diag)
}

fn walk(root: &Path, rel: &Path, depth: usize, out: &mut Vec<Found>, diag: &mut Diagnostics) {
    if depth > MAX_DEPTH {
        return;
    }
    let dir = root.join(rel);
    let entries = match fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) => {
            // The root itself was checked by the caller; deeper failures are
            // reported but do not stop the load.
            diag.error(
                IssueCode::Io,
                None,
                format!("cannot list {}: {e}", dir.display()),
            );
            return;
        }
    };
    let mut names: Vec<(String, bool)> = Vec::new();
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        let name = entry.file_name().to_string_lossy().into_owned();
        if ft.is_dir() {
            names.push((name, true));
        } else if ft.is_file() {
            names.push((name, false));
        }
        // Symlinks and special files are skipped: no cycles, no surprises.
    }
    names.sort();
    for (name, is_dir) in names {
        let child = rel.join(&name);
        if is_dir {
            // `campaign`, `dungeons`, `inventory`, ... hold other data at the
            // top level only; `dlc/**` copies of them are skipped the same way.
            if SKIP_DIRS.contains(&name.to_ascii_lowercase().as_str()) {
                continue;
            }
            walk(root, &child, depth + 1, out, diag);
        } else if let Some(f) = classify(&child) {
            out.push(f);
        }
    }
}

fn dir_name(p: &Path) -> Option<String> {
    p.file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
}

fn classify(rel: &Path) -> Option<Found> {
    let name = rel.file_name()?.to_string_lossy().into_owned();
    let lower = name.to_ascii_lowercase();
    let parent = rel.parent().unwrap_or(Path::new(""));
    let make = |kind, id: String, family| Found {
        rel: rel.to_path_buf(),
        kind,
        id,
        family,
    };
    if let Some(stem) = lower.strip_suffix(".info.darkest") {
        // Keep the original case of the id.
        let id = name[..stem.len()].to_owned();
        if parent.parent().and_then(dir_name).as_deref() == Some("heroes") {
            return Some(make(FileKind::Hero, id, None));
        }
        let family = parent.parent()?;
        if family.parent().and_then(dir_name).as_deref() == Some("monsters") {
            let fam = family.file_name().map(|s| s.to_string_lossy().into_owned());
            return Some(make(FileKind::Monster, id, fam));
        }
        return None;
    }
    if lower.ends_with(".effects.darkest") {
        return Some(make(FileKind::Effects, name, None));
    }
    if lower.ends_with(".buffs.json") {
        return Some(make(FileKind::Buffs, name, None));
    }
    if lower.ends_with("quirk_library.json") {
        return Some(make(FileKind::Quirks, name, None));
    }
    if lower.ends_with("trait_library.json") {
        return Some(make(FileKind::Traits, name, None));
    }
    if lower.ends_with(".monster_brains.json") {
        return Some(make(FileKind::Brains, name, None));
    }
    // `trinkets/*.entries.trinkets.json` (also under `dlc/**`); the sibling
    // rarities, starting and sets files are not read.
    if lower.ends_with(".entries.trinkets.json") {
        return Some(make(FileKind::Trinkets, name, None));
    }
    if lower == "rules.json"
        && dir_name(parent).as_deref() == Some("shared")
        && parent.components().count() == 1
    {
        return Some(make(FileKind::Rules, name, None));
    }
    None
}

fn insert_unique<T>(
    map: &mut BTreeMap<String, T>,
    key: String,
    value: T,
    what: &str,
    diag: &mut Diagnostics,
) {
    match map.entry(key) {
        Entry::Vacant(slot) => {
            slot.insert(value);
        }
        Entry::Occupied(slot) => diag.warn(
            IssueCode::DuplicateId,
            None,
            format!(
                "{what} `{}` is already defined; this later definition is ignored",
                slot.key()
            ),
        ),
    }
}

pub(crate) fn read_text(path: &Path, diag: &mut Diagnostics) -> Option<String> {
    match fs::metadata(path) {
        Ok(m) if m.len() > MAX_FILE_BYTES => {
            diag.error(
                IssueCode::Io,
                None,
                format!(
                    "file is {} bytes; larger than the {MAX_FILE_BYTES} byte limit",
                    m.len()
                ),
            );
            return None;
        }
        Err(e) => {
            diag.error(IssueCode::Io, None, format!("cannot stat file: {e}"));
            return None;
        }
        Ok(_) => {}
    }
    match fs::read(path) {
        Ok(bytes) => decode_text(&bytes, diag),
        Err(e) => {
            diag.error(IssueCode::Io, None, format!("cannot read file: {e}"));
            None
        }
    }
}

/// Decodes file bytes: UTF-8 (BOM allowed), UTF-16 with BOM, lossy UTF-8 with
/// a warning; binary content (NUL bytes) is rejected.
pub(crate) fn decode_text(bytes: &[u8], diag: &mut Diagnostics) -> Option<String> {
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        let le = bytes[0] == 0xFF;
        let body = &bytes[2..];
        if !body.len().is_multiple_of(2) {
            diag.warn(
                IssueCode::Encoding,
                None,
                "UTF-16 file has an odd number of bytes; the last byte is ignored",
            );
        }
        let units: Vec<u16> = body
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| {
                if le {
                    u16::from_le_bytes(c)
                } else {
                    u16::from_be_bytes(c)
                }
            })
            .collect();
        return match String::from_utf16(&units) {
            Ok(s) => Some(s),
            Err(_) => {
                diag.warn(IssueCode::Encoding, None, "invalid UTF-16; decoded lossily");
                Some(String::from_utf16_lossy(&units))
            }
        };
    }
    if bytes.contains(&0) {
        // The Arena (multiplayer) DLC ships its brain and trait libraries in
        // a binary form under the usual text names [confirmed-install]. A
        // binary file is not readable data, not damaged data: a warning.
        diag.warn(
            IssueCode::Encoding,
            None,
            "file looks binary (contains NUL bytes); skipped",
        );
        return None;
    }
    match String::from_utf8(bytes.to_vec()) {
        Ok(s) => Some(s),
        Err(e) => {
            diag.warn(
                IssueCode::Encoding,
                None,
                format!(
                    "invalid UTF-8 at byte {}; decoded lossily",
                    e.utf8_error().valid_up_to()
                ),
            );
            Some(String::from_utf8_lossy(bytes).into_owned())
        }
    }
}

/// `new_game_plus_monster_max_hp_modifier` of the campaign modes whose
/// override layer the loader skips (see `SKIP_DIRS`), keyed by the save's
/// `game_mode` word: `new_game_plus` from `modes/new_game_plus/shared/
/// rules.json`, `bloodmoon` from `dlc/**/modes/bloodmoon/shared/rules.json`
/// (the first found). Modes without a layer (`darkest`, `radiant`) are not
/// listed; the caller decides what that means. Read-only; unreadable files
/// are skipped.
pub fn mode_monster_max_hp_modifiers(root: impl AsRef<Path>) -> BTreeMap<String, f64> {
    let root = root.as_ref();
    let mut out = BTreeMap::new();
    let read = |p: &Path| -> Option<f64> {
        let text = fs::read_to_string(p).ok()?;
        let v: serde_json::Value = serde_json::from_str(&text).ok()?;
        v.get("new_game_plus_monster_max_hp_modifier")?.as_f64()
    };
    if let Some(m) = read(&root.join("modes/new_game_plus/shared/rules.json")) {
        out.insert("new_game_plus".to_owned(), m);
    }
    // dlc/<dlc>/[features/<feature>/]modes/bloodmoon/shared/rules.json
    let mut stack = vec![(root.join("dlc"), 0u8)];
    let mut found = None;
    while let Some((dir, depth)) = stack.pop() {
        if found.is_some() || depth > 4 {
            continue;
        }
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        let mut subs: Vec<PathBuf> = rd
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.path())
            .collect();
        subs.sort();
        for d in subs.into_iter().rev() {
            if d.file_name().is_some_and(|n| n == "modes") {
                if let Some(m) = read(&d.join("bloodmoon/shared/rules.json")) {
                    found = Some(m);
                }
            } else {
                stack.push((d, depth + 1));
            }
        }
    }
    if let Some(m) = found {
        out.insert("bloodmoon".to_owned(), m);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_paths() {
        let k = |p: &str| classify(Path::new(p)).map(|f| (f.kind, f.id, f.family));
        assert_eq!(
            k("heroes/crusader/crusader.info.darkest"),
            Some((FileKind::Hero, "crusader".into(), None))
        );
        assert_eq!(
            k("dlc/580100_x/features/y/heroes/flagellant/flagellant.info.darkest").map(|t| t.0),
            Some(FileKind::Hero)
        );
        assert_eq!(
            k("monsters/skeleton_common/skeleton_common_A/skeleton_common_A.info.darkest"),
            Some((
                FileKind::Monster,
                "skeleton_common_A".into(),
                Some("skeleton_common".into())
            ))
        );
        assert_eq!(
            k("effects/base.effects.darkest").map(|t| t.0),
            Some(FileKind::Effects)
        );
        assert_eq!(
            k("shared/buffs/base.buffs.json").map(|t| t.0),
            Some(FileKind::Buffs)
        );
        assert_eq!(
            k("shared/quirk/quirk_library.json").map(|t| t.0),
            Some(FileKind::Quirks)
        );
        assert_eq!(
            k("dlc/a/shared/trait/x.trait_library.json").map(|t| t.0),
            Some(FileKind::Traits)
        );
        assert_eq!(
            k("raid/ai/base.monster_brains.json").map(|t| t.0),
            Some(FileKind::Brains)
        );
        assert_eq!(k("shared/rules.json").map(|t| t.0), Some(FileKind::Rules));
        assert_eq!(
            k("trinkets/base.entries.trinkets.json").map(|t| t.0),
            Some(FileKind::Trinkets)
        );
        assert_eq!(
            k("dlc/a/trinkets/x.entries.trinkets.json").map(|t| t.0),
            Some(FileKind::Trinkets)
        );
        assert!(k("trinkets/base.rarities.trinkets.json").is_none());
        assert!(k("trinkets/base.sets.trinkets.json").is_none());
        assert!(k("dlc/a/shared/rules.json").is_none());
        assert!(k("heroes/crusader/crusader.art.darkest").is_none());
        assert!(k("random/file.info.darkest").is_none());
        assert!(k("monsters/x.info.darkest").is_none());
    }

    #[test]
    fn decoding() {
        let mut d = Diagnostics::new();
        assert_eq!(decode_text(b"abc", &mut d).as_deref(), Some("abc"));
        assert!(d.issues.is_empty());
        let utf16: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain("hi".encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        assert_eq!(decode_text(&utf16, &mut d).as_deref(), Some("hi"));
        // Binary content is skipped with a warning (the Arena DLC ships
        // binary libraries under text names).
        assert!(decode_text(b"a\0b", &mut d).is_none());
        assert_eq!(d.error_count(), 0);
        assert_eq!(d.issues.len(), 1);
        let mut d = Diagnostics::new();
        assert!(
            decode_text(&[b'a', 0xC3, 0x28], &mut d)
                .unwrap()
                .starts_with('a')
        );
        assert_eq!(d.issues.len(), 1);
        assert_eq!(d.issues[0].severity, crate::diag::Severity::Warning);
    }

    #[test]
    fn default_dir_is_only_from_the_environment() {
        if std::env::var_os(INSTALL_DIR_ENV).is_none() {
            assert_eq!(default_install_dir(), None);
        }
    }

    #[test]
    fn loads_trinkets_and_their_buffs_from_a_synthetic_install() {
        let root = std::env::temp_dir().join(format!(
            "dd-data-trinkets-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let put = |rel: &str, text: &str| {
            let p = root.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, text).unwrap();
        };
        put(
            "shared/buffs/base.buffs.json",
            r#"{"buffs":[{"id":"syn_charm_0","stat_type":"combat_stat_add","stat_sub_type":"attack_rating","amount":0.05,"rule_type":"always"}]}"#,
        );
        put(
            "trinkets/base.entries.trinkets.json",
            r#"{"entries":[{"id":"syn_charm","buffs":["syn_charm_0","syn_gone"],"hero_class_requirements":["crusader"],"rarity":"rare"}]}"#,
        );
        put(
            "trinkets/base.rarities.trinkets.json",
            r#"{"rarities":[{"id":"rare","award_category":"universal"}]}"#,
        );
        put(
            "dlc/1_x/trinkets/dlc.entries.trinkets.json",
            r#"{"entries":[{"id":"syn_dlc","buffs":[]},{"id":"syn_charm","buffs":[]}]}"#,
        );
        let d = load_dir(&root).unwrap();
        let _ = fs::remove_dir_all(&root);
        assert_eq!(d.trinkets.len(), 2);
        // First definition wins (base before DLC).
        assert_eq!(d.trinkets["syn_charm"].buffs.len(), 2);
        assert_eq!(d.trinkets["syn_charm"].rarity.as_deref(), Some("rare"));
        assert_eq!(d.report.files[&FileKind::Trinkets], 2);
        // The dangling check names the missing buff and nothing else.
        let dangling = d.dangling_references();
        assert_eq!(dangling.len(), 1, "{dangling:?}");
        assert_eq!(dangling[0].missing, "syn_gone");
        assert!(dangling[0].from.contains("trinket syn_charm"));
    }

    #[test]
    fn mode_monster_max_hp_modifiers_read_the_skipped_mode_layers() {
        let root = std::env::temp_dir().join(format!(
            "dd-data-modes-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let put = |rel: &str, text: &str| {
            let p = root.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, text).unwrap();
        };
        assert!(mode_monster_max_hp_modifiers(&root).is_empty());
        put(
            "shared/rules.json",
            r#"{"new_game_plus_monster_max_hp_modifier": 0.15}"#,
        );
        put(
            "modes/new_game_plus/shared/rules.json",
            r#"{"new_game_plus_monster_max_hp_modifier": 0.2}"#,
        );
        put(
            "dlc/1_x/features/x/modes/bloodmoon/shared/rules.json",
            r#"{"new_game_plus_monster_max_hp_modifier": 0.25}"#,
        );
        put("modes/radiant/shared/rules.json", r#"{"other": 1}"#);
        let m = mode_monster_max_hp_modifiers(&root);
        let _ = fs::remove_dir_all(&root);
        assert_eq!(m.len(), 2, "{m:?}");
        assert_eq!(m["new_game_plus"], 0.2);
        assert_eq!(m["bloodmoon"], 0.25);
    }
}
