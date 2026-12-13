//! Trinkets: `trinkets/*.entries.trinkets.json` (also under `dlc/**`).
//!
//! Format measured read-only on an install (coordinator report 2026-12-13,
//! format only): `{"entries": [{"id": str, "buffs": [buff ids],
//! "hero_class_requirements": [class ids] (0 or 1), "rarity": str, "price":
//! int, "limit": int 0..3, "origin_dungeon": "" | crypts | warrens |
//! weald}]}`. Every buff id resolves in the buff library
//! (`shared/buffs/*.buffs.json`, DLC copies included). The sibling files
//! `*.rarities.trinkets.json`, `*.starting.trinkets.json` and
//! `*.sets.trinkets.json` are not loaded (set membership is unknown
//! [unverified]). Other keys are kept in [`Trinket::extra`] and counted as
//! unknown.

use crate::diag::Diagnostics;
use crate::json::{JReader, JsonMap, entries, missing_key, parse_root};

/// One trinket.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Trinket {
    /// `id`
    pub id: String,
    /// `buffs`: buff ids, resolved against the buff library.
    pub buffs: Vec<String>,
    /// `hero_class_requirements`: class ids that may equip it (empty = any).
    pub hero_class_requirements: Vec<String>,
    /// `rarity` (one of 14 ids in `*.rarities.trinkets.json`).
    pub rarity: Option<String>,
    /// `price` (sale value).
    pub price: Option<f64>,
    /// `limit`: how many may exist at once (0..3).
    pub limit: Option<f64>,
    /// `origin_dungeon`
    pub origin_dungeon: Option<String>,
    /// Unmodelled keys.
    pub extra: JsonMap,
}

pub(crate) const SCOPE: &str = "trinket";

/// Parses a trinket file.
pub fn parse_trinkets(text: &str, diag: &mut Diagnostics) -> Vec<Trinket> {
    let Some(root) = parse_root(text, diag) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (i, obj) in entries(&root, "entries", "trinkets.file", &[], diag) {
        let mut r = JReader::new(obj, format!("trinkets[{i}]"), SCOPE, diag);
        let id = r.string("id");
        let t = Trinket {
            id: id.clone().unwrap_or_default(),
            buffs: r.strings("buffs").unwrap_or_default(),
            hero_class_requirements: r.strings("hero_class_requirements").unwrap_or_default(),
            rarity: r.string("rarity"),
            price: r.f64("price"),
            limit: r.f64("limit"),
            origin_dungeon: r.string("origin_dungeon"),
            extra: r.finish(),
        };
        match id {
            Some(_) => out.push(t),
            None => missing_key(diag, &format!("trinkets[{i}]"), "id"),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_trinkets() {
        let mut d = Diagnostics::new();
        let t = parse_trinkets(
            r#"{"entries":[
              {"id":"syn_charm","buffs":["syn_charm_0","syn_charm_1"],"hero_class_requirements":["crusader"],"rarity":"rare","price":1250,"limit":1,"origin_dungeon":"crypts","set":"x"},
              {"id":"bare"},
              {"rarity":"common"}
            ]}"#,
            &mut d,
        );
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].buffs, ["syn_charm_0", "syn_charm_1"]);
        assert_eq!(t[0].hero_class_requirements, ["crusader"]);
        assert_eq!(t[0].rarity.as_deref(), Some("rare"));
        assert_eq!(t[0].price, Some(1250.0));
        assert_eq!(t[0].extra.len(), 1);
        assert!(t[1].buffs.is_empty() && t[1].rarity.is_none());
        assert_eq!(d.error_count(), 1);
    }

    #[test]
    fn wrong_shapes_do_not_panic() {
        for text in ["", "{}", "{\"entries\":3}", "[", "{\"entries\":[1,null]}"] {
            let mut d = Diagnostics::new();
            assert!(parse_trinkets(text, &mut d).is_empty());
            assert!(d.error_count() >= 1, "{text}");
        }
    }
}
