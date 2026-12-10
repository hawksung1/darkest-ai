//! Name hashes: the game stores many ids as a 32-bit hash of a string.
//!
//! The hash is `h = h * 53 + byte` over the UTF-8 bytes with 32-bit wrapping
//! arithmetic (format spec `docs/dson.md` of robojumper/DarkestDungeonSaveEditor;
//! verified against `crypts` in `docs/research/save-inspection.md` section 5).
//! A hash cannot be reversed, so a [`NameTable`] only knows the names it was
//! given. Unknown hashes stay numbers: nothing is guessed.
//!
//! [`NameTable::builtin`] carries the list shipped with the upstream save editor
//! (`names_cache.txt`, robojumper, MIT OR Apache-2.0; see
//! `src/data/NAMES_NOTICE.md`), which covers hero classes, monsters, dungeons,
//! trinkets, buildings and so on. Feed more names from the installed game data
//! with [`NameTable::extend`].

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

/// The game's string hash.
pub fn name_hash(name: &str) -> i32 {
    name.bytes().fold(0i32, |acc, b| {
        acc.wrapping_mul(53).wrapping_add(i32::from(b))
    })
}

/// A lookup from name hash to name.
#[derive(Clone, Debug, Default)]
pub struct NameTable {
    names: HashMap<i32, String>,
    /// Hashes claimed by two different names; never resolved.
    ambiguous: HashSet<i32>,
}

impl NameTable {
    /// An empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// The table built from the bundled upstream names list (parsed once).
    pub fn builtin() -> &'static NameTable {
        static TABLE: OnceLock<NameTable> = OnceLock::new();
        TABLE.get_or_init(|| {
            let mut table = NameTable::new();
            table.extend(
                include_str!("data/names_cache.txt")
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty()),
            );
            table
        })
    }

    /// Add names. If two different names share a hash, the hash becomes
    /// ambiguous and resolves to nothing rather than to a coin flip.
    pub fn extend<'a>(&mut self, names: impl IntoIterator<Item = &'a str>) {
        for name in names {
            let hash = name_hash(name);
            match self.names.get(&hash) {
                Some(existing) if existing != name => {
                    self.ambiguous.insert(hash);
                }
                Some(_) => {}
                None => {
                    self.names.insert(hash, name.to_owned());
                }
            }
        }
    }

    /// The name for `hash`, if known and unambiguous.
    pub fn resolve(&self, hash: i32) -> Option<&str> {
        if self.ambiguous.contains(&hash) {
            return None;
        }
        self.names.get(&hash).map(String::as_str)
    }

    /// Number of distinct hashes the table can resolve.
    pub fn len(&self) -> usize {
        self.names.len() - self.ambiguous.len()
    }

    /// Whether the table resolves nothing.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_matches_values_verified_in_real_saves() {
        // From docs/research/save-inspection.md section 5 and the upstream docs.
        assert_eq!(name_hash("crypts"), -630_469_331);
        assert_eq!(name_hash("jester"), -2_101_527_251);
        assert_eq!(name_hash(""), 0);
    }

    #[test]
    fn hash_agrees_with_the_vendored_library() {
        for s in ["base_root", "warrens", "crusader", "ünïcode", "a b"] {
            assert_eq!(name_hash(s), ddsavelib::name_hash(s), "{s}");
        }
    }

    #[test]
    fn builtin_table_resolves_known_ids_and_not_unknown_ones() {
        let table = NameTable::builtin();
        assert!(table.len() > 3000);
        assert_eq!(table.resolve(name_hash("jester")), Some("jester"));
        assert_eq!(table.resolve(12345), None);
    }

    #[test]
    fn colliding_names_are_not_resolved() {
        // "a" * 53 + ... : craft two names with the same hash by wrapping.
        // name_hash("\u{0}x") == name_hash("x") because a leading NUL adds 0.
        let mut table = NameTable::new();
        table.extend(["x", "\u{0}x"]);
        assert_eq!(name_hash("x"), name_hash("\u{0}x"));
        assert_eq!(table.resolve(name_hash("x")), None);
        assert_eq!(table.len(), 0);
    }
}
