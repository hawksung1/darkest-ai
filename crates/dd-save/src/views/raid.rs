//! View over `persist.raid.json`: the current dungeon run and battle.
//!
//! The file exists only while the player is in a dungeon (`persist.game`
//! `inraid`). Layout and field meanings come from `docs/research/orak-dd1-state.md`
//! and the upstream fixture saves.

use crate::dson::{Document, Object, Value};

use super::{ViewError, indexed_objects, root_of};

/// `persist.raid.json`.
#[derive(Clone, Copy, Debug)]
pub struct RaidView<'a> {
    root: &'a Object,
}

impl<'a> RaidView<'a> {
    /// Wrap a decoded `persist.raid.json`.
    pub fn new(doc: &'a Document) -> Result<Self, ViewError> {
        Ok(RaidView {
            root: root_of(doc)?,
        })
    }

    /// The whole root object, including fields this view does not model.
    pub fn raw(&self) -> &'a Object {
        self.root
    }

    /// `inbattle`: whether a battle is in progress, as last written.
    pub fn in_battle(&self) -> Option<bool> {
        self.root.bool("inbattle")
    }

    /// `raid_instance.dungeon`: the dungeon id (`crypts`, `warrens`, ...). This is
    /// the **environment** the run takes place in (it selects monsters and
    /// art). It is not always the same word as [`GameView::raid_dungeon`](super::GameView::raid_dungeon):
    /// the tutorial run reports `weald` here and `tutorial` there. See
    /// [`RunContext`](super::RunContext) for both side by side.
    pub fn dungeon(&self) -> Option<&'a str> {
        self.instance()?.str("dungeon")
    }

    /// `raid_instance.id`: the quest id (`tutorial`, `plot_darkest_dungeon_1`,
    /// `generated_3`, ...).
    pub fn quest_id(&self) -> Option<&'a str> {
        self.instance()?.str("id")
    }

    /// `raid_instance.is_plot_quest`: true for story quests (the tutorial, the
    /// Darkest Dungeon quests, the Color of Madness quests).
    pub fn is_plot_quest(&self) -> Option<bool> {
        self.instance()?.bool("is_plot_quest")
    }

    /// Whether this run is the tutorial: `Some(true)` when the quest id is
    /// `tutorial`. Derived from [`RaidView::quest_id`] (observed once, in a
    /// build 28385 save: id `tutorial`, plot quest, dungeon `weald`); `None`
    /// when the quest id is unreadable.
    pub fn is_tutorial(&self) -> Option<bool> {
        Some(self.quest_id()? == "tutorial")
    }

    /// `raid_instance.type`: the quest type (`explore`, `kill_monster`, ...).
    pub fn quest_type(&self) -> Option<&'a str> {
        self.instance()?.str("type")
    }

    /// `raid_instance.difficulty` (the quest tier number as stored).
    pub fn difficulty(&self) -> Option<i32> {
        self.instance()?.i32("difficulty")
    }

    /// `raid_instance.length` (the quest length class as stored).
    pub fn length(&self) -> Option<i32> {
        self.instance()?.i32("length")
    }

    /// `raid_instance.goal_ids`: the quest goal ids.
    pub fn goal_ids(&self) -> Option<&'a [String]> {
        match self.instance()?.get("goal_ids")? {
            Value::StrVec(v) => Some(v),
            _ => None,
        }
    }

    /// `torchlight` as a number. The decoder stores it as integer bits; it is
    /// read as a float (the value 70.0 appears in real saves).
    pub fn torchlight(&self) -> Option<f32> {
        self.root.f32_lenient("torchlight")
    }

    /// `in_area`: id of the area (room or hallway) the party is in, a hash that
    /// matches [`AreaView::id`](super::AreaView::id) in `persist.map`.
    pub fn in_area(&self) -> Option<i32> {
        self.root.i32("in_area")
    }

    /// `areatile`: tile index inside the current area.
    pub fn area_tile(&self) -> Option<i32> {
        self.root.i32("areatile")
    }

    /// `version`: the save format version of this file (a counter; a value such
    /// as 40993 appears in build 28385).
    pub fn version(&self) -> Option<i32> {
        self.root.i32("version")
    }

    /// `start_elapsed_time` as stored (an integer; unit and reference clock are
    /// **unverified**, 0 at the start of a run).
    pub fn start_elapsed_time(&self) -> Option<i32> {
        self.root.i32("start_elapsed_time")
    }

    /// `teleported`: as stored (meaning unverified; `false` in every sample).
    pub fn teleported(&self) -> Option<bool> {
        self.root.bool("teleported")
    }

    /// `ambush_start_torchlight`. Stored like `torchlight` (integer bits of a
    /// float); 0.0 in every sample, so it is read as a float but the meaning is
    /// **unverified**.
    pub fn ambush_start_torchlight(&self) -> Option<f32> {
        self.root.f32_lenient("ambush_start_torchlight")
    }

    /// `shard_consume_percent`: a float; absent in older builds (`None`).
    pub fn shard_consume_percent(&self) -> Option<f32> {
        self.root.f32("shard_consume_percent")
    }

    /// `last_room_id`: id of the last room the party entered (a hash that matches
    /// [`AreaView::id`](super::AreaView::id)).
    pub fn last_room_id(&self) -> Option<i32> {
        self.root.i32("last_room_id")
    }

    /// `in_doorway`: the door the party is standing in, as stored (the sentinel
    /// target is written when there is none).
    pub fn in_doorway(&self) -> Option<DoorwayView> {
        let o = self.root.object("in_doorway")?;
        Some(DoorwayView {
            area_to: o.i32("area_to"),
            tile_to: o.i32("tile_to"),
            implied: o.bool("implied"),
        })
    }

    /// `has_mash_data`: whether `mash` holds the dungeon's monster-group
    /// ("mash") data.
    pub fn has_mash_data(&self) -> Option<bool> {
        self.root.bool("has_mash_data")
    }

    /// `mash.valid_additional_mash_entry_indexes`: indexes as stored.
    pub fn mash_valid_additional_entry_indexes(&self) -> Option<&'a [i32]> {
        self.root
            .object("mash")?
            .get("valid_additional_mash_entry_indexes")?
            .as_int_vec()
    }

    /// `boss_last_blow_hero_guid`: roster guid of the hero who landed the last
    /// blow on a boss, 0 when none (as stored).
    pub fn boss_last_blow_hero_guid(&self) -> Option<i32> {
        self.root.i32("boss_last_blow_hero_guid")
    }

    /// `ancestor_narration_index`: as stored.
    pub fn ancestor_narration_index(&self) -> Option<i32> {
        self.root.i32("ancestor_narration_index")
    }

    /// `number_of_flashbacks`: as stored.
    pub fn number_of_flashbacks(&self) -> Option<i32> {
        self.root.i32("number_of_flashbacks")
    }

    /// `raid_finish_quirk_monster_class_ids`: monster-class name hashes (see
    /// [`NameTable`](crate::NameTable)); `None` if missing or not an int array.
    pub fn raid_finish_quirk_monster_class_ids(&self) -> Option<&'a [i32]> {
        self.root
            .get("raid_finish_quirk_monster_class_ids")?
            .as_int_vec()
    }

    /// `camp`: camp state of the run.
    pub fn camp(&self) -> Option<CampView<'a>> {
        self.root.object("camp").map(|raw| CampView { raw })
    }

    /// Top-level fields this view reads through a typed accessor.
    pub const MODELLED_TOP_LEVEL_FIELDS: &'static [&'static str] = &[
        "version",
        "raid_instance",
        "in_area",
        "start_elapsed_time",
        "teleported",
        "torchlight",
        "ambush_start_torchlight",
        "shard_consume_percent",
        "areatile",
        "last_room_id",
        "in_doorway",
        "party",
        "camp",
        "loot",
        "inbattle",
        "has_mash_data",
        "mash",
        "boss_last_blow_hero_guid",
        "ancestor_narration_index",
        "raid_finish_quirk_monster_class_ids",
        "number_of_flashbacks",
        "battle",
    ];

    /// Top-level fields that have been **seen** in saves and are deliberately not
    /// modelled: they stay reachable through [`RaidView::raw`]. `stat_database`
    /// (per-run statistics with event parameters), `combat_start_turn_act_out_counts`
    /// (empty in every sample) and `wave_logic` (wave dungeons only) have no
    /// consumer yet and their semantics are unverified. (`loot` moved to the
    /// modelled list with [`RaidView::loot`].)
    pub const UNMODELLED_TOP_LEVEL_FIELDS: &'static [&'static str] = &[
        "stat_database",
        "combat_start_turn_act_out_counts",
        "wave_logic",
    ];

    /// Names of the top-level fields present in this file that are in neither
    /// [`RaidView::MODELLED_TOP_LEVEL_FIELDS`] nor
    /// [`RaidView::UNMODELLED_TOP_LEVEL_FIELDS`]: fields a newer game build may
    /// have added. Empty for every file seen so far.
    pub fn unlisted_top_level_fields(&self) -> Vec<&'a str> {
        self.root
            .nodes()
            .iter()
            .map(|n| n.name.as_str())
            .filter(|n| {
                !Self::MODELLED_TOP_LEVEL_FIELDS.contains(n)
                    && !Self::UNMODELLED_TOP_LEVEL_FIELDS.contains(n)
            })
            .collect()
    }

    /// `party.heroes`: roster guids of the party, front rank first.
    pub fn party_roster_guids(&self) -> Option<&'a [i32]> {
        self.root.object("party")?.get("heroes")?.as_int_vec()
    }

    /// `party.inventory.items`: supplies, gold, heirlooms carried in the dungeon.
    /// `None` when the block is missing (unreadable, not "empty"); a stack
    /// that is not an object is listed with every field `None` instead of
    /// being dropped.
    pub fn inventory(&self) -> Option<Vec<InventoryItem<'a>>> {
        let items = self
            .root
            .object("party")
            .and_then(|p| p.object("inventory"))
            .and_then(|i| i.object("items"))?;
        Some(inventory_items_of(items))
    }

    /// The `loot` block: the pending loot window and the items already owned
    /// by the run. `None` when the block is missing.
    ///
    /// **Shape is inferred, not seen**: in every fixture save (6 raids, builds
    /// 21142 to 28385) both lists are empty, so the entry layout is assumed to
    /// match `party.inventory.items` (`id`, `type`, `amount`) and the queue's
    /// own entry layout is unknown (only its length is read). Experiment
    /// E-ECO-1 must record a non-empty loot block before any consumer relies
    /// on this.
    pub fn loot(&self) -> Option<LootView<'a>> {
        self.root.object("loot").map(|raw| LootView { raw })
    }

    /// The `battle` block, present whenever the game wrote one. Check
    /// [`RaidView::in_battle`] to know whether a battle is actually running.
    pub fn battle(&self) -> Option<BattleView<'a>> {
        self.root.object("battle").map(|raw| BattleView { raw })
    }

    fn instance(&self) -> Option<&'a Object> {
        self.root.object("raid_instance")
    }
}

