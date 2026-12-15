//! View over `persist.quest.json`: the quests the game currently offers (the
//! Stage Coach style "quest list" of the embark screen) and their rewards.
//!
//! Field names are read off the upstream fixture saves (`docs/research/
//! save-inspection.md` section 3 lists the file; the layout below was read from
//! four fixture sets, builds 21142 to 28385, see
//! `docs/research/install-data-economy-schema.md` section 2). Which quest the
//! player picked is **not** stored here: the picked quest is copied into
//! `persist.raid` `raid_instance` once the party embarks ([`super::RaidView`]).
//!
//! Absent or mistyped fields read as `None` (CLAUDE.md rule 3). Numbers keep the
//! stored meaning; where the meaning is only inferred it says so.

use crate::dson::{Document, Object};

use super::{ViewError, indexed_objects, root_of};

/// `persist.quest.json`.
#[derive(Clone, Copy, Debug)]
pub struct QuestView<'a> {
    root: &'a Object,
}

impl<'a> QuestView<'a> {
    /// Wrap a decoded `persist.quest.json`.
    pub fn new(doc: &'a Document) -> Result<Self, ViewError> {
        Ok(QuestView {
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

    /// `plot_quest_total`: as stored (absent in some builds). Meaning
    /// unverified (a running counter of plot quests).
    pub fn plot_quest_total(&self) -> Option<i32> {
        self.root.i32("plot_quest_total")
    }

    /// Every offered quest in file order. A missing `quests` block gives an
    /// empty list; use [`QuestView::has_quest_block`] to tell it from "none
    /// offered".
    pub fn quests(&self) -> Vec<QuestEntry<'a>> {
        let Some(quests) = self.root.object("quests") else {
            return Vec::new();
        };
        indexed_objects(quests)
            .map(|(slot, raw)| QuestEntry { slot, raw })
            .collect()
    }

    /// Whether the `quests` block exists (an empty block means no quest is
    /// offered; a missing one means the file was not understood).
    pub fn has_quest_block(&self) -> bool {
        self.root.object("quests").is_some()
    }
}

/// One offered quest.
#[derive(Clone, Copy, Debug)]
pub struct QuestEntry<'a> {
    slot: u64,
    raw: &'a Object,
}

impl<'a> QuestEntry<'a> {
    /// The key of the quest in `quests` (`0`, `1`, ...).
    pub fn slot(&self) -> u64 {
        self.slot
    }

    /// The raw quest object.
    pub fn raw(&self) -> &'a Object {
        self.raw
    }

    /// `id`: `generated_<n>` for generated quests, `plot_<name>_<n>` for plot
    /// quests.
    pub fn id(&self) -> Option<&'a str> {
        self.raw.str("id")
    }

    /// `type`: the quest type id (`explore`, `kill_boss`, `inventory_activate`,
    /// ...).
    pub fn quest_type(&self) -> Option<&'a str> {
        self.raw.str("type")
    }

    /// `dungeon`: the environment id (`cove`, `warrens`, `courtyard`, ...).
    pub fn dungeon(&self) -> Option<&'a str> {
        self.raw.str("dungeon")
    }

    /// `difficulty`: the quest level as stored (1 = Apprentice and 6 = Darkest
    /// in the fixtures; the mapping of 3 and 5 to Veteran and Champion is from
    /// the wiki [second-hand], see `dd1-economy-progression.md` section 2.1).
    pub fn difficulty(&self) -> Option<i32> {
        self.raw.i32("difficulty")
    }

    /// `length`: as stored (1 and 2 seen; short/medium/long mapping is **not
    /// verified**, the fixtures do not show a 0 or a 3 reliably).
    pub fn length(&self) -> Option<i32> {
        self.raw.i32("length")
    }

    /// `is_plot_quest`.
    pub fn is_plot_quest(&self) -> Option<bool> {
        self.raw.bool("is_plot_quest")
    }

    /// `is_from_town_event`.
    pub fn is_from_town_event(&self) -> Option<bool> {
        self.raw.bool("is_from_town_event")
    }

    /// `map_name`: a fixed-map name for plot quests, empty for generated ones.
    pub fn map_name(&self) -> Option<&'a str> {
        self.raw.str("map_name")
    }

    /// `torch_setting`: empty or a rule id such as `bloodlight` (a game id).
    pub fn torch_setting(&self) -> Option<&'a str> {
        self.raw.str("torch_setting")
    }

    /// `raid_rules_override`: empty or a rule set id (`cc`).
    pub fn raid_rules_override(&self) -> Option<&'a str> {
        self.raw.str("raid_rules_override")
    }

    /// `goal_ids`: the objective ids (`explore_all_rooms`, `kill_shuffler_D`,
    /// ...). `None` when the field is missing or not a string list.
    pub fn goal_ids(&self) -> Option<&'a [String]> {
        match self.raw.get("goal_ids")? {
            crate::dson::Value::StrVec(v) => Some(v),
            _ => None,
        }
    }

    /// The reward block (`completion_reward`).
    pub fn reward(&self) -> Option<QuestReward<'a>> {
        self.raw
            .object("completion_reward")
            .map(|raw| QuestReward { raw })
    }
}

