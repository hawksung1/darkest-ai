//! Typed, tolerant tables for the economy layer: curios, traps and obstacles,
//! loot tables, building/upgrade prices, quest rules and provision (shop)
//! items, read from the generic [`OutOfCombat`] tables.
//!
//! # What is and is not known (read this before relying on a field)
//!
//! The real install schemas of `curios/`, `loot/`, `campaign/`, `upgrades/` and
//! `inventory/` have **never been read by this project** (no install was
//! available to the sessions that wrote this; `docs/research/
//! install-data-economy-schema.md` section 3 lists what is confirmed and what
//! is a guess). The loaders below therefore make **no claim about file or key
//! names**. Instead each typed field has a list of alias key names
//! ([`curio_aliases`] and friends, all **[guess]**), matched case-insensitively
//! with spaces turned into `_`. A field none of whose aliases is present is
//! `None`, a value that does not parse is `None` and gets an [`EconIssue`]
//! (rule 3: nothing is defaulted). Every typed row keeps its full original
//! record in `raw` and lists the keys no alias claimed in `unmatched`, and
//! [`Census`] counts every key per table, so the first run on a real install
//! (`dd-data-check --econ`) shows exactly which aliases to fix, without
//! printing any value.
//!
//! Numbers keep what the file wrote: [`Amount`] remembers whether the text
//! had a `%` (a bare `25` and `25%` are not the same fact).
//!
//! Read-only (CLAUDE.md rule 1). Tests use only synthetic text.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use dd_save::NameTable;
use serde_json::Value as Json;

use crate::json::JsonMap;
use crate::outofcombat::{OocDomain, OocFile, OocRecord, OutOfCombat, load_out_of_combat};
use crate::values::parse_finite;

/// Currency ids the saves use in the estate wallet and in quest rewards
/// (confirmed on the upstream fixture saves: `gold`, `bust`, `portrait`,
/// `deed`, `crest`, `blueprint`).
pub const CURRENCY_IDS: &[&str] = &["gold", "bust", "portrait", "deed", "crest", "blueprint"];

/// A number as written, with whether it carried a `%`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Amount {
    /// The number (`25` for both `25` and `25%`).
    pub value: f64,
    /// The text ended in `%`.
    pub percent: bool,
}

impl Amount {
    /// Parses a JSON number or numeric text (`"12"`, `"12.5%"`). A
    /// `.darkest`-style array uses its first element. Anything else is `None`.
    pub fn from_json(v: &Json) -> Option<Amount> {
        match v {
            Json::Number(n) => n.as_f64().filter(|x| x.is_finite()).map(|value| Amount {
                value,
                percent: false,
            }),
            Json::String(s) => Amount::from_text(s),
            Json::Array(a) => Amount::from_json(a.first()?),
            _ => None,
        }
    }

    /// Parses numeric text (optional trailing `%`).
    pub fn from_text(s: &str) -> Option<Amount> {
        let t = s.trim();
        let (num, percent) = match t.strip_suffix('%') {
            Some(n) => (n.trim(), true),
            None => (t, false),
        };
        Some(Amount {
            value: parse_finite(num)?,
            percent,
        })
    }
}

/// Where a typed row came from.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RowSource {
    /// Install-relative file path.
    pub file: PathBuf,
    /// Table key (JSON key, `.darkest` header, `rows` for CSV).
    pub table: String,
    /// Index of the record in its table.
    pub index: usize,
}

/// A problem found while typing a record (the field stays `None`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EconIssue {
    /// Where.
    pub at: RowSource,
    /// The key (as written) whose value could not be read.
    pub key: String,
    /// What was wrong.
    pub message: String,
}

/// One amount of one currency (`currency` is `None` when the source does not
/// name one).
#[derive(Debug, Clone, PartialEq)]
pub struct CostEntry {
    /// `gold`, `crest`, ... as written, or `None`.
    pub currency: Option<String>,
    /// The amount, `None` when unreadable.
    pub amount: Option<Amount>,
}

/// Which kind of hazard a [`HazardRow`] is (from the file name, table key or id;
/// `Unknown` when none says).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HazardKind {
    /// Contains `trap`.
    Trap,
    /// Contains `obstacle`.
    Obstacle,
    /// Neither word appears.
    Unknown,
}