/// `in_doorway`: a door, as stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DoorwayView {
    /// Target area id (a hash; a sentinel when the party is not in a doorway).
    pub area_to: Option<i32>,
    /// Target tile index.
    pub tile_to: Option<i32>,
    /// `implied`.
    pub implied: Option<bool>,
}

/// The `camp` block.
#[derive(Clone, Copy, Debug)]
pub struct CampView<'a> {
    raw: &'a Object,
}

impl<'a> CampView<'a> {
    /// The raw block, including fields this view does not model (`skill_log`,
    /// `party_skill_log`).
    pub fn raw(&self) -> &'a Object {
        self.raw
    }

    /// `phase`: as stored (0 outside a camp; other values unverified).
    pub fn phase(&self) -> Option<i32> {
        self.raw.i32("phase")
    }

    /// `camping_skill_points`: as stored.
    pub fn camping_skill_points(&self) -> Option<i32> {
        self.raw.i32("camping_skill_points")
    }

    /// `camp_finish_flashback_class_id`: a class-id hash, 0 when none.
    pub fn camp_finish_flashback_class_id(&self) -> Option<i32> {
        self.raw.i32("camp_finish_flashback_class_id")
    }

    /// `skill_log`: the camping skills used so far in this run, one entry per
    /// (hero, skill, level). `None` when the block is missing. Seen in three
    /// fixtures with 3 or 4 entries; whether an entry is added when the skill
    /// is used or when the camp ends, and whether the log is cleared when a
    /// camp ends, is **unverified** (E-CAMP).
    pub fn skill_log(&self) -> Option<Vec<CampSkillUse>> {
        let log = self.raw.object("skill_log")?;
        Some(
            indexed_objects(log)
                .map(|(_, o)| CampSkillUse {
                    roster_id: o.i32("roster_id"),
                    skill_hash: o.i32("skill_id"),
                    level: o.i32("level"),
                    count: o.i32("count"),
                })
                .collect(),
        )
    }

    /// Whether `party_skill_log` exists. Its entries are **never non-empty in
    /// any fixture**, so their layout is unknown and not decoded.
    pub fn has_party_skill_log(&self) -> bool {
        self.raw.object("party_skill_log").is_some()
    }
}

