//! Typed, read-only views over a decoded [`Document`].
//!
//! A view borrows the document and exposes typed accessors. The rules:
//!
//! * **Absent or mistyped means `None`.** A field that is missing, or present
//!   with a type other than expected, reads as `None`; nothing is defaulted
//!   (CLAUDE.md rule 3).
//! * **Unknown fields are preserved.** Views never copy or drop data; every
//!   view has `raw()` returning the underlying [`Object`], so a
//!   field the view does not model is still reachable.
//! * **Identity by game id.** Hero classes, monsters, buffs and items are
//!   identified by their internal English ids (plain strings in the save).
//!   Player-chosen text (hero names, the estate name) is available only through
//!   methods named `player_*`, which the redacted dump never calls.
//! * **Semantics we have not verified are not interpreted.** Raw numbers keep
//!   their meaning in the doc comment (for example `roster.status`).
//!
//! What the formats allow today comes from `docs/research/save-inspection.md`,
//! `docs/research/orak-dd1-state.md` and the upstream fixture saves; the
//! battle-time write behaviour of `persist.raid.json` is still unmeasured
//! (experiments E3/E4), so a battle view is a snapshot of whatever the game last
//! wrote, not necessarily the screen.

mod camp_reading;
mod context;
mod estate;
mod game;
mod map;
mod quest;
mod raid;
mod roster;
mod snapshot;
mod town;
mod upgrades;
mod walk;

use std::fmt;

use crate::dson::{Document, Object};

pub use camp_reading::{CampReading, CampSkillUseNamed};
pub use context::RunContext;
pub use estate::{EstateView, WalletEntry};
pub use game::{GameView, OptionFlags};
pub use map::{AreaView, BoundsReading, DoorView, GridBounds, MapView, TileView};
pub use quest::{QuestEntry, QuestReward, QuestView, RewardItem};
pub use raid::{
    BattleView, BuffView, CampSkillUse, CampView, DoorwayView, EnemyView, InitiativeEntry,
    InventoryItem, LootView, RaidView, SkillCooldown,
};
pub use roster::{HeroView, PartyMember, QuirkView, RosterView, party_heroes};
pub use snapshot::{
    BattleSnapshot, BuffSpan, DOT_STAT_TYPES_CONFIRMED, DotKind, InitiativeSlot, STAT_TYPE_ADD,
    STAT_TYPE_DOT_BLEED, STAT_TYPE_DOT_BLIGHT, STAT_TYPE_MULTIPLY, STAT_TYPE_RESISTANCE,
    SnapshotBuff, SnapshotEnemy, SnapshotHero, SnapshotIssue, SnapshotItem, SnapshotStatus,
    UnitKey,
};
pub use town::{ActivitySlot, CampaignLogView, ProgressionView, RecruitView, TownView};
pub use upgrades::{LoadingScreenView, UpgradeEntry, UpgradesView};
pub use walk::{AreaKind, WalkArea, WalkIssue, WalkLink, WalkPosition, WalkSnapshot, WalkTile};

/// The document is not the file kind the view expects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewError {
    /// What was expected, for example `object root`.
    pub expected: &'static str,
}

impl fmt::Display for ViewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unexpected save layout: expected {}", self.expected)
    }
}

impl std::error::Error for ViewError {}

pub(crate) fn root_of(doc: &Document) -> Result<&Object, ViewError> {
    doc.root_object().ok_or(ViewError {
        expected: "an object root",
    })
}

/// Children of an object keyed `"0"`, `"1"`, ... that are objects, in file order.
pub(crate) fn indexed_objects(obj: &Object) -> impl Iterator<Item = (u64, &Object)> {
    obj.indexed().filter_map(|(k, v)| Some((k, v.as_object()?)))
}
