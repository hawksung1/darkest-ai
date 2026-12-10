//! Overstress personalities: `shared/trait/trait_library.json` (and DLC
//! copies). Shape: `{"traits": [{"id": ..., "overstress_type": ...,
//! "buff_ids": [...], "combat_start_turn_act_outs": [...],
//! "reaction_act_outs": [...]}]}`.

use crate::diag::Diagnostics;
use crate::json::{JReader, JsonMap, entries, missing_key, parse_root};

/// The `data` object of an act-out.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ActOutData {
    /// `number_value`
    pub number_value: Option<f64>,
    /// `string_value`
    pub string_value: Option<String>,
    /// Unmodelled keys.
    pub extra: JsonMap,
}

/// One act-out row (a weighted behaviour at turn start or a reaction).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ActOut {
    /// `id` (behaviour name)
    pub id: String,
    /// `chance` (a weight, or a probability for reactions)
    pub chance: Option<f64>,
    /// `data`
    pub data: Option<ActOutData>,
    /// `valid_hero_class_ids`
    pub valid_hero_class_ids: Vec<String>,
    /// Unmodelled keys.
    pub extra: JsonMap,
}

/// One trait entry.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Trait {
    /// `id`
    pub id: String,
    /// `overstress_type` (`affliction` or `virtue`)
    pub overstress_type: Option<String>,
    /// `buff_ids`: the trait's complete stat effect set
    pub buff_ids: Vec<String>,
    /// `is_generated`
    pub is_generated: Option<bool>,
    /// `generate_chance_modifier`
    pub generate_chance_modifier: Option<f64>,
    /// `combat_start_turn_act_outs`
    pub combat_start_turn_act_outs: Vec<ActOut>,
    /// `reaction_act_outs`
    pub reaction_act_outs: Vec<ActOut>,
    /// Unmodelled keys.
    pub extra: JsonMap,
}

pub(crate) const SCOPE: &str = "trait";

fn read_act_outs(r: &mut JReader<'_, '_>, key: &str) -> Vec<ActOut> {
    let mut out = Vec::new();
    for (j, o) in r.objects(key) {
        let path = r.index_path(key, j);
        let mut a = JReader::new(o, path.clone(), "trait.act_out", r.diag());
        let id = a.string("id");
        let data = a.object("data").map(|d| {
            let mut dr = JReader::new(d, format!("{path}.data"), "trait.act_out.data", a.diag());
            ActOutData {
                number_value: dr.f64("number_value"),
                string_value: dr.string("string_value"),
                extra: dr.finish(),
            }
        });
        let act = ActOut {
            id: id.clone().unwrap_or_default(),
            chance: a.f64("chance"),
            data,
            valid_hero_class_ids: a.strings("valid_hero_class_ids").unwrap_or_default(),
            extra: a.finish(),
        };
        match id {
            Some(_) => out.push(act),
            None => missing_key(r.diag(), &path, "id"),
        }
    }
    out
}

/// Parses a trait library.
pub fn parse_traits(text: &str, diag: &mut Diagnostics) -> Vec<Trait> {
    let Some(root) = parse_root(text, diag) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (i, obj) in entries(&root, "traits", "traits.file", &[], diag) {
        let mut r = JReader::new(obj, format!("traits[{i}]"), SCOPE, diag);
        let id = r.string("id");
        let t = Trait {
            id: id.clone().unwrap_or_default(),
            overstress_type: r.string("overstress_type"),
            buff_ids: r.strings("buff_ids").unwrap_or_default(),
            is_generated: r.bool("is_generated"),
            generate_chance_modifier: r.f64("generate_chance_modifier"),
            combat_start_turn_act_outs: read_act_outs(&mut r, "combat_start_turn_act_outs"),
            reaction_act_outs: read_act_outs(&mut r, "reaction_act_outs"),
            extra: r.finish(),
        };
        match id {
            Some(_) => out.push(t),
            None => missing_key(diag, &format!("traits[{i}]"), "id"),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_traits() {
        let mut d = Diagnostics::new();
        let t = parse_traits(
            r#"{"traits":[{
              "id":"fearful","overstress_type":"affliction","buff_ids":["b1","b2"],
              "is_generated":true,"generate_chance_modifier":0.5,
              "combat_start_turn_act_outs":[
                {"id":"bark_stress","chance":4,"data":{"number_value":6,"string_value":"s"}},
                {"id":"nothing","chance":34},
                {"chance":1}
              ],
              "reaction_act_outs":[{"id":"block_move","chance":0.25,"valid_hero_class_ids":["a"]}],
              "future_key":1
            },{"overstress_type":"virtue"}]}"#,
            &mut d,
        );
        assert_eq!(t.len(), 1);
        let f = &t[0];
        assert_eq!(f.overstress_type.as_deref(), Some("affliction"));
        assert_eq!(f.combat_start_turn_act_outs.len(), 2);
        assert_eq!(
            f.combat_start_turn_act_outs[0]
                .data
                .as_ref()
                .unwrap()
                .number_value,
            Some(6.0)
        );
        assert_eq!(f.reaction_act_outs[0].valid_hero_class_ids, ["a"]);
        assert_eq!(f.extra.len(), 1);
        assert_eq!(d.error_count(), 2);
        assert!(
            d.issues
                .iter()
                .any(|i| i.path.as_deref() == Some("traits[0].combat_start_turn_act_outs[2]"))
        );
    }
}