/// One entry of `camp.skill_log`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CampSkillUse {
    /// `roster_id`: roster guid of the hero who used the skill.
    pub roster_id: Option<i32>,
    /// `skill_id`: the **name hash** of the camping skill id (resolves through
    /// [`crate::NameTable`]: `way_of_scales`, `tactics`, `weapons_practice`, ...
    /// in the fixtures).
    pub skill_hash: Option<i32>,
    /// `level`: the skill's upgrade level as stored (0 in all fixtures).
    pub level: Option<i32>,
    /// `count`: as stored (1 in all fixtures; meaning "uses so far" is
    /// inferred).
    pub count: Option<i32>,
}

/// The `loot` block, see [`RaidView::loot`].
#[derive(Clone, Copy, Debug)]
pub struct LootView<'a> {
    raw: &'a Object,
}

impl<'a> LootView<'a> {
    /// The raw block.
    pub fn raw(&self) -> &'a Object {
        self.raw
    }

    /// Number of entries in `queue` (the entry layout is unknown).
    pub fn queue_len(&self) -> Option<usize> {
        Some(self.raw.object("queue")?.len())
    }

    /// `queue_items.items` (layout inferred from the inventory, see
    /// [`RaidView::loot`]); `None` when the block is missing.
    pub fn queue_items(&self) -> Option<Vec<InventoryItem<'a>>> {
        Some(inventory_items_of(
            self.raw.object("queue_items")?.object("items")?,
        ))
    }

    /// `owned_items.items` (layout inferred, see above).
    pub fn owned_items(&self) -> Option<Vec<InventoryItem<'a>>> {
        Some(inventory_items_of(
            self.raw.object("owned_items")?.object("items")?,
        ))
    }
}

