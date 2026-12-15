//! What a camp decision can read from the saves: [`CampReading`].
//!
//! This is the save-side half of a live camp input. It copies only fields that
//! decode today and leaves every other camp-screen fact out, so the caller
//! (the planner's live adapter) sees exactly which of its inputs are still
//! unread. Nothing is guessed (CLAUDE.md rule 3); the list of what stays
//! unread is [`CampReading::UNREAD`].
//!
//! | CampInput-style fact | Source here | Status |
//! |---|---|---|
//! | party in the entrance room | `raid.in_area == map.map.entrance_id` | readable (`in_entrance_room`) |
//! | firewood held | `party.inventory` stacks `firewood` (`supply`) | readable, `None` when the inventory block is missing |
//! | food held | `party.inventory` stacks of type `provision` | readable, **inferred** that `provision` is food |
//! | camp points | `camp.camping_skill_points` | readable, as stored |
//! | skills used so far | `camp.skill_log` (+ `NameTable` for the skill id) | readable, timing unverified |
//! | meal eaten | `camp.phase` meaning unknown | **unread** |
//! | Outsiders' Bonfire built | upgrade id unknown | **unread** |
//! | per-hero bleed/blight | DoT stat types unconfirmed | **unread** |
//! | per-hero max HP | not stored; derived outside dd-save | **unread here** |

use crate::NameTable;

use super::{CampView, MapView, RaidView};

/// A camp-skill use with the skill id resolved when the name is known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CampSkillUseNamed {
    /// Roster guid of the hero.
    pub roster_id: Option<i32>,
    /// Camping skill id, `None` when the hash is unreadable or not in the
    /// name table (see `skill_hash`).
    pub skill_id: Option<String>,
    /// The stored hash.
    pub skill_hash: Option<i32>,
    /// `level` as stored.
    pub level: Option<i32>,
    /// `count` as stored.
    pub count: Option<i32>,
}

/// Camp facts readable from `persist.raid` (and `persist.map`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CampReading {
    /// `camp.phase` as stored (0 outside a camp; other values unverified).
    pub phase: Option<i32>,
    /// `camp.camping_skill_points` as stored.
    pub camp_points: Option<i32>,
    /// The party stands in the entrance area (`None` without a map or when
    /// either id is unreadable).
    pub in_entrance_room: Option<bool>,
    /// Firewood stacks summed (`None` when the inventory block is missing or a
    /// firewood stack has no readable amount).
    pub firewood: Option<u32>,
    /// Stacks of type `provision` summed. **Inferred** to be food (the
    /// fixtures show stacks of type `provision` with an empty id; food is the
    /// provision the game stacks by 12). `None` when unreadable.
    pub food: Option<u32>,
    /// `camp.skill_log`, `None` when the block is missing.
    pub skill_uses: Option<Vec<CampSkillUseNamed>>,
}

impl CampReading {
    /// Camp facts that no save field gives today (see the module table). A
    /// caller must report these as unread, never default them.
    pub const UNREAD: &'static [&'static str] = &[
        "meal_done (camp.phase meaning unknown)",
        "bonfire (Outsiders' Bonfire upgrade id unknown)",
        "per-hero bleed and blight (DoT stat types unconfirmed)",
        "per-hero max HP (not stored; derived from class data outside dd-save)",
        "skills allowed per camp (data, not save)",
    ];

    /// Read the camp facts. `map` may be `None` (then `in_entrance_room` is
    /// `None`); `names` resolves the skill hashes.
    pub fn new(raid: &RaidView<'_>, map: Option<&MapView<'_>>, names: &NameTable) -> Self {
        let camp: Option<CampView<'_>> = raid.camp();
        let in_entrance_room = match (raid.in_area(), map.and_then(MapView::entrance_id)) {
            (Some(a), Some(e)) => Some(a == e),
            _ => None,
        };
        let (firewood, food) = match raid.inventory() {
            // A stack that did not decode could be firewood: no total then.
            None => (None, None),
            Some(items) if items.iter().any(|i| i.kind.is_none()) => (None, None),
            Some(items) => (
                sum_stacks(&items, |i| {
                    i.kind == Some("supply") && i.id == Some("firewood")
                }),
                sum_stacks(&items, |i| i.kind == Some("provision")),
            ),
        };
        let skill_uses = camp.as_ref().and_then(CampView::skill_log).map(|log| {
            log.into_iter()
                .map(|u| CampSkillUseNamed {
                    roster_id: u.roster_id,
                    skill_id: u
                        .skill_hash
                        .and_then(|h| names.resolve(h))
                        .map(str::to_owned),
                    skill_hash: u.skill_hash,
                    level: u.level,
                    count: u.count,
                })
                .collect()
        });
        CampReading {
            phase: camp.as_ref().and_then(CampView::phase),
            camp_points: camp.as_ref().and_then(CampView::camping_skill_points),
            in_entrance_room,
            firewood,
            food,
            skill_uses,
        }
    }
}

/// Sum of the amounts of the stacks `pick` selects. `None` if a selected stack
/// has no readable non-negative amount (a partial sum would understate it).
fn sum_stacks(
    items: &[super::InventoryItem<'_>],
    pick: impl Fn(&super::InventoryItem<'_>) -> bool,
) -> Option<u32> {
    let mut total = 0u32;
    for it in items.iter().filter(|i| pick(i)) {
        total = total.checked_add(u32::try_from(it.amount?).ok()?)?;
    }
    Some(total)
}