macro_rules! row {
    ($(#[$m:meta])* $name:ident { $($(#[$fm:meta])* $f:ident : $t:ty),* $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, PartialEq)]
        pub struct $name {
            /// Record id (`id`, `name` or `code`, or an alias), `None` if absent.
            pub id: Option<String>,
            /// Origin.
            pub source: RowSource,
            $($(#[$fm])* pub $f: $t,)*
            /// Keys of the record no alias claimed (lower-cased, `_`-joined).
            pub unmatched: Vec<String>,
            /// The whole original record.
            pub raw: JsonMap,
        }
    };
}

row! {
    /// A curio row: one curio or one curio outcome (a CSV-style table has one
    /// row per outcome with the curio id repeated).
    CurioRow {
        /// Item that changes the outcome (`skeleton_key`, ...), or empty/`None`.
        item: Option<String>,
        /// Chance or weight, as written.
        chance: Option<Amount>,
        /// Result kind text (`loot`, `effect`, ...).
        result_kind: Option<String>,
        /// Result payload text (an effect, loot-table or item id).
        result: Option<String>,
        /// Tag list.
        tags: Vec<String>,
    }
}

row! {
    /// A trap or obstacle row.
    HazardRow {
        /// Trap or obstacle.
        kind: HazardKind,
        /// Health loss as written (percent or points, see [`Amount::percent`]).
        health: Option<Amount>,
        /// Stress as written.
        stress: Option<Amount>,
        /// Chance as written.
        chance: Option<Amount>,
        /// Effect id text.
        effect: Option<String>,
    }
}

row! {
    /// A loot-table row.
    LootRow {
        /// Item id or kind text (`gold`, a gem id, ...).
        item: Option<String>,
        /// Smallest amount.
        min: Option<Amount>,
        /// Largest amount.
        max: Option<Amount>,
        /// Single amount when the source gives one number.
        amount: Option<Amount>,
        /// Chance or weight.
        chance: Option<Amount>,
    }
}

row! {
    /// A building/upgrade row.
    UpgradeRow {
        /// Building or tree text.
        building: Option<String>,
        /// Level or tier.
        level: Option<Amount>,
        /// Costs (gold and heirlooms).
        costs: Vec<CostEntry>,
        /// Required upgrade id text.
        requires: Option<String>,
    }
}

row! {
    /// A quest-rule row (install-side generation rules, not the offered list).
    QuestRuleRow {
        /// Quest type text.
        quest_type: Option<String>,
        /// Dungeon text.
        dungeon: Option<String>,
        /// Difficulty/level.
        difficulty: Option<Amount>,
        /// Length.
        length: Option<Amount>,
        /// Chance or weight.
        chance: Option<Amount>,
        /// Reward entries (gold, heirlooms, ...).
        rewards: Vec<CostEntry>,
    }
}

row! {
    /// A provision / shop item row.
    ProvisionRow {
        /// Item type text (`supply`, ...).
        item_type: Option<String>,
        /// Buy price.
        price: Option<Amount>,
        /// Sell price.
        sell_price: Option<Amount>,
        /// Stack limit.
        stack_limit: Option<Amount>,
    }
}

/// One `dungeons/` file classified by its **name** only. The name pattern
/// `dungeons/<dungeon>/<dungeon>.<level>.mash.darkest` is confirmed by the
/// install survey (`docs/research/outofcombat-formats.md`); what the records
/// inside hold is not typed here (the first-dungeon mash tables are read by
/// `dd-sim`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DungeonFile {
    /// Install-relative path.
    pub file: PathBuf,
    /// The directory under `dungeons/` (the dungeon id), `None` if the file
    /// sits directly in `dungeons/`.
    pub dungeon: Option<String>,
    /// The numeric middle part of the name (`1` in `crypts.1.mash.darkest`),
    /// `None` when the name has none.
    pub level: Option<u32>,
    /// The part before the extension (`mash`, `props`, ...), `None` for a
    /// name with fewer than two dots.
    pub kind: Option<String>,
    /// `(table key, record count)` as loaded.
    pub tables: Vec<(String, usize)>,
}

/// Key names counted in one table (names only, never values).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableCensus {
    /// Domain by directory.
    pub domain: OocDomain,
    /// Install-relative file.
    pub file: PathBuf,
    /// Table key.
    pub table: String,
    /// Number of records.
    pub records: usize,
    /// Key (as written) and how many records have it, sorted by key.
    pub keys: Vec<(String, usize)>,
}

/// Key-name census of every readable file, plus the files that could not be read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Census {
    /// One entry per file and table.
    pub tables: Vec<TableCensus>,
    /// Install-relative files that were found but not read, with the reason.
    pub unreadable: Vec<(PathBuf, String)>,
}