fn inventory_items_of(items: &Object) -> Vec<InventoryItem<'_>> {
    items
        .indexed()
        .map(|(slot, v)| match v.as_object() {
            Some(o) => InventoryItem {
                slot,
                id: o.str("id"),
                kind: o.str("type"),
                amount: o.i32("amount"),
            },
            None => InventoryItem {
                slot,
                id: None,
                kind: None,
                amount: None,
            },
        })
        .collect()
}

/// One stack in the party inventory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InventoryItem<'a> {
    /// The key of the stack in `party.inventory.items` (`"0"`, `"1"`, ...).
    /// That it equals the stack's grid position in the game's inventory
    /// panel is **unverified**.
    pub slot: u64,
    /// Item id (empty for gold and provisions).
    pub id: Option<&'a str>,
    /// Item type (`supply`, `gold`, `heirloom`, `trinket`, `provision`).
    pub kind: Option<&'a str>,
    /// Stack size.
    pub amount: Option<i32>,
}

/// The `battle` block.
#[derive(Clone, Copy, Debug)]
pub struct BattleView<'a> {
    raw: &'a Object,
}

impl<'a> BattleView<'a> {
    /// The raw block, including fields this view does not model.
    pub fn raw(&self) -> &'a Object {
        self.raw
    }

    /// `round`: the battle round counter.
    pub fn round(&self) -> Option<i32> {
        self.raw.i32("round")
    }

    /// `currentturn`: the game's turn counter within the round. Its exact
    /// meaning (an index into which ordered list) is **unverified**; Orak's
    /// authors call it unreliable. Do not decode it into an actor until
    /// experiments E3/E4 have measured it.
    pub fn current_turn(&self) -> Option<i32> {
        self.raw.i32("currentturn")
    }

    /// `before_turn_save`: `true` for the save written at the start of a round,
    /// `false` for saves written after an action [reported by jjong0/dd-overlay;
    /// not yet confirmed here].
    pub fn before_turn_save(&self) -> Option<bool> {
        self.raw.bool("before_turn_save")
    }

    /// `seed`: the battle RNG seed word as stored. Advice must not use it to
    /// predict rolls (`docs/research/prior-art-and-data-sources.md` 4.4).
    pub fn seed(&self) -> Option<i32> {
        self.raw.i32("seed")
    }

    /// `round_stall_count`.
    pub fn round_stall_count(&self) -> Option<i32> {
        self.raw.i32("round_stall_count")
    }

    /// `retreatattempts`.
    pub fn retreat_attempts(&self) -> Option<i32> {
        self.raw.i32("retreatattempts")
    }

    /// `party_surprised`.
    pub fn party_surprised(&self) -> Option<bool> {
        self.raw.bool("party_surprised")
    }

    /// `monsters_surprised`.
    pub fn monsters_surprised(&self) -> Option<bool> {
        self.raw.bool("monsters_surprised")
    }

    /// `monster_actor_guid_offset`: as stored (meaning unverified).
    pub fn monster_actor_guid_offset(&self) -> Option<i32> {
        self.raw.i32("monster_actor_guid_offset")
    }

    /// `previous_stall_accelerated`: as stored.
    pub fn previous_stall_accelerated(&self) -> Option<bool> {
        self.raw.bool("previous_stall_accelerated")
    }

    /// `flashback_class_id`: a class-id hash, as stored.
    pub fn flashback_class_id(&self) -> Option<i32> {
        self.raw.i32("flashback_class_id")
    }

    /// `consecutive_monster_crits`: as stored.
    pub fn consecutive_monster_crits(&self) -> Option<i32> {
        self.raw.i32("consecutive_monster_crits")
    }

    /// `consecutive_monster_dodges`: as stored.
    pub fn consecutive_monster_dodges(&self) -> Option<i32> {
        self.raw.i32("consecutive_monster_dodges")
    }

    /// `current_hero_consecutive_miss_acc_buff`: as stored.
    pub fn current_hero_consecutive_miss_acc_buff(&self) -> Option<i32> {
        self.raw.i32("current_hero_consecutive_miss_acc_buff")
    }

    /// `battle` fields read through a typed accessor (the lists `enemies` and
    /// `initiative` through [`BattleView::enemies`] and the initiative methods).
    pub const MODELLED_FIELDS: &'static [&'static str] = &[
        "round",
        "currentturn",
        "before_turn_save",
        "seed",
        "round_stall_count",
        "retreatattempts",
        "party_surprised",
        "monsters_surprised",
        "monster_actor_guid_offset",
        "previous_stall_accelerated",
        "flashback_class_id",
        "consecutive_monster_crits",
        "consecutive_monster_dodges",
        "current_hero_consecutive_miss_acc_buff",
        "enemies",
        "initiative",
    ];

    /// `battle` fields seen and deliberately not modelled
    /// (`consecutive_hero_stun_counts`, `consecutive_monster_stun_counts`: stun
    /// streak maps, semantics unverified); reachable through [`BattleView::raw`].
    pub const UNMODELLED_FIELDS: &'static [&'static str] = &[
        "consecutive_hero_stun_counts",
        "consecutive_monster_stun_counts",
    ];

    /// Fields of this block in neither list (a newer build may add some).
    pub fn unlisted_fields(&self) -> Vec<&'a str> {
        self.raw
            .nodes()
            .iter()
            .map(|n| n.name.as_str())
            .filter(|n| !Self::MODELLED_FIELDS.contains(n) && !Self::UNMODELLED_FIELDS.contains(n))
            .collect()
    }

    /// `enemies`: the monsters, in the order the game stores them.
    pub fn enemies(&self) -> Vec<EnemyView<'a>> {
        let Some(enemies) = self.raw.object("enemies") else {
            return Vec::new();
        };
        indexed_objects(enemies)
            .map(|(slot, raw)| EnemyView { slot, raw })
            .collect()
    }

    /// `initiative.heroes`: heroes with their initiative roll, as stored.
    pub fn initiative_heroes(&self) -> Vec<InitiativeEntry> {
        self.initiative_list("heroes", "roster_guid")
    }

    /// `initiative.monsters`: monsters with their initiative roll, as stored.
    pub fn initiative_monsters(&self) -> Vec<InitiativeEntry> {
        self.initiative_list("monsters", "battle_guid")
    }

    fn initiative_list(&self, list: &str, guid_key: &str) -> Vec<InitiativeEntry> {
        let Some(entries) = self.raw.object("initiative").and_then(|i| i.object(list)) else {
            return Vec::new();
        };
        indexed_objects(entries)
            .map(|(_, o)| InitiativeEntry {
                guid: o.i32(guid_key),
                initiative_bits: o.i32("initiative"),
                // Floats (8.008, 17.01 in real saves); the decoder does not know
                // the field, so it arrives as bits.
                initiative: o.f32_lenient("initiative"),
                is_bonus: o.bool("is_bonus"),
            })
            .collect()
    }
}

