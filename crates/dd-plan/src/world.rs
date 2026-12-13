//! The read-only world snapshot the modules consume. Every field is an
//! `Option`: `None` means "not read" (rule 3), never "zero" or "default".
//! The S0 field set is the minimum the stubs need; `dd-app` fills it later
//! (planner.md 3.1, T0-f).

use std::collections::BTreeSet;

use dd_data::outofcombat::OocDomain;

use crate::campaign::{Clock, Mode};

/// Snapshot of what is known now.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorldView {
    /// Difficulty mode, if known.
    pub mode: Option<Mode>,
    /// Week and hero-death counters.
    pub clock: Clock,
    /// Gold in the estate.
    pub gold: Option<u64>,
    /// Heroes in the roster.
    pub roster_size: Option<u32>,
    /// Quest ids on offer in the hamlet.
    pub quests_on_offer: Option<Vec<String>>,
    /// Whether a raid is under way.
    pub raid_active: Option<bool>,
    /// Rooms of the current dungeon map that are decoded.
    pub map_rooms_known: Option<u32>,
    /// Torchlight, 0..=100.
    pub torch: Option<u8>,
    /// Food items in the inventory.
    pub food: Option<u32>,
    /// Camping skill points left, while camping.
    pub camp_points: Option<u32>,
    /// Which out-of-combat data domains were loaded (`None`: unknown).
    pub data_loaded: Option<BTreeSet<OocDomain>>,
}
