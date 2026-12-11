//! View over `persist.game.json`: global flags and options.

use crate::dson::{Document, Object, Value};

use super::{ViewError, indexed_objects, root_of};

/// `persist.game.json`.
#[derive(Clone, Copy, Debug)]
pub struct GameView<'a> {
    root: &'a Object,
}

/// A two-state option as stored (`profile_options.values.<name>`): two
/// booleans whose roles (current value and default, most likely) are not
/// documented, so both are returned as stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptionFlags {
    /// First stored boolean.
    pub first: bool,
    /// Second stored boolean.
    pub second: bool,
}

impl<'a> GameView<'a> {
    /// Wrap a decoded `persist.game.json`.
    pub fn new(doc: &'a Document) -> Result<Self, ViewError> {
        Ok(GameView {
            root: root_of(doc)?,
        })
    }

    /// The whole root object, including fields this view does not model.
    pub fn raw(&self) -> &'a Object {
        self.root
    }

    /// `inraid`: whether the player is in a dungeon (so `persist.raid` and
    /// `persist.map` exist).
    pub fn in_raid(&self) -> Option<bool> {
        self.root.bool("inraid")
    }

    /// `raiddungeon`: the game's name for the dungeon while in a raid (`none`
    /// in town). In the tutorial this is `tutorial` while `persist.raid` reports
    /// the environment (`weald`); see [`RunContext`](super::RunContext).
    pub fn raid_dungeon(&self) -> Option<&'a str> {
        self.root.str("raiddungeon")
    }

    /// Whether `raiddungeon` is `tutorial` (`None` if unreadable).
    pub fn raid_is_tutorial(&self) -> Option<bool> {
        Some(self.raid_dungeon()? == "tutorial")
    }

    /// `game_mode`: the **profile's** campaign mode (`radiant`, `darkest`,
    /// `bloodmoon`, ... as stored). It is not a property of the current dungeon:
    /// a tutorial run on a `bloodmoon` profile reads `bloodmoon`.
    pub fn game_mode(&self) -> Option<&'a str> {
        self.root.str("game_mode")
    }

    /// `dd_options_altered`.
    pub fn options_altered(&self) -> Option<bool> {
        self.root.bool("dd_options_altered")
    }

    /// `version`: the save format version of this file.
    pub fn version(&self) -> Option<i32> {
        self.root.i32("version")
    }

    /// One of the two-boolean `profile_options.values` entries, for example
    /// `retreats_can_fail` or `stall_penalty`.
    pub fn option(&self, name: &str) -> Option<OptionFlags> {
        match self.values()?.get(name)? {
            Value::TwoBool(first, second) => Some(OptionFlags {
                first: *first,
                second: *second,
            }),
            _ => None,
        }
    }

    /// Text options of `profile_options.values` (`town_events`, `never_again`).
    pub fn text_option(&self, name: &str) -> Option<&'a str> {
        self.values()?.str(name)
    }

    /// `dlc`: ids of the DLC the save lists (`musketeer`, `crimson_court`, ...).
    pub fn dlc_names(&self) -> Vec<&'a str> {
        let Some(dlc) = self.root.object("dlc") else {
            return Vec::new();
        };
        indexed_objects(dlc)
            .filter_map(|(_, o)| o.str("name"))
            .collect()
    }

    /// `estatename`. **Player-chosen text**: never log or print it in shared
    /// output (the redacted dump does not).
    pub fn player_estate_name(&self) -> Option<&'a str> {
        self.root.str("estatename")
    }

    fn values(&self) -> Option<&'a Object> {
        self.root.object("profile_options")?.object("values")
    }
}