impl Census {
    /// A text report: file, table, record count and key names with counts, at
    /// most `max_keys` keys per table. No value text is printed.
    pub fn render(&self, max_keys: usize) -> String {
        let mut out = String::new();
        for t in &self.tables {
            out.push_str(&format!(
                "{} {} [{}] {} records\n",
                t.domain.as_str(),
                t.file.display(),
                t.table,
                t.records
            ));
            let keys: Vec<String> = t
                .keys
                .iter()
                .take(max_keys)
                .map(|(k, n)| format!("{k}:{n}"))
                .collect();
            out.push_str(&format!(
                "    keys: {}{}\n",
                keys.join(" "),
                if t.keys.len() > max_keys { " ..." } else { "" }
            ));
        }
        for (f, why) in &self.unreadable {
            out.push_str(&format!("unreadable {}: {why}\n", f.display()));
        }
        out
    }
}

/// All typed economy tables.
#[derive(Debug, Clone, Default)]
pub struct EconTables {
    /// `curios/` rows.
    pub curios: Vec<CurioRow>,
    /// Trap and obstacle rows.
    pub hazards: Vec<HazardRow>,
    /// `loot/` rows.
    pub loot: Vec<LootRow>,
    /// `upgrades/` rows and `campaign/` building/town rows.
    pub upgrades: Vec<UpgradeRow>,
    /// `campaign/` quest rows.
    pub quest_rules: Vec<QuestRuleRow>,
    /// `inventory/` and `campaign/` provision rows.
    pub provisions: Vec<ProvisionRow>,
    /// `dungeons/` files classified by name.
    pub dungeon_files: Vec<DungeonFile>,
    /// Values that could not be typed.
    pub issues: Vec<EconIssue>,
    /// Key census.
    pub census: Census,
}

/// Alias key names for the curio fields (**guesses**, matched case-insensitively
/// with spaces as `_`).
pub fn curio_aliases() -> &'static [(&'static str, &'static [&'static str])] {
    &[
        ("id", &["curio", "curio_id", "prop", "prop_id"]),
        (
            "item",
            &[
                "item",
                "item_id",
                "required_item",
                "interaction_item",
                "provision",
            ],
        ),
        ("chance", &["chance", "weight", "probability", "odds"]),
        (
            "result_kind",
            &[
                "result_type",
                "curio_result_type",
                "outcome",
                "kind",
                "type",
            ],
        ),
        (
            "result",
            &[
                "result",
                "result_id",
                "effect",
                "effects",
                "loot_table",
                "loot",
                "reward",
            ],
        ),
        ("tags", &["tags", "tag"]),
    ]
}

