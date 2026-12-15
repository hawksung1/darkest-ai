//! Synthetic fixtures only: invented ids and shapes. They show how the
//! tolerant loader behaves; they say nothing about the real install schemas.

use std::fs;
use std::path::{Path, PathBuf};

use dd_save::{NameTable, name_hash};

use super::*;

fn tmp(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("dd-econ-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn put(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

#[test]
fn amount_keeps_the_percent_flag_and_rejects_non_numbers() {
    let a = Amount::from_text(" 12.5% ").unwrap();
    assert_eq!((a.value, a.percent), (12.5, true));
    let b = Amount::from_text("25").unwrap();
    assert_eq!((b.value, b.percent), (25.0, false));
    assert_eq!(Amount::from_text(""), None);
    assert_eq!(Amount::from_text("nan"), None);
    assert_eq!(
        Amount::from_text("1e3"),
        None,
        "no exponent form is accepted"
    );
    assert_eq!(Amount::from_text("abc%"), None);
    assert_eq!(
        Amount::from_json(&serde_json::json!(7)).map(|a| a.value),
        Some(7.0)
    );
    // `.darkest` token arrays use their first element.
    assert_eq!(
        Amount::from_json(&serde_json::json!(["30%", "x"])),
        Some(Amount {
            value: 30.0,
            percent: true
        })
    );
    assert_eq!(Amount::from_json(&serde_json::json!({"a": 1})), None);
    assert_eq!(Amount::from_json(&serde_json::json!(null)), None);
}

#[test]
fn curio_rows_from_json_and_csv_with_aliases() {
    let root = tmp("curio");
    put(
        &root,
        "curios/syn.curios.json",
        r#"{"curios":[
            {"id":"syn_crate","tags":["a","b"],"Item":"syn_key","odds":"40%","effect":"syn_fx"},
            {"id":"syn_urn","chance":"bad"},
            {"unrelated":1}
        ]}"#,
    );
    put(
        &root,
        "curios/zz.csv",
        "Curio;Item;Result Type;Chance\nsyn_chest;;loot;10\nsyn_chest;syn_key;loot;90\n",
    );
    let t = EconTables::load(&root);
    assert_eq!(t.curios.len(), 5);
    let crate_row = &t.curios[0];
    assert_eq!(crate_row.id.as_deref(), Some("syn_crate"));
    assert_eq!(crate_row.item.as_deref(), Some("syn_key"));
    assert_eq!(
        crate_row.chance,
        Some(Amount {
            value: 40.0,
            percent: true
        })
    );
    assert_eq!(crate_row.result.as_deref(), Some("syn_fx"));
    assert_eq!(crate_row.tags, ["a", "b"]);
    assert!(crate_row.unmatched.is_empty(), "{:?}", crate_row.unmatched);

    // Bad number: the field is None and an issue names the key.
    assert_eq!(t.curios[1].chance, None);
    assert!(
        t.issues
            .iter()
            .any(|i| i.key == "chance" && i.at.index == 1)
    );
    // No id and nothing recognised: kept, never named.
    assert_eq!(t.curios[2].id, None);
    assert_eq!(t.curios[2].unmatched, ["unrelated"]);

    // CSV: header names matched case-insensitively with spaces as `_`; the
    // empty item cell is None (hand interaction), not a bad value.
    assert_eq!(t.curios[3].id.as_deref(), Some("syn_chest"));
    assert_eq!(t.curios[3].item, None);
    assert_eq!(t.curios[3].result_kind.as_deref(), Some("loot"));
    assert_eq!(t.curios[4].item.as_deref(), Some("syn_key"));
    assert_eq!(t.curio_ids(), ["syn_crate", "syn_urn", "syn_chest"]);
    assert_eq!(t.curio_rows("syn_chest").count(), 2);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn hazards_are_typed_by_name_and_numbers_keep_their_unit() {
    let root = tmp("hazard");
    put(
        &root,
        "curios/syn_traps.json",
        r#"{"traps":[{"id":"syn_spikes","health":"15%","stress":5,"effect":"syn_bleed"}]}"#,
    );
    put(
        &root,
        "dungeons/obstacles.json",
        r#"[{"id":"syn_rubble","hp_loss":20,"chance":"x"}]"#,
    );
    put(&root, "curios/syn_hazard.json", r#"[{"id":"syn_thing"}]"#);
    let t = EconTables::load(&root);
    assert_eq!(
        t.hazards.len(),
        2,
        "the third file is a curio, not a hazard"
    );
    let spikes = t
        .hazards
        .iter()
        .find(|h| h.id.as_deref() == Some("syn_spikes"))
        .unwrap();
    assert_eq!(spikes.kind, HazardKind::Trap);
    assert!(spikes.health.unwrap().percent);
    assert_eq!(spikes.stress.unwrap().value, 5.0);
    assert!(!spikes.stress.unwrap().percent);
    let rubble = t
        .hazards
        .iter()
        .find(|h| h.id.as_deref() == Some("syn_rubble"))
        .unwrap();
    assert_eq!(rubble.kind, HazardKind::Obstacle);
    assert_eq!(rubble.health.map(|a| a.value), Some(20.0));
    assert_eq!(rubble.chance, None);
    assert!(t.issues.iter().any(|i| i.key == "chance"));
    assert_eq!(t.curios.len(), 1);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn upgrade_costs_from_named_keys_objects_and_arrays() {
    let root = tmp("upgrade");
    put(
        &root,
        "upgrades/syn.json",
        r#"{"upgrades":[
            {"id":"syn_a","building":"syn_hall","level":2,"gold":500,"crest":"7","requires":"syn_z"},
            {"id":"syn_b","cost":{"deed":3,"gold":"x"}},
            {"id":"syn_c","costs":[{"type":"bust","amount":4},{"type":"portrait"}]},
            {"id":"syn_d","price":1200}
        ]}"#,
    );
    put(
        &root,
        "campaign/town/syn_buildings.json",
        r#"{"buildings":[{"id":"syn_e","tier":1,"gold":10}]}"#,
    );
    put(
        &root,
        "campaign/roster/ignored.json",
        r#"{"roster":[{"id":"zz"}]}"#,
    );
    let t = EconTables::load(&root);
    assert_eq!(t.upgrades.len(), 5, "the roster file is census-only");
    let by_id = |id: &str| {
        t.upgrades
            .iter()
            .find(|u| u.id.as_deref() == Some(id))
            .unwrap()
    };
    let a = by_id("syn_a");
    assert_eq!(a.building.as_deref(), Some("syn_hall"));
    assert_eq!(a.level.map(|l| l.value), Some(2.0));
    assert_eq!(a.requires.as_deref(), Some("syn_z"));
    let cost = |c: &str| {
        a.costs
            .iter()
            .find(|e| e.currency.as_deref() == Some(c))
            .and_then(|e| e.amount)
            .map(|x| x.value)
    };
    assert_eq!(cost("gold"), Some(500.0));
    assert_eq!(cost("crest"), Some(7.0), "text amounts parse");
    let b = by_id("syn_b");
    assert_eq!(b.costs.len(), 2);
    assert_eq!(
        b.costs.iter().filter(|e| e.amount.is_none()).count(),
        1,
        "gold: \"x\" is unreadable"
    );
    let c = by_id("syn_c");
    assert_eq!(c.costs[0].currency.as_deref(), Some("bust"));
    assert_eq!(c.costs[0].amount.map(|a| a.value), Some(4.0));
    assert_eq!(
        c.costs[1].amount, None,
        "an entry without an amount stays None"
    );
    // One unlabelled number: kept with no currency, not assumed to be gold.
    let d = by_id("syn_d");
    assert_eq!(d.costs.len(), 1);
    assert_eq!(d.costs[0].currency, None);
    assert_eq!(by_id("syn_e").level.map(|l| l.value), Some(1.0));
    assert!(
        t.census
            .tables
            .iter()
            .any(|c| c.file.ends_with("ignored.json"))
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn loot_quest_and_provision_rows() {
    let root = tmp("misc");
    put(
        &root,
        "loot/syn_loot.json",
        r#"{"tables":[{"id":"syn_t","item":"gold","min":100,"max":"200","chance":"50%"},{"id":"syn_u","loot":"syn_gem","count":2}]}"#,
    );
    put(
        &root,
        "campaign/quest/syn.quest.json",
        r#"{"types":[{"id":"syn_explore","dungeon":"syn_d","difficulty":1,"length":2,"rewards":{"gold":3000,"crest":2}}]}"#,
    );
    put(
        &root,
        "campaign/provision/syn.provision.json",
        r#"{"items":[{"id":"syn_torch","type":"supply","price":"75","stack":8}]}"#,
    );
    put(
        &root,
        "inventory/syn.inventory.json",
        r#"{"items":[{"id":"syn_food","buy_price":75,"sell_price":"30","stack_limit":12}]}"#,
    );
    let t = EconTables::load(&root);
    assert_eq!(t.loot.len(), 2);
    assert_eq!(t.loot[0].min.map(|a| a.value), Some(100.0));
    assert_eq!(t.loot[0].max.map(|a| a.value), Some(200.0));
    assert!(t.loot[0].chance.unwrap().percent);
    assert_eq!(t.loot[1].item.as_deref(), Some("syn_gem"));
    assert_eq!(t.loot[1].amount.map(|a| a.value), Some(2.0));
    assert_eq!(t.quest_rules.len(), 1);
    let q = &t.quest_rules[0];
    assert_eq!(q.dungeon.as_deref(), Some("syn_d"));
    assert_eq!(q.rewards.len(), 2);
    assert_eq!(t.provisions.len(), 2);
    assert_eq!(t.provisions[0].price.map(|a| a.value), Some(75.0));
    assert_eq!(t.provisions[0].stack_limit.map(|a| a.value), Some(8.0));
    assert_eq!(t.provisions[1].sell_price.map(|a| a.value), Some(30.0));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn darkest_records_are_typed_from_their_first_token() {
    let root = tmp("darkest");
    put(
        &root,
        "curios/syn.curios.darkest",
        "curio: .id syn_idol .item syn_key .chance 25%\ncurio: .id syn_idol .item .chance 75%\n",
    );
    let t = EconTables::load(&root);
    assert_eq!(t.curios.len(), 2);
    assert_eq!(t.curios[0].item.as_deref(), Some("syn_key"));
    assert_eq!(t.curios[0].chance.unwrap().value, 25.0);
    assert_eq!(t.curios[1].item, None);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn garbled_files_are_listed_not_swallowed_and_the_census_has_names_only() {
    let root = tmp("garbled");
    put(&root, "curios/bad.json", "{ not json");
    put(&root, "loot/bad.csv", "a,b\n\"unclosed,1\n");
    put(
        &root,
        "loot/ok.json",
        r#"{"t":[{"id":"x","secret_value":"do-not-print-me","n":1},{"id":"y","n":2}]}"#,
    );
    let t = EconTables::load(&root);
    assert_eq!(t.census.unreadable.len(), 2);
    assert_eq!(t.loot.len(), 2);
    let text = t.census.render(10);
    assert!(text.contains("keys: id:2 n:2 secret_value:1"), "{text}");
    assert!(
        !text.contains("do-not-print-me"),
        "values are never printed"
    );
    assert!(text.contains("unreadable"));
    // A missing install gives empty tables, not a panic.
    let empty = EconTables::load(root.join("nope"));
    assert!(empty.curios.is_empty() && empty.census.tables.is_empty());
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn census_truncates_long_key_lists() {
    let root = tmp("trunc");
    put(&root, "loot/k.json", r#"{"t":[{"a":1,"b":1,"c":1,"d":1}]}"#);
    let text = EconTables::load(&root).census.render(2);
    assert!(text.contains("keys: a:1 b:1 ..."), "{text}");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn ids_feed_the_name_table_so_map_hashes_resolve() {
    let root = tmp("names");
    put(&root, "curios/c.json", r#"{"curios":[{"id":"syn_curio"}]}"#);
    put(&root, "curios/syn_traps.json", r#"[{"id":"syn_trap"}]"#);
    let t = EconTables::load(&root);
    let mut names = NameTable::new();
    assert_eq!(names.resolve(name_hash("syn_trap")), None);
    t.extend_name_table(&mut names);
    assert_eq!(names.resolve(name_hash("syn_curio")), Some("syn_curio"));
    assert_eq!(names.resolve(name_hash("syn_trap")), Some("syn_trap"));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn dungeon_files_are_classified_by_name_only() {
    let root = tmp("dungeons");
    put(
        &root,
        "dungeons/syn/syn.1.mash.darkest",
        "room: .id \"r\"\nroom: .id \"s\"\n",
    );
    put(
        &root,
        "dungeons/syn/syn.props.json",
        r#"{"props":[{"id":"p"}]}"#,
    );
    put(&root, "dungeons/loose.json", r#"[{"id":"q"}]"#);
    put(
        &root,
        "dlc/9_x/dungeons/dd/dd.6.mash.darkest",
        "room: .id \"z\"\n",
    );
    let t = EconTables::load(&root);
    assert_eq!(t.dungeon_files.len(), 4);
    let find = |end: &str| {
        t.dungeon_files
            .iter()
            .find(|d| d.file.to_string_lossy().replace('\\', "/").ends_with(end))
            .unwrap()
    };
    let m = find("syn.1.mash.darkest");
    assert_eq!(m.dungeon.as_deref(), Some("syn"));
    assert_eq!((m.level, m.kind.as_deref()), (Some(1), Some("mash")));
    assert_eq!(m.tables, [("room".to_owned(), 2)]);
    let p = find("syn.props.json");
    assert_eq!((p.level, p.kind.as_deref()), (None, Some("props")));
    assert_eq!(find("loose.json").dungeon, None);
    let d = find("dd.6.mash.darkest");
    assert_eq!((d.dungeon.as_deref(), d.level), (Some("dd"), Some(6)));
    fs::remove_dir_all(&root).unwrap();
}
