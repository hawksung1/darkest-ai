//! The dungeon identity of a run, read from `persist.raid` and `persist.game`
//! together.
//!
//! The two files do not always agree on the word for the dungeon, and neither
//! says that a run is a tutorial in one obvious field. What one tutorial save of
//! build 28385 shows (a profile created for experiments; the first dungeon):
//!
//! | Field | Value | Meaning |
//! |---|---|---|
//! | `persist.raid` `raid_instance.id` | `tutorial` | the quest id |
//! | `persist.raid` `raid_instance.is_plot_quest` | `true` | story quest |
//! | `persist.raid` `raid_instance.dungeon` | `weald` | the environment (monsters, art) |
//! | `persist.game` `raiddungeon` | `tutorial` | the game's name for the run's dungeon |
//! | `persist.game` `game_mode` | `bloodmoon` | the **profile's** campaign mode |
//!
//! `game_mode` is a property of the whole profile (`radiant`, `darkest`,
//! `bloodmoon`, ...), so it says nothing about the dungeon; the Bloodmoon label
//! on a tutorial run is not a contradiction. In the one non-tutorial pair with
//! both files (a generated `warrens` quest of build 23941) `raid_instance.dungeon`
//! and `raiddungeon` are the same word, so the difference is specific to the
//! tutorial [confirmed on two saves, not generalised]. Which of the two the game
//! uses for which purpose beyond that is **unverified**.
//!
//! Practical rule for consumers: pick monsters, hazards and art by
//! [`RunContext::environment_dungeon`] (the raid's `dungeon`), and treat the
//! tutorial as a flag ([`RunContext::is_tutorial`]), never as a dungeon id.

use super::{GameView, RaidView};

/// Both dungeon names of a run, plus the quest and mode they come with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunContext<'a> {
    /// `persist.raid` `raid_instance.dungeon`: the environment (`weald` in the
    /// tutorial).
    pub environment_dungeon: Option<&'a str>,
    /// `persist.game` `raiddungeon`: the game's own name for the run's dungeon
    /// (`tutorial` in the tutorial, `none` in town).
    pub game_raid_dungeon: Option<&'a str>,
    /// `persist.raid` `raid_instance.id`.
    pub quest_id: Option<&'a str>,
    /// `persist.raid` `raid_instance.is_plot_quest`.
    pub is_plot_quest: Option<bool>,
    /// The quest id is `tutorial` (derived).
    pub is_tutorial: Option<bool>,
    /// `persist.game` `game_mode`: the profile's campaign mode, **not** a
    /// property of the dungeon.
    pub profile_game_mode: Option<&'a str>,
    /// `persist.game` `inraid`.
    pub in_raid: Option<bool>,
}

impl<'a> RunContext<'a> {
    /// Join the two views. Nothing is inferred: each field is `None` when its
    /// source field is unreadable.
    pub fn new(raid: &RaidView<'a>, game: &GameView<'a>) -> Self {
        RunContext {
            environment_dungeon: raid.dungeon(),
            game_raid_dungeon: game.raid_dungeon(),
            quest_id: raid.quest_id(),
            is_plot_quest: raid.is_plot_quest(),
            is_tutorial: raid.is_tutorial(),
            profile_game_mode: game.game_mode(),
            in_raid: game.in_raid(),
        }
    }

    /// Whether the two files name the dungeon differently (`None` if either is
    /// unreadable). True for the tutorial; do not treat it as an error.
    pub fn dungeon_names_differ(&self) -> Option<bool> {
        Some(self.environment_dungeon? != self.game_raid_dungeon?)
    }

    /// Whether `persist.game` says the run is the tutorial (`raiddungeon` is
    /// `tutorial`). Agrees with [`RunContext::is_tutorial`] in the one sample;
    /// both are exposed so a disagreement is visible instead of hidden.
    pub fn game_says_tutorial(&self) -> Option<bool> {
        Some(self.game_raid_dungeon? == "tutorial")
    }
}
