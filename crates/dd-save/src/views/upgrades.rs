//! Views over `persist.upgrades.json` and `persist.loading_screen.json`.
//!
//! In build 28385 both files are **plain-text JSON** ([`crate::textjson`]), while
//! older builds wrote `persist.upgrades.json` as binary DSON. The two schemas
//! differ and both are handled here:
//!
//! | | binary DSON (build 25688) | text JSON (build 28385) |
//! |---|---|---|
//! | purchases | `purchases.<n>` (index keys) | `data.purchases.<id>` (keys like `crusader.smite`) |
//! | `requirement_code` | one character | one-character string |
//! | `tree_id` | name hash | same 32 bits (values above `i32::MAX` wrap, see [`crate::textjson`]) |
//!
//! The views look in `data` first and fall back to the root, so one accessor
//! serves both. Text JSON entries carry their purchase id in the key
//! ([`UpgradeEntry::id`]); binary entries only a hashed `tree_id`.

use crate::dson::{Document, Object, Value};

use super::{ViewError, root_of};

/// `persist.upgrades.json` (either format).
#[derive(Clone, Copy, Debug)]
pub struct UpgradesView<'a> {
    root: &'a Object,
}

impl<'a> UpgradesView<'a> {
    /// Wrap a decoded `persist.upgrades.json`.
    pub fn new(doc: &'a Document) -> Result<Self, ViewError> {
        Ok(UpgradesView {
            root: root_of(doc)?,
        })
    }

    /// The whole root object, including fields this view does not model.
    pub fn raw(&self) -> &'a Object {
        self.root
    }

    /// `version`.
    pub fn version(&self) -> Option<i32> {
        self.root.i32("version")
    }

    /// Every purchase entry in file order.
    pub fn entries(&self) -> Vec<UpgradeEntry<'a>> {
        let Some(purchases) = self.payload().object("purchases") else {
            return Vec::new();
        };
        purchases
            .nodes()
            .iter()
            .filter_map(|n| {
                let raw = n.value.as_object()?;
                Some(UpgradeEntry { key: &n.name, raw })
            })
            .collect()
    }

    /// How many entries have `is_purchased` true.
    pub fn purchased_count(&self) -> usize {
        self.entries()
            .iter()
            .filter(|e| e.is_purchased() == Some(true))
            .count()
    }

    /// Whether the text-JSON style id `id` (for example `crusader.smite`) is
    /// purchased. `None` when no entry has that key (binary files never do).
    pub fn is_purchased(&self, id: &str) -> Option<bool> {
        self.entries()
            .into_iter()
            .find(|e| e.key == id)?
            .is_purchased()
    }

    fn payload(&self) -> &'a Object {
        self.root.object("data").unwrap_or(self.root)
    }
}

/// One purchase.
#[derive(Clone, Copy, Debug)]
pub struct UpgradeEntry<'a> {
    key: &'a str,
    raw: &'a Object,
}

impl<'a> UpgradeEntry<'a> {
    /// The entry's key: the purchase id in text JSON (`crusader.smite`), a
    /// decimal index in binary files.
    pub fn key(&self) -> &'a str {
        self.key
    }

    /// The raw entry.
    pub fn raw(&self) -> &'a Object {
        self.raw
    }

    /// The purchase id, when the key is one (text JSON); `None` for the decimal
    /// index keys of binary files.
    pub fn id(&self) -> Option<&'a str> {
        (!self.key.bytes().all(|b| b.is_ascii_digit())).then_some(self.key)
    }

    /// `tree_id`: a name hash (as the 32 bits stored).
    pub fn tree_id(&self) -> Option<i32> {
        self.raw.i32("tree_id")
    }

    /// `instance_number`: as stored.
    pub fn instance_number(&self) -> Option<i32> {
        self.raw.i32("instance_number")
    }

    /// `requirement_code`: one character in both formats.
    pub fn requirement_code(&self) -> Option<char> {
        match self.raw.get("requirement_code")? {
            Value::Char(c) => Some(*c),
            Value::Str(s) => {
                let mut chars = s.chars();
                let first = chars.next()?;
                chars.next().is_none().then_some(first)
            }
            _ => None,
        }
    }

    /// `is_purchased`.
    pub fn is_purchased(&self) -> Option<bool> {
        self.raw.bool("is_purchased")
    }
}

/// `persist.loading_screen.json` (plain-text JSON in build 28385).
#[derive(Clone, Copy, Debug)]
pub struct LoadingScreenView<'a> {
    root: &'a Object,
}

impl<'a> LoadingScreenView<'a> {
    /// Wrap a decoded `persist.loading_screen.json`.
    pub fn new(doc: &'a Document) -> Result<Self, ViewError> {
        Ok(LoadingScreenView {
            root: root_of(doc)?,
        })
    }

    /// The whole root object, including fields this view does not model.
    pub fn raw(&self) -> &'a Object {
        self.root
    }

    /// `version`.
    pub fn version(&self) -> Option<i32> {
        self.root.i32("version")
    }

    /// `background_texture_path`: a game asset path, such as one of the
    /// `loading_screen/*.png` images (a game id, not player text).
    pub fn background_texture_path(&self) -> Option<&'a str> {
        self.payload().str("background_texture_path")
    }

    /// `title_id`: a string-table name hash.
    pub fn title_id(&self) -> Option<i32> {
        self.payload().i32("title_id")
    }

    /// `tip_id`: a string-table name hash.
    pub fn tip_id(&self) -> Option<i32> {
        self.payload().i32("tip_id")
    }

    /// `narration_entry_id`: as stored (0 when none).
    pub fn narration_entry_id(&self) -> Option<i32> {
        self.payload().i32("narration_entry_id")
    }

    fn payload(&self) -> &'a Object {
        self.root.object("data").unwrap_or(self.root)
    }
}
