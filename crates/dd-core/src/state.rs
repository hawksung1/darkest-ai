//! Observation types.

/// Coarse game phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Phase {
    /// The player is in town.
    Town,
    /// The player is exploring a dungeon outside combat.
    Dungeon,
    /// The player is in combat.
    Combat,
}

/// Which screen of the game is up, at the planner's coarse grain
/// (`docs/design/planner.md` 3.3 and 7.1). A separate axis from [`Phase`]:
/// `Phase` says what the save/sim thinks the player is doing, `Screen` says
/// what the screen reader recognised, and the router dispatches on it.
/// Anything the reader cannot place is [`Screen::Other`]; "not read at all"
/// is `None` in [`Observation::screen`], never `Other` (CLAUDE.md rule 3).
///
/// Names are the stable lowercase snake-case spellings of [`Screen::name`]
/// (language independent, used in logs and settings).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Screen {
    /// The hamlet and its building and hero screens.
    Town,
    /// Embark preparation: quest, party, equipment, provisioning.
    Prep,
    /// Dungeon map, hallway, room or doorway outside combat.
    DungeonExplore,
    /// A fight.
    Combat,
    /// The camp screen (and the make-camp prompt).
    Camp,
    /// A modal popup covering another screen.
    Popup,
    /// Recognised as none of the above (menu, loading, unknown).
    Other,
}

impl Screen {
    /// Every screen, for exhaustive tests.
    pub const ALL: &'static [Screen] = &[
        Screen::Town,
        Screen::Prep,
        Screen::DungeonExplore,
        Screen::Combat,
        Screen::Camp,
        Screen::Popup,
        Screen::Other,
    ];

    /// The canonical spelling.
    pub fn name(self) -> &'static str {
        match self {
            Screen::Town => "town",
            Screen::Prep => "prep",
            Screen::DungeonExplore => "dungeon_explore",
            Screen::Combat => "combat",
            Screen::Camp => "camp",
            Screen::Popup => "popup",
            Screen::Other => "other",
        }
    }

    /// Exact, canonical match only (no case folding, no trimming).
    pub fn parse(s: &str) -> Option<Screen> {
        Screen::ALL.iter().copied().find(|k| k.name() == s)
    }
}

/// One hero or monster as seen by the advisor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    /// Internal game ID (English, language independent), never displayed text.
    pub id: String,
    /// Rank 1..=4, front to back.
    pub rank: u8,
    /// Current hit points.
    pub hp: i32,
    /// Maximum hit points.
    pub max_hp: i32,
    /// Current stress.
    pub stress: i32,
    /// Whether this unit is a hero rather than a monster.
    pub is_hero: bool,
}

/// Everything the advisor knows about the current game state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    /// The coarse phase in which the game was observed.
    pub phase: Phase,
    /// Heroes present in the observation.
    pub heroes: Vec<Unit>,
    /// Enemies present in the observation.
    pub enemies: Vec<Unit>,
    /// Torch level, `None` when it could not be read.
    pub torch: Option<i32>,
    /// The recognised screen, `None` when the screen reader has not (or
    /// could not) read it. Never filled with a guess.
    pub screen: Option<Screen>,
}

impl Observation {
    /// An observation with no units and nothing read beyond the phase.
    pub fn empty(phase: Phase) -> Self {
        Self {
            phase,
            heroes: Vec::new(),
            enemies: Vec::new(),
            torch: None,
            screen: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_names_round_trip_and_are_canonical_only() {
        for s in Screen::ALL {
            assert_eq!(Screen::parse(s.name()), Some(*s));
            assert_eq!(Screen::parse(&s.name().to_uppercase()), None);
            assert_eq!(Screen::parse(&format!(" {}", s.name())), None);
        }
        // The seven screens of the plan, no duplicates.
        let names: Vec<_> = Screen::ALL.iter().map(|s| s.name()).collect();
        assert_eq!(
            names,
            [
                "town",
                "prep",
                "dungeon_explore",
                "combat",
                "camp",
                "popup",
                "other"
            ]
        );
        assert_eq!(Screen::parse("hamlet"), None);
    }

    #[test]
    fn an_empty_observation_has_read_nothing() {
        let o = Observation::empty(Phase::Town);
        assert_eq!(o.screen, None);
        assert_eq!(o.torch, None);
    }
}