const HAZARD_HEALTH: &[&str] = &["health", "hp", "damage", "health_damage", "hp_loss"];
const HAZARD_STRESS: &[&str] = &["stress", "stress_damage", "stress_dmg"];
const CHANCE: &[&str] = &["chance", "weight", "probability", "odds"];
const EFFECT: &[&str] = &[
    "effect",
    "effects",
    "result",
    "fail_effect",
    "success_effect",
];
const ITEM: &[&str] = &["item", "item_id", "loot", "resource"];
const MIN: &[&str] = &["min", "minimum", "amount_min", "count_min", "low"];
const MAX: &[&str] = &["max", "maximum", "amount_max", "count_max", "high"];
const AMOUNT: &[&str] = &["amount", "count", "quantity", "value"];
const BUILDING: &[&str] = &["building", "building_id", "tree", "group", "category"];
const LEVEL: &[&str] = &["level", "tier", "rank", "step"];
const COSTS: &[&str] = &[
    "cost",
    "costs",
    "price",
    "prices",
    "currency_cost",
    "requirements",
];
const REQUIRES: &[&str] = &["requires", "requirement", "prerequisite", "prerequisites"];
const QTYPE: &[&str] = &["quest_type", "type", "kind"];
const DUNGEON: &[&str] = &["dungeon", "dungeon_type", "region"];
const DIFFICULTY: &[&str] = &["difficulty", "level", "tier"];
const LENGTH: &[&str] = &["length", "quest_length", "size"];
const REWARDS: &[&str] = &["reward", "rewards", "completion_reward", "items"];
const ITYPE: &[&str] = &["type", "kind", "category", "item_type"];
const PRICE: &[&str] = &[
    "price",
    "buy_price",
    "cost",
    "purchase_price",
    "gold_cost",
    "buy",
];
const SELL: &[&str] = &["sell_price", "sell_value", "sell"];
const STACK: &[&str] = &["stack_limit", "stack", "max_stack", "stack_size", "limit"];

/// `Spaces/case-insensitive` view of one record with claim tracking.
struct Fields<'a> {
    by_key: BTreeMap<String, (&'a str, &'a Json)>,
    claimed: BTreeSet<String>,
}

fn norm(k: &str) -> String {
    k.trim().to_ascii_lowercase().replace([' ', '-'], "_")
}

impl<'a> Fields<'a> {
    fn new(raw: &'a JsonMap) -> Self {
        let mut by_key = BTreeMap::new();
        for (k, v) in raw {
            by_key.entry(norm(k)).or_insert((k.as_str(), v));
        }
        Fields {
            by_key,
            claimed: BTreeSet::new(),
        }
    }

    /// First alias present: claims it and returns `(as written, value)`.
    fn find(&mut self, aliases: &[&str]) -> Option<(&'a str, &'a Json)> {
        for a in aliases {
            if let Some(&(orig, v)) = self.by_key.get(*a) {
                self.claimed.insert((*a).to_owned());
                return Some((orig, v));
            }
        }
        None
    }

    fn text(&mut self, aliases: &[&str]) -> Option<String> {
        let (_, v) = self.find(aliases)?;
        match v {
            Json::String(s) => Some(s.trim().to_owned()).filter(|s| !s.is_empty()),
            Json::Array(a) => match a.first()? {
                Json::String(s) => Some(s.trim().to_owned()).filter(|s| !s.is_empty()),
                _ => None,
            },
            Json::Number(n) => Some(n.to_string()),
            Json::Bool(b) => Some(b.to_string()),
            _ => None,
        }
    }

    fn list(&mut self, aliases: &[&str]) -> Vec<String> {
        let Some((_, v)) = self.find(aliases) else {
            return Vec::new();
        };
        match v {
            Json::Array(a) => a
                .iter()
                .filter_map(|x| x.as_str().map(|s| s.trim().to_owned()))
                .filter(|s| !s.is_empty())
                .collect(),
            Json::String(s) => s
                .split([',', ';', ' '])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
            _ => Vec::new(),
        }
    }

    fn amount(
        &mut self,
        aliases: &[&str],
        at: &RowSource,
        issues: &mut Vec<EconIssue>,
    ) -> Option<Amount> {
        let (orig, v) = self.find(aliases)?;
        // Empty cell: the source has no value, not a bad value.
        if matches!(v, Json::String(s) if s.trim().is_empty()) {
            return None;
        }
        let a = Amount::from_json(v);
        if a.is_none() {
            issues.push(EconIssue {
                at: at.clone(),
                key: orig.to_owned(),
                message: "value is not a number".to_owned(),
            });
        }
        a
    }

