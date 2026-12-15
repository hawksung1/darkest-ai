//! Views over `persist.town.json` (building stores and activity slots),
//! `persist.progression.json` and `persist.campaign_log.json`.
//!
//! Everything here was read off the upstream fixture saves (four profiles of
//! builds 21142 to 28385, `docs/research/install-data-economy-schema.md`
//! section 2). Prices are **not** in any save: the recruit price, the
//! building upgrade price and the Nomad Wagon price come from install data
//! (`dd_data::econ`) or the game screens.
//!
//! Absent or mistyped means `None`; an empty list is ambiguous with "block
//! missing", so each list has a `has_*` companion where it matters (CLAUDE.md
//! rule 3).

use crate::dson::{Document, Object};

use super::roster::HeroView;
use super::{ViewError, indexed_objects, root_of};

/// `persist.town.json`.
#[derive(Clone, Copy, Debug)]
pub struct TownView<'a> {
    root: &'a Object,
}

impl<'a> TownView<'a> {
    /// Wrap a decoded `persist.town.json`.
    pub fn new(doc: &'a Document) -> Result<Self, ViewError> {
        Ok(TownView {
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

    /// Names of the buildings the file lists (`abbey`, `tavern`, `stage_coach`,
    /// ...), in file order.
    pub fn building_names(&self) -> Vec<&'a str> {
        let Some(b) = self.root.object("buildings") else {
            return Vec::new();
        };
        b.nodes()
            .iter()
            .filter(|n| n.value.as_object().is_some())
            .map(|n| n.name.as_str())
            .collect()
    }

    /// Whether the `stage_coach.store.hero_recruit.generated` block exists. An
    /// empty list from [`TownView::stage_coach_recruits`] means "no recruits
    /// waiting" only when this is true.
    pub fn has_recruit_block(&self) -> bool {
        self.recruit_root().is_some()
    }

    /// The heroes waiting at the Stage Coach (`buildings.stage_coach.store.
    /// hero_recruit.generated.<guid>`): inline hero objects with the same
    /// fields as a roster hero (class, Resolve xp, quirks, ...). The recruit's
    /// **price is not stored**.
    pub fn stage_coach_recruits(&self) -> Vec<RecruitView<'a>> {
        let Some(gen_) = self.recruit_root() else {
            return Vec::new();
        };
        indexed_objects(gen_)
            .map(|(guid, raw)| RecruitView {
                hero: HeroView::from_object(guid, raw),
                rescued: raw.bool("rescued"),
            })
            .collect()
    }

    /// Whether the Nomad Wagon's `trinket_supply.inventory.items` block exists.
    pub fn has_nomad_stock_block(&self) -> bool {
        self.nomad_items().is_some()
    }

    /// Trinket ids the Nomad Wagon offers (`buildings.nomad_wagon.store.
    /// trinket_supply.inventory.items[].id`). Prices are not stored.
    pub fn nomad_wagon_trinket_ids(&self) -> Vec<&'a str> {
        let Some(items) = self.nomad_items() else {
            return Vec::new();
        };
        indexed_objects(items)
            .filter_map(|(_, o)| o.str("id"))
            .collect()
    }

    /// Every activity slot of every building (`buildings.<b>.activities.<a>.
    /// <slot>`): Abbey (`meditation`, `prayer`, `flagellation`), Tavern (`bar`,
    /// `gambling`, `brothel`), Sanitarium (`treatment`, `disease_treatment`).
    pub fn activity_slots(&self) -> Vec<ActivitySlot<'a>> {
        let mut out = Vec::new();
        let Some(buildings) = self.root.object("buildings") else {
            return out;
        };
        for b in buildings.nodes() {
            let Some(bo) = b.value.as_object() else {
                continue;
            };
            let Some(acts) = bo.object("activities") else {
                continue;
            };
            for a in acts.nodes() {
                let Some(ao) = a.value.as_object() else {
                    continue;
                };
                for (slot, so) in indexed_objects(ao) {
                    out.push(ActivitySlot {
                        building: &b.name,
                        activity: &a.name,
                        slot,
                        raw: so,
                    });
                }
            }
        }
        out
    }

    fn recruit_root(&self) -> Option<&'a Object> {
        self.root
            .object("buildings")?
            .object("stage_coach")?
            .object("store")?
            .object("hero_recruit")?
            .object("generated")
    }

    fn nomad_items(&self) -> Option<&'a Object> {
        self.root
            .object("buildings")?
            .object("nomad_wagon")?
            .object("store")?
            .object("trinket_supply")?
            .object("inventory")?
            .object("items")
    }
}

/// A hero waiting at the Stage Coach.
#[derive(Clone, Copy, Debug)]
pub struct RecruitView<'a> {
    /// The recruit as a hero (guid = its key under `generated`).
    pub hero: HeroView<'a>,
    /// `rescued`: as stored (meaning unverified; false for every fixture
    /// recruit).
    pub rescued: Option<bool>,
}

/// One slot of a building activity.
#[derive(Clone, Copy, Debug)]
pub struct ActivitySlot<'a> {
    /// Building key (`abbey`, `tavern`, `sanitarium`).
    pub building: &'a str,
    /// Activity key (`meditation`, `bar`, `treatment`, ...).
    pub activity: &'a str,
    /// Slot number within the activity (`0`, `1`, `2`).
    pub slot: u64,
    raw: &'a Object,
}