/// One entry of the initiative lists.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InitiativeEntry {
    /// `roster_guid` (heroes) or `battle_guid` (monsters).
    pub guid: Option<i32>,
    /// The stored integer.
    pub initiative_bits: Option<i32>,
    /// The stored integer read as an IEEE-754 float. Plausible values (about
    /// 8.0 for heroes, 17.0 for monsters in the fixtures) support this reading,
    /// but it has not been compared against in-game values yet.
    pub initiative: Option<f32>,
    /// `is_bonus`.
    pub is_bonus: Option<bool>,
}

/// One monster of `battle.enemies`.
#[derive(Clone, Copy, Debug)]
pub struct EnemyView<'a> {
    slot: u64,
    raw: &'a Object,
}

impl<'a> EnemyView<'a> {
    /// The raw entry, including fields this view does not model.
    pub fn raw(&self) -> &'a Object {
        self.raw
    }

    /// Key of the entry in `enemies` (not a rank).
    pub fn slot(&self) -> u64 {
        self.slot
    }

    /// `is_hero` (false for monsters).
    pub fn is_hero(&self) -> Option<bool> {
        self.raw.bool("is_hero")
    }

    /// `data.battle_guid`: matches `initiative.monsters[].battle_guid`.
    pub fn battle_guid(&self) -> Option<i32> {
        self.data()?.i32("battle_guid")
    }

    /// `data.monster_class`: the monster id (`cultist_acolyte_D`, ...).
    pub fn monster_class(&self) -> Option<&'a str> {
        self.data()?.str("monster_class")
    }

    /// `data.actor.current_hp`: absolute hit points.
    pub fn current_hp(&self) -> Option<f32> {
        self.actor()?.f32("current_hp")
    }

    /// `data.actor.stunned`: stun counter as stored.
    pub fn stunned(&self) -> Option<i32> {
        self.actor()?.i32("stunned")
    }

    /// `data.actor.performing_turn`: as stored (meaning unverified).
    pub fn performing_turn(&self) -> Option<i32> {
        self.actor()?.i32("performing_turn")
    }

    /// `data.actor.buff_group`: active buffs and debuffs.
    pub fn buffs(&self) -> Vec<BuffView<'a>> {
        buffs_of(self.actor())
    }

    /// `data.monster_brain.skill_cooldown_*`: skills on cooldown (skill name
    /// hashes, see [`NameTable`](crate::NameTable)). `None` if the two arrays
    /// are missing or disagree in length.
    pub fn skill_cooldowns(&self) -> Option<Vec<SkillCooldown>> {
        let brain = self.data()?.object("monster_brain")?;
        let keys = brain.get("skill_cooldown_keys")?.as_int_vec()?;
        let values = brain.get("skill_cooldown_values")?.as_int_vec()?;
        (keys.len() == values.len()).then(|| {
            keys.iter()
                .zip(values)
                .map(|(&skill_hash, &rounds)| SkillCooldown { skill_hash, rounds })
                .collect()
        })
    }

    fn data(&self) -> Option<&'a Object> {
        self.raw.object("data")
    }

    fn actor(&self) -> Option<&'a Object> {
        self.data()?.object("actor")
    }
}