/// `completion_reward` of a quest.
#[derive(Clone, Copy, Debug)]
pub struct QuestReward<'a> {
    raw: &'a Object,
}

impl<'a> QuestReward<'a> {
    /// The raw block (`additional_threshold_trinket_rewards`,
    /// `trinket_retention_ids`, ... are not modelled).
    pub fn raw(&self) -> &'a Object {
        self.raw
    }

    /// `resolve_xp`: Resolve experience a finished quest pays each hero.
    pub fn resolve_xp(&self) -> Option<i32> {
        self.raw.i32("resolve_xp")
    }

    /// `items_definition.items`: gold, heirlooms, trinkets and other rewards.
    /// Empty when the block is missing; see [`QuestReward::has_items_block`].
    pub fn items(&self) -> Vec<RewardItem<'a>> {
        let Some(items) = self
            .raw
            .object("items_definition")
            .and_then(|d| d.object("items"))
        else {
            return Vec::new();
        };
        indexed_objects(items)
            .map(|(_, o)| RewardItem {
                id: o.str("id"),
                kind: o.str("type"),
                amount: o.i32("amount"),
            })
            .collect()
    }

    /// Whether `items_definition.items` exists.
    pub fn has_items_block(&self) -> bool {
        self.raw
            .object("items_definition")
            .and_then(|d| d.object("items"))
            .is_some()
    }

    /// Sum of the `gold` rewards (`None` when the items block is missing or a
    /// gold entry has no readable amount).
    pub fn gold(&self) -> Option<i64> {
        self.sum_of("gold")
    }

    /// Sum of the `heirloom` rewards with this id (`bust`, `portrait`, `deed`,
    /// `crest`): `None` as for [`QuestReward::gold`]; zero when the block is
    /// there and holds no such entry.
    pub fn heirloom(&self, id: &str) -> Option<i64> {
        if !self.has_items_block() {
            return None;
        }
        let mut total = 0i64;
        for it in self.items() {
            if it.kind == Some("heirloom") && it.id == Some(id) {
                total += i64::from(it.amount?);
            }
        }
        Some(total)
    }

    fn sum_of(&self, kind: &str) -> Option<i64> {
        if !self.has_items_block() {
            return None;
        }
        let mut total = 0i64;
        for it in self.items() {
            if it.kind == Some(kind) {
                total += i64::from(it.amount?);
            }
        }
        Some(total)
    }
}

/// One entry of a quest's reward items.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RewardItem<'a> {
    /// Item id (empty for gold; `crest`, `bust`, ... for heirlooms; a trinket
    /// id for trinkets).
    pub id: Option<&'a str>,
    /// Item type: `gold`, `heirloom`, `trinket`, `trinket_unlock`,
    /// `estate_currency` seen.
    pub kind: Option<&'a str>,
    /// Amount.
    pub amount: Option<i32>,
}
