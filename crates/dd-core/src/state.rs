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
}

impl Observation {
    /// An observation with no units and nothing read beyond the phase.
    pub fn empty(phase: Phase) -> Self {
        Self {
            phase,
            heroes: Vec::new(),
            enemies: Vec::new(),
            torch: None,
        }
    }
}
