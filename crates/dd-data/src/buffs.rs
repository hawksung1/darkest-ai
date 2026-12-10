//! Buff definitions: `shared/buffs/*.buffs.json` (and DLC copies).
//!
//! Shape: `{"buffs": [{"id": ..., "stat_type": ..., "amount": ..., ...}]}`.

use crate::diag::Diagnostics;
use crate::json::{JReader, JsonMap, entries, missing_key, parse_root};

/// The nested `rule_data` object of a buff.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RuleData {
    /// `rule_data.float`
    pub float: Option<f64>,
    /// `rule_data.string`
    pub string: Option<String>,
    /// Unmodelled keys.
    pub extra: JsonMap,
}

/// One buff entry.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Buff {
    /// `id`
    pub id: String,
    /// `stat_type`
    pub stat_type: Option<String>,
    /// `stat_sub_type`
    pub stat_sub_type: Option<String>,
    /// `amount`
    pub amount: Option<f64>,
    /// `duration`
    pub duration: Option<f64>,
    /// `duration_type`
    pub duration_type: Option<String>,
    /// `rule_type`
    pub rule_type: Option<String>,
    /// `is_false_rule`
    pub is_false_rule: Option<bool>,
    /// `remove_on_battle_complete`
    pub remove_on_battle_complete: Option<bool>,
    /// `remove_if_not_active`
    pub remove_if_not_active: Option<bool>,
    /// `rule_data`
    pub rule_data: Option<RuleData>,
    /// Unmodelled keys.
    pub extra: JsonMap,
}

pub(crate) const SCOPE: &str = "buff";

/// Parses a buffs file.
pub fn parse_buffs(text: &str, diag: &mut Diagnostics) -> Vec<Buff> {
    let Some(root) = parse_root(text, diag) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (i, obj) in entries(&root, "buffs", "buffs.file", &[], diag) {
        let mut r = JReader::new(obj, format!("buffs[{i}]"), SCOPE, diag);
        let id = r.string("id");
        let rule_data = r.object("rule_data").map(|o| {
            let mut rr = JReader::new(
                o,
                format!("buffs[{i}].rule_data"),
                "buff.rule_data",
                r.diag(),
            );
            RuleData {
                float: rr.f64("float"),
                string: rr.string("string"),
                extra: rr.finish(),
            }
        });
        let buff = Buff {
            id: id.clone().unwrap_or_default(),
            stat_type: r.string("stat_type"),
            stat_sub_type: r.string("stat_sub_type"),
            amount: r.f64("amount"),
            duration: r.f64("duration"),
            duration_type: r.string("duration_type"),
            rule_type: r.string("rule_type"),
            is_false_rule: r.bool("is_false_rule"),
            remove_on_battle_complete: r.bool("remove_on_battle_complete"),
            remove_if_not_active: r.bool("remove_if_not_active"),
            rule_data,
            extra: r.finish(),
        };
        match id {
            Some(_) => out.push(buff),
            None => missing_key(diag, &format!("buffs[{i}]"), "id"),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_buffs() {
        let mut d = Diagnostics::new();
        let b = parse_buffs(
            r#"{"buffs":[
              {"id":"atk_up","stat_type":"combat_stat_add","stat_sub_type":"attack_rating","amount":0.1,"duration":3,"duration_type":"rounds","rule_type":"always","is_false_rule":false,"remove_on_battle_complete":true,"remove_if_not_active":false,"rule_data":{"float":0.5,"string":"x"}},
              {"id":"bare"},
              {"stat_type":"x"},
              {"id":"odd","amount":"much","shiny":1}
            ]}"#,
            &mut d,
        );
        assert_eq!(b.len(), 3);
        assert_eq!(b[0].amount, Some(0.1));
        assert_eq!(b[0].duration, Some(3.0));
        assert_eq!(
            b[0].rule_data.as_ref().unwrap().string.as_deref(),
            Some("x")
        );
        assert_eq!(b[0].remove_on_battle_complete, Some(true));
        assert_eq!(b[1].amount, None);
        assert_eq!(b[2].amount, None);
        assert_eq!(b[2].extra.len(), 1);
        assert_eq!(d.error_count(), 2);
        assert_eq!(d.unknown_fields.len(), 1);
    }

    #[test]
    fn wrong_shapes_do_not_panic() {
        for text in [
            "",
            "{}",
            "{\"buffs\":3}",
            "{\"buffs\":[1,null,[]]}",
            "[",
            "{\"buffs\":[{\"id\":5}]}",
        ] {
            let mut d = Diagnostics::new();
            let b = parse_buffs(text, &mut d);
            assert!(b.is_empty());
            assert!(d.error_count() >= 1, "{text}");
        }
    }
}