/// A skill cooldown entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkillCooldown {
    /// Name hash of the skill id.
    pub skill_hash: i32,
    /// Value as stored (rounds remaining).
    pub rounds: i32,
}

/// One entry of an actor's `buff_group`.
#[derive(Clone, Copy, Debug)]
pub struct BuffView<'a> {
    key: u64,
    raw: &'a Object,
}

impl<'a> BuffView<'a> {
    /// Key in the buff group (the buff guid).
    pub fn key(&self) -> u64 {
        self.key
    }

    /// The raw entry.
    pub fn raw(&self) -> &'a Object {
        self.raw
    }

    /// `id`: buff id (often empty for skill-applied buffs).
    pub fn id(&self) -> Option<&'a str> {
        self.raw.str("id")
    }

    /// `stat_type`: numeric stat category as stored (mapping not documented).
    pub fn stat_type(&self) -> Option<i32> {
        self.raw.i32("stat_type")
    }

    /// `stat_sub_type`: for example `damage_low`.
    pub fn stat_sub_type(&self) -> Option<&'a str> {
        self.raw.str("stat_sub_type")
    }

    /// `amount`: the buff magnitude (a float field).
    pub fn amount(&self) -> Option<f32> {
        self.raw.f32("amount")
    }

    /// `duration`: remaining duration as stored (-1 for none).
    pub fn duration(&self) -> Option<i32> {
        self.raw.i32("duration")
    }

    /// `duration_type`: for example `after_turn`.
    pub fn duration_type(&self) -> Option<&'a str> {
        self.raw.str("duration_type")
    }

    /// `source_guid`: the actor that applied it (0 when none).
    pub fn source_guid(&self) -> Option<i32> {
        self.raw.i32("source_guid")
    }

    /// `rule`: the condition the buff applies under (0 = always; other
    /// values are conditions such as "against a monster type").
    pub fn rule(&self) -> Option<i32> {
        self.raw.i32("rule")
    }
}

/// Buffs of an actor object (`actor.buff_group`); shared with the roster view.
pub(super) fn buffs_of<'a>(actor: Option<&'a Object>) -> Vec<BuffView<'a>> {
    let Some(group) = actor.and_then(|a| a.object("buff_group")) else {
        return Vec::new();
    };
    indexed_objects(group)
        .map(|(key, raw)| BuffView { key, raw })
        .collect()
}