    /// Cost-like value: an object `{"gold": 5}`, an array of `{type|currency|id,
    /// amount}` objects, or one number (unlabelled).
    fn costs(
        &mut self,
        aliases: &[&str],
        at: &RowSource,
        issues: &mut Vec<EconIssue>,
    ) -> Vec<CostEntry> {
        let mut out = Vec::new();
        // Currency-named keys (`gold`, `crest`, ...) directly on the record.
        for c in CURRENCY_IDS {
            if let Some(&(orig, v)) = self.by_key.get(*c) {
                self.claimed.insert((*c).to_owned());
                let amount = Amount::from_json(v);
                if amount.is_none() && !matches!(v, Json::String(s) if s.trim().is_empty()) {
                    issues.push(EconIssue {
                        at: at.clone(),
                        key: orig.to_owned(),
                        message: "value is not a number".to_owned(),
                    });
                }
                out.push(CostEntry {
                    currency: Some((*c).to_owned()),
                    amount,
                });
            }
        }
        let Some((orig, v)) = self.find(aliases) else {
            return out;
        };
        match v {
            Json::Object(m) => {
                for (k, x) in m {
                    let amount = Amount::from_json(x);
                    if amount.is_none() {
                        issues.push(EconIssue {
                            at: at.clone(),
                            key: format!("{orig}.{k}"),
                            message: "value is not a number".to_owned(),
                        });
                    }
                    out.push(CostEntry {
                        currency: Some(k.clone()),
                        amount,
                    });
                }
            }
            Json::Array(items) => {
                for x in items {
                    match x {
                        Json::Object(m) => {
                            let f = Fields::new(m);
                            let currency =
                                ["type", "currency", "id", "resource"]
                                    .iter()
                                    .find_map(|k| match f.by_key.get(*k)?.1 {
                                        Json::String(s) if !s.is_empty() => Some(s.clone()),
                                        _ => None,
                                    });
                            let amount = ["amount", "count", "value", "quantity"]
                                .iter()
                                .find_map(|k| f.by_key.get(*k))
                                .and_then(|(_, v)| Amount::from_json(v));
                            if amount.is_none() {
                                issues.push(EconIssue {
                                    at: at.clone(),
                                    key: orig.to_owned(),
                                    message: "cost entry has no readable amount".to_owned(),
                                });
                            }
                            out.push(CostEntry { currency, amount });
                        }
                        other => out.push(CostEntry {
                            currency: None,
                            amount: Amount::from_json(other),
                        }),
                    }
                }
            }
            Json::String(s) if s.trim().is_empty() => {}
            scalar => {
                let amount = Amount::from_json(scalar);
                if amount.is_none() {
                    issues.push(EconIssue {
                        at: at.clone(),
                        key: orig.to_owned(),
                        message: "value is not a number".to_owned(),
                    });
                }
                out.push(CostEntry {
                    currency: None,
                    amount,
                });
            }
        }
        out
    }

    fn unmatched(&self, id_key: Option<&str>) -> Vec<String> {
        self.by_key
            .keys()
            .filter(|k| {
                !self.claimed.contains(*k) && Some(k.as_str()) != id_key.map(norm).as_deref()
            })
            .cloned()
            .collect()
    }
}

/// The record id: the generic loader's (`id`, `name`, `code`), else the same
/// keys matched case-insensitively (CSV headers), else the extra aliases.
fn rid(rec: &OocRecord, f: &mut Fields<'_>, extra: &[&str]) -> Option<String> {
    rec.id
        .clone()
        .or_else(|| f.text(&["id", "name", "code"]))
        .or_else(|| f.text(extra))
}

fn classify_dungeon_file(file: &OocFile) -> DungeonFile {
    let comps: Vec<String> = file
        .rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    // [..., "dungeons", <dungeon>, ..., <file>]
    let dungeon = comps
        .iter()
        .position(|c| c.eq_ignore_ascii_case("dungeons"))
        .filter(|i| i + 2 < comps.len())
        .map(|i| comps[i + 1].clone());
    let name = comps.last().cloned().unwrap_or_default();
    let parts: Vec<&str> = name.split('.').collect();
    // <dungeon>.<level>.<kind>.<ext>
    let level = parts.get(1).and_then(|p| p.parse::<u32>().ok());
    let kind = (parts.len() >= 3).then(|| parts[parts.len() - 2].to_ascii_lowercase());
    DungeonFile {
        file: file.rel.clone(),
        dungeon,
        level,
        kind,
        tables: file
            .tables
            .iter()
            .map(|t| (t.key.clone(), t.records.len()))
            .collect(),
    }
}

