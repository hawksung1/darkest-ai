//! Quirks: `shared/quirk/quirk_library.json`.
//!
//! Shape: `{"quirks": [{"id": ..., "is_positive": ..., "buffs": [...], ...}]}`.

use crate::diag::Diagnostics;
use crate::json::{JReader, JsonMap, entries, missing_key, parse_root};

/// One quirk (also diseases, which are quirks with `is_disease`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Quirk {
    /// `id`
    pub id: String,
    /// `is_positive`
    pub is_positive: Option<bool>,
    /// `is_disease`
    pub is_disease: Option<bool>,
    /// `classification`
    pub classification: Option<String>,
    /// `buffs`: buff ids
    pub buffs: Vec<String>,
    /// `incompatible_quirks`: quirk ids
    pub incompatible_quirks: Vec<String>,
    /// Unmodelled keys.
    pub extra: JsonMap,
}

pub(crate) const SCOPE: &str = "quirk";

/// Parses a quirk library.
pub fn parse_quirks(text: &str, diag: &mut Diagnostics) -> Vec<Quirk> {
    let Some(root) = parse_root(text, diag) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (i, obj) in entries(&root, "quirks", "quirks.file", &[], diag) {
        let mut r = JReader::new(obj, format!("quirks[{i}]"), SCOPE, diag);
        let id = r.string("id");
        let q = Quirk {
            id: id.clone().unwrap_or_default(),
            is_positive: r.bool("is_positive"),
            is_disease: r.bool("is_disease"),
            classification: r.string("classification"),
            buffs: r.strings("buffs").unwrap_or_default(),
            incompatible_quirks: r.strings("incompatible_quirks").unwrap_or_default(),
            extra: r.finish(),
        };
        match id {
            Some(_) => out.push(q),
            None => missing_key(diag, &format!("quirks[{i}]"), "id"),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_quirks() {
        let mut d = Diagnostics::new();
        let q = parse_quirks(
            r#"{"quirks":[
              {"id":"tough","is_positive":true,"is_disease":false,"classification":"physical","buffs":["hp_up"],"incompatible_quirks":["frail"],"curio_tag":"x"},
              {"id":"frail","is_positive":false},
              {"is_positive":true}
            ]}"#,
            &mut d,
        );
        assert_eq!(q.len(), 2);
        assert_eq!(q[0].buffs, ["hp_up"]);
        assert_eq!(q[0].incompatible_quirks, ["frail"]);
        assert_eq!(q[0].extra.len(), 1);
        assert_eq!(q[1].is_disease, None);
        assert!(q[1].buffs.is_empty());
        assert_eq!(d.error_count(), 1);
        assert_eq!(d.unknown_fields.len(), 1);
    }
}