impl<'a> ActivitySlot<'a> {
    /// `hero`: roster guid of the hero in the slot, or 0 for an empty slot
    /// (0 is the value stored in every empty slot of the fixtures; a hero with
    /// guid 0 has not been seen).
    pub fn hero_guid(&self) -> Option<i32> {
        self.raw.i32("hero")
    }

    /// `visitsRemaining`.
    pub fn visits_remaining(&self) -> Option<i32> {
        self.raw.i32("visitsRemaining")
    }

    /// `resident_occupied`: as stored (-1 in nearly every slot; meaning
    /// unverified).
    pub fn resident_occupied(&self) -> Option<i32> {
        self.raw.i32("resident_occupied")
    }

    /// `is_side_effect_result`: as stored (true on some used slots; meaning
    /// unverified).
    pub fn is_side_effect_result(&self) -> Option<bool> {
        self.raw.bool("is_side_effect_result")
    }

    /// Whether the slot is in use. **Inferred** (not documented): in all 4
    /// fixture towns a slot has `hero != 0` exactly when `visitsRemaining` is
    /// 1, so this is `visits_remaining > 0`; `None` when it is unreadable.
    pub fn is_in_use(&self) -> Option<bool> {
        Some(self.visits_remaining()? > 0)
    }
}

/// `persist.progression.json`.
#[derive(Clone, Copy, Debug)]
pub struct ProgressionView<'a> {
    root: &'a Object,
}

impl<'a> ProgressionView<'a> {
    /// Wrap a decoded `persist.progression.json`.
    pub fn new(doc: &'a Document) -> Result<Self, ViewError> {
        Ok(ProgressionView {
            root: root_of(doc)?,
        })
    }

    /// The whole root object, including fields this view does not model.
    pub fn raw(&self) -> &'a Object {
        self.root
    }

    /// `dungeon.<name>.xp`: the stored per-dungeon progress counter. The wiki
    /// says boss unlocks depend on finished quests per region; that this
    /// number is that progress (and its unit) is **unverified** (E-BOSS).
    pub fn dungeon_xp(&self, dungeon: &str) -> Option<i32> {
        self.root.object("dungeon")?.object(dungeon)?.i32("xp")
    }

    /// The dungeons the file lists, with their stored `xp`.
    pub fn dungeon_xps(&self) -> Vec<(&'a str, Option<i32>)> {
        let Some(d) = self.root.object("dungeon") else {
            return Vec::new();
        };
        d.nodes()
            .iter()
            .filter_map(|n| Some((n.name.as_str(), n.value.as_object()?.i32("xp"))))
            .collect()
    }

    /// `total_quests_finished`.
    pub fn total_quests_finished(&self) -> Option<i32> {
        self.root.i32("total_quests_finished")
    }

    /// `total_successful_quests_finished`.
    pub fn total_successful_quests_finished(&self) -> Option<i32> {
        self.root.i32("total_successful_quests_finished")
    }

    /// `total_recruited_stage_coach_heroes`.
    pub fn total_recruited_stage_coach_heroes(&self) -> Option<i32> {
        self.root.i32("total_recruited_stage_coach_heroes")
    }

    /// `last_raid_success`.
    pub fn last_raid_success(&self) -> Option<bool> {
        self.root.bool("last_raid_success")
    }

    /// Number of entries in `completed_plot_quests_data` (completed plot
    /// quests; the quest id there is a name hash).
    pub fn completed_plot_quest_count(&self) -> Option<usize> {
        Some(self.root.object("completed_plot_quests_data")?.len())
    }

    /// The name hashes of the completed plot quests
    /// (`completed_plot_quests_data.<n>.plot_quest_id`).
    pub fn completed_plot_quest_ids(&self) -> Vec<i32> {
        let Some(c) = self.root.object("completed_plot_quests_data") else {
            return Vec::new();
        };
        indexed_objects(c)
            .filter_map(|(_, o)| o.i32("plot_quest_id"))
            .collect()
    }
}

/// `persist.campaign_log.json`.
#[derive(Clone, Copy, Debug)]
pub struct CampaignLogView<'a> {
    root: &'a Object,
}

impl<'a> CampaignLogView<'a> {
    /// Wrap a decoded `persist.campaign_log.json`.
    pub fn new(doc: &'a Document) -> Result<Self, ViewError> {
        Ok(CampaignLogView {
            root: root_of(doc)?,
        })
    }

    /// The whole root object, including fields this view does not model.
    pub fn raw(&self) -> &'a Object {
        self.root
    }

    /// `total_weeks`: as stored. It looks like a week counter (9 weeks in a
    /// 9-chapter log) but it is **not reliable**: in the five fixtures it is
    /// 9/9, 32/35, 48/47, 145/154 and 0/16 against the chapter count, so it
    /// is neither the chapter count nor always filled in. That it is the
    /// counter the Stygian/Bloodmoon clock uses is **unverified** (E-CLK);
    /// do not feed a week limit from it until E-CLK is recorded.
    pub fn total_weeks(&self) -> Option<i32> {
        self.root.i32("total_weeks")
    }

    /// Number of `chapters` entries (not equal to [`CampaignLogView::total_weeks`]
    /// in every fixture).
    pub fn chapter_count(&self) -> Option<usize> {
        Some(self.root.object("chapters")?.len())
    }
}