fn path_has(rel: &Path, words: &[&str]) -> bool {
    let p = rel.to_string_lossy().to_ascii_lowercase();
    words.iter().any(|w| p.contains(w))
}

impl EconTables {
    /// Reads the install's out-of-combat directories and types them.
    pub fn load(root: impl AsRef<Path>) -> EconTables {
        EconTables::from_ooc(&load_out_of_combat(root))
    }

    /// Types already loaded generic tables.
    pub fn from_ooc(ooc: &OutOfCombat) -> EconTables {
        let mut t = EconTables::default();
        for u in &ooc.unreadable {
            t.census.unreadable.push((u.rel.clone(), u.reason.clone()));
        }
        for file in &ooc.files {
            t.add_file(file);
        }
        t
    }

    fn add_file(&mut self, file: &OocFile) {
        if file.domain == OocDomain::Dungeons {
            self.dungeon_files.push(classify_dungeon_file(file));
        }
        for table in &file.tables {
            let mut keys: BTreeMap<String, usize> = BTreeMap::new();
            for r in &table.records {
                for k in r.fields.keys() {
                    *keys.entry(k.clone()).or_default() += 1;
                }
            }
            self.census.tables.push(TableCensus {
                domain: file.domain,
                file: file.rel.clone(),
                table: table.key.clone(),
                records: table.records.len(),
                keys: keys.into_iter().collect(),
            });
            for rec in &table.records {
                self.add_record(file, &table.key, rec);
            }
        }
    }

    fn add_record(&mut self, file: &OocFile, table: &str, rec: &OocRecord) {
        let at = RowSource {
            file: file.rel.clone(),
            table: table.to_owned(),
            index: rec.index,
        };
        let mut f = Fields::new(&rec.fields);
        let name_words = |w: &[&str]| {
            path_has(&file.rel, w) || w.iter().any(|x| table.to_ascii_lowercase().contains(x))
        };
        let issues = &mut self.issues;
        match file.domain {
            OocDomain::Curios => {
                let id = rid(rec, &mut f, curio_aliases()[0].1);
                let item = f.text(curio_aliases()[1].1);
                let chance = f.amount(curio_aliases()[2].1, &at, issues);
                let result_kind = f.text(curio_aliases()[3].1);
                let result = f.text(curio_aliases()[4].1);
                let tags = f.list(curio_aliases()[5].1);
                let unmatched = f.unmatched(rec.id_key);
                self.curios.push(CurioRow {
                    id,
                    source: at,
                    item,
                    chance,
                    result_kind,
                    result,
                    tags,
                    unmatched,
                    raw: rec.fields.clone(),
                });
            }
            OocDomain::Traps => {
                let id = rid(rec, &mut f, &[]);
                let kind = {
                    let hay = format!(
                        "{} {} {}",
                        file.rel.to_string_lossy(),
                        table,
                        id.as_deref().unwrap_or("")
                    )
                    .to_ascii_lowercase();
                    if hay.contains("obstacle") {
                        HazardKind::Obstacle
                    } else if hay.contains("trap") {
                        HazardKind::Trap
                    } else {
                        HazardKind::Unknown
                    }
                };
                let health = f.amount(HAZARD_HEALTH, &at, issues);
                let stress = f.amount(HAZARD_STRESS, &at, issues);
                let chance = f.amount(CHANCE, &at, issues);
                let effect = f.text(EFFECT);
                let unmatched = f.unmatched(rec.id_key);
                self.hazards.push(HazardRow {
                    id,
                    source: at,
                    kind,
                    health,
                    stress,
                    chance,
                    effect,
                    unmatched,
                    raw: rec.fields.clone(),
                });
            }
            OocDomain::Loot => {
                let id = rid(rec, &mut f, &[]);
                let item = f.text(ITEM);
                let min = f.amount(MIN, &at, issues);
                let max = f.amount(MAX, &at, issues);
                let amount = f.amount(AMOUNT, &at, issues);
                let chance = f.amount(CHANCE, &at, issues);
                let unmatched = f.unmatched(rec.id_key);
                self.loot.push(LootRow {
                    id,
                    source: at,
                    item,
                    min,
                    max,
                    amount,
                    chance,
                    unmatched,
                    raw: rec.fields.clone(),
                });
            }
            OocDomain::Upgrades => self.push_upgrade(rec, at, f),
            OocDomain::Campaign => {
                if name_words(&["quest"]) {
                    let id = rid(rec, &mut f, &[]);
                    let quest_type = f.text(QTYPE);
                    let dungeon = f.text(DUNGEON);
                    let difficulty = f.amount(DIFFICULTY, &at, issues);
                    let length = f.amount(LENGTH, &at, issues);
                    let chance = f.amount(CHANCE, &at, issues);
                    let rewards = f.costs(REWARDS, &at, issues);
                    let unmatched = f.unmatched(rec.id_key);
                    self.quest_rules.push(QuestRuleRow {
                        id,
                        source: at,
                        quest_type,
                        dungeon,
                        difficulty,
                        length,
                        chance,
                        rewards,
                        unmatched,
                        raw: rec.fields.clone(),
                    });
                } else if name_words(&["provision"]) {
                    self.push_provision(rec, at, f);
                } else if name_words(&["town", "building", "upgrade", "heirloom", "estate"]) {
                    self.push_upgrade(rec, at, f);
                }
                // Other campaign files (roster, events, progression) are only
                // counted in the census.
            }
            OocDomain::Inventory => self.push_provision(rec, at, f),
            OocDomain::Dungeons => {}
        }
    }

