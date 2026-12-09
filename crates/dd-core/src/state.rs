//! Observation types.

/// Coarse game phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Phase {
    Town,
    Dungeon,
    Combat,
}

/// One hero or monster as seen by the advisor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    /// Internal game ID (English, language independent), never displayed text.
    pub id: String,
    /// Rank 1..=4, front to back.
    pub rank: u8,
    pub hp: i32,
    pub max_hp: i32,
    pub stress: i32,
    pub is_hero: bool,
}

/// Everything the advisor knows about the current game state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    pub phase: Phase,
    pub heroes: Vec<Unit>,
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