    fn push_upgrade(&mut self, rec: &OocRecord, at: RowSource, mut f: Fields<'_>) {
        let id = rid(rec, &mut f, &[]);
        let issues = &mut self.issues;
        let building = f.text(BUILDING);
        let level = f.amount(LEVEL, &at, issues);
        let costs = f.costs(COSTS, &at, issues);
        let requires = f.text(REQUIRES);
        let unmatched = f.unmatched(rec.id_key);
        self.upgrades.push(UpgradeRow {
            id,
            source: at,
            building,
            level,
            costs,
            requires,
            unmatched,
            raw: rec.fields.clone(),
        });
    }

    fn push_provision(&mut self, rec: &OocRecord, at: RowSource, mut f: Fields<'_>) {
        let id = rid(rec, &mut f, &[]);
        let issues = &mut self.issues;
        let item_type = f.text(ITYPE);
        let price = f.amount(PRICE, &at, issues);
        let sell_price = f.amount(SELL, &at, issues);
        let stack_limit = f.amount(STACK, &at, issues);
        let unmatched = f.unmatched(rec.id_key);
        self.provisions.push(ProvisionRow {
            id,
            source: at,
            item_type,
            price,
            sell_price,
            stack_limit,
            unmatched,
            raw: rec.fields.clone(),
        });
    }

    /// Adds every id the tables name (curios, hazards, loot tables, upgrades,
    /// provisions) to `names`, so hashes in a map (`curio_prop`, `trap`) and in
    /// the camp log resolve. A hash two ids share stays unresolved
    /// ([`NameTable::extend`]).
    pub fn extend_name_table(&self, names: &mut NameTable) {
        let ids = self
            .curios
            .iter()
            .filter_map(|r| r.id.as_deref())
            .chain(self.hazards.iter().filter_map(|r| r.id.as_deref()))
            .chain(self.loot.iter().filter_map(|r| r.id.as_deref()))
            .chain(self.upgrades.iter().filter_map(|r| r.id.as_deref()))
            .chain(self.provisions.iter().filter_map(|r| r.id.as_deref()));
        names.extend(ids);
    }

    /// Distinct curio ids in file order.
    pub fn curio_ids(&self) -> Vec<&str> {
        let mut seen = BTreeSet::new();
        self.curios
            .iter()
            .filter_map(|r| r.id.as_deref())
            .filter(|id| seen.insert(*id))
            .collect()
    }

    /// Rows of one curio id.
    pub fn curio_rows<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a CurioRow> + 'a {
        self.curios
            .iter()
            .filter(move |r| r.id.as_deref() == Some(id))
    }
}

#[cfg(test)]
mod tests;
