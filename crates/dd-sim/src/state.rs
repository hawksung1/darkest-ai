//! The per-env battle state (design doc section 2): fixed-size, `Copy`.

use crate::affliction::AfflictionState;
use crate::content::{Resist, StatKind};
use crate::items::{ItemStack, MAX_ITEM_SLOTS};
use crate::rng::Streams;
use crate::stall::StallState;

/// Unit slots: 0-3 heroes, 4-7 monsters.
pub const SLOTS: usize = 8;
/// Units per side.
pub const SIDE: usize = 4;
/// DoT stacks kept per kind and unit.
pub const MAX_DOTS: usize = 4;
/// Buffs kept per unit (diseases add up to 4 lasting ones).
pub const MAX_BUFFS: usize = 12;
/// Initiative queue capacity.
pub const MAX_QUEUE: usize = 16;
/// "No slot" marker.
pub const NO_SLOT: u8 = u8::MAX;
/// Torch level unknown (the scenario gave none).
pub const TORCH_UNKNOWN: u8 = u8::MAX;
/// Highest torch level [unverified: community guides (S19, S20) describe a
/// 0-100 meter; the data's `darkness.range_table` top band is open-ended].
pub const TORCH_MAX: u8 = 100;

/// Unit flags.
pub mod flag {
    /// Slot holds a unit.
    pub const OCCUPIED: u16 = 1 << 0;
    /// Unit is a hero.
    pub const HERO: u16 = 1 << 1;
    /// Unit is a corpse.
    pub const CORPSE: u16 = 1 << 2;
    /// Unit is stunned.
    pub const STUNNED: u16 = 1 << 3;
    /// Hero is at Death's Door.
    pub const DEATHS_DOOR: u16 = 1 << 4;
    /// Death's Door recovery debuffs active.
    pub const DD_RECOVERY: u16 = 1 << 5;
    /// Heart-attack recovery debuffs active.
    pub const HA_RECOVERY: u16 = 1 << 6;
    /// Hero is afflicted.
    pub const AFFLICTED: u16 = 1 << 7;
    /// Hero is virtuous.
    pub const VIRTUOUS: u16 = 1 << 8;
    /// Unit appeared during the current round (no turn until the next one).
    pub const SPAWNED: u16 = 1 << 9;
}

/// How the battle ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Outcome {
    /// Still running.
    #[default]
    Ongoing,
    /// All non-corpse monsters gone.
    Victory,
    /// All heroes dead.
    Defeat,
    /// The party retreated.
    Retreat,
    /// Round cap reached (not terminal for value bootstrapping).
    Truncated,
}

impl Outcome {
    /// True when the episode is over (including truncation).
    pub fn is_over(self) -> bool {
        self != Outcome::Ongoing
    }
}

/// A damage-over-time stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Dot {
    /// Damage per turn.
    pub amount: i16,
    /// Turns left.
    pub rounds: u8,
}

/// An active buff.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BuffInst {
    /// Stat.
    pub stat: StatKind,
    /// Change.
    pub amount: f32,
    /// Turns left; 255 = whole battle.
    pub rounds: u8,
    /// Active only while the unit's stress is above this (`i16::MIN` =
    /// always; `rule_type stress_above`).
    pub stress_above: i16,
}

/// Permanent rounds marker for buffs.
pub const PERMANENT: u8 = u8::MAX;

/// Base stats of a unit, baked at spawn.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Stats {
    /// Accuracy modifier (weapon for heroes, 0 for monsters).
    pub acc: f32,
    /// Crit modifier.
    pub crit: f32,
    /// Dodge.
    pub dodge: f32,
    /// Protection.
    pub prot: f32,
    /// Speed.
    pub spd: i16,
    /// Weapon damage range (heroes).
    pub dmg: (i16, i16),
    /// Resistances.
    pub resist: Resist,
    /// Deathblow resistance (heroes).
    pub deathblow: f32,
}

/// Everything about one battle. `Copy`: rollouts clone it with a memcpy.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BattleState {
    /// Class index (hero or monster table by side).
    pub class: [u16; SLOTS],
    /// HP.
    pub hp: [i16; SLOTS],
    /// Max HP.
    pub max_hp: [i16; SLOTS],
    /// Stress (heroes).
    pub stress: [i16; SLOTS],
    /// [`flag`] bits.
    pub flags: [u16; SLOTS],
    /// Ranks occupied.
    pub size: [u8; SLOTS],
    /// Base stats.
    pub stats: [Stats; SLOTS],
    /// Mark turns left.
    pub mark: [u8; SLOTS],
    /// Slot guarding this unit, or [`NO_SLOT`].
    pub guard_by: [u8; SLOTS],
    /// Guard turns left (on the guarded unit).
    pub guard_rounds: [u8; SLOTS],
    /// Riposte turns left.
    pub riposte: [u8; SLOTS],
    /// Consecutive misses.
    pub miss_streak: [u8; SLOTS],
    /// Bleed stacks.
    pub bleed: [[Dot; MAX_DOTS]; SLOTS],
    /// Blight stacks.
    pub blight: [[Dot; MAX_DOTS]; SLOTS],
    /// Horror (stress over time) stacks.
    pub horror: [[Dot; MAX_DOTS]; SLOTS],
    /// Buffs (`None` = empty).
    pub buffs: [[Option<BuffInst>; MAX_BUFFS]; SLOTS],
    /// Round starts left before the unit is removed (`life_time`, corpses);
    /// 0 = no limit.
    pub life_rounds: [u8; SLOTS],
    /// Diseases a hero caught in this fight (bit = `Content::diseases`
    /// index); a disease is never caught twice.
    pub diseases: [u64; SLOTS],
    /// Buffs that found the unit's 12 buff slots full of battle-long buffs
    /// and were dropped (review m-5: counted, never silent).
    pub buffs_dropped: u16,
    /// Selected skills: hero loadout or monster skill list index (u16::MAX empty).
    pub skills: [[u16; 8]; SLOTS],
    /// Uses this battle per skill entry.
    pub uses: [[u8; 8]; SLOTS],
    /// Round from which each skill entry is usable again (monster cooldowns).
    pub ready_round: [[u16; 8]; SLOTS],
    /// Lineup per side: slots front to back.
    pub line: [[u8; SIDE]; 2],
    /// Units per side.
    pub line_len: [u8; 2],
    /// Current round (1-based once started).
    pub round: u16,
    /// Initiative queue of slots.
    pub queue: [u8; MAX_QUEUE],
    /// Entries in the queue.
    pub queue_len: u8,
    /// Next queue entry.
    pub queue_pos: u8,
    /// Hero slot awaiting a decision, or [`NO_SLOT`].
    pub actor: u8,
    /// Result so far.
    pub outcome: Outcome,
    /// Retreat attempts so far.
    pub retreat_attempts: u8,
    /// This fight allows the retreat action (scenario flag).
    pub retreat_allowed: bool,
    /// Round cap.
    pub max_rounds: u16,
    /// Torch level 0-100, or [`TORCH_UNKNOWN`]. Skills change it; a known
    /// level applies the light-band modifiers of `rules.json`
    /// `darkness.range_table` (design 5.1).
    pub torch: u8,
    /// Combat inventory (modelled items only, `items` module). Slot `i` is
    /// the game's inventory grid slot `i`; the action is per item kind
    /// (`ITEM_BASE + kind`), not per slot.
    pub items: [ItemStack; MAX_ITEM_SLOTS],
    /// Surprise of the fight (`surprise::Surprise::code`): 0 none, 1 party,
    /// 2 monsters. Set before the first round by `surprise::apply`.
    pub surprise: u8,
    /// Stall penalty bookkeeping (`stall`, off unless the rules enable it).
    pub stall: StallState,
    /// Affliction and virtue bookkeeping (`affliction`, idle unless the
    /// rules enable it).
    pub affliction: AfflictionState,
    /// Random streams.
    pub rng: Streams,
}

impl BattleState {
    /// Side of a slot: 0 heroes, 1 monsters.
    #[inline]
    pub fn side_of(slot: usize) -> usize {
        slot / SIDE
    }

    /// True if the slot holds a unit.
    #[inline]
    pub fn occupied(&self, slot: usize) -> bool {
        self.flags[slot] & flag::OCCUPIED != 0
    }

    /// True if the slot holds a living, non-corpse unit.
    #[inline]
    pub fn active(&self, slot: usize) -> bool {
        self.flags[slot] & (flag::OCCUPIED | flag::CORPSE) == flag::OCCUPIED
    }

    /// True if a flag is set.
    #[inline]
    pub fn has(&self, slot: usize, f: u16) -> bool {
        self.flags[slot] & f != 0
    }

    /// Rank (1-4) of the front rank of a unit, or 0 if absent.
    pub fn rank_of(&self, slot: usize) -> u8 {
        let side = Self::side_of(slot);
        let mut rank = 1u8;
        for &s in &self.line[side][..self.line_len[side] as usize] {
            if s as usize == slot {
                return rank;
            }
            rank += self.size[s as usize];
        }
        0
    }

    /// Bit mask of ranks (bit 0 = rank 1) a unit occupies.
    pub fn rank_mask_of(&self, slot: usize) -> u8 {
        let r = self.rank_of(slot);
        if r == 0 {
            return 0;
        }
        let m = if self.size[slot] == 2 { 0b11 } else { 0b1 };
        (m << (r - 1)) & 0x0f
    }

    /// Slot occupying `rank` (1-4) on `side`, or [`NO_SLOT`].
    pub fn at_rank(&self, side: usize, rank: u8) -> u8 {
        let mut r = 1u8;
        for &s in &self.line[side][..self.line_len[side] as usize] {
            let sz = self.size[s as usize];
            if rank >= r && rank < r + sz {
                return s;
            }
            r += sz;
        }
        NO_SLOT
    }

    /// Ranks used on a side.
    pub fn ranks_used(&self, side: usize) -> u8 {
        self.line[side][..self.line_len[side] as usize]
            .iter()
            .map(|&s| self.size[s as usize])
            .sum()
    }

    /// Bit mask of occupied ranks on a side.
    pub fn occupied_ranks(&self, side: usize) -> u8 {
        (1u8 << self.ranks_used(side).min(4)) - 1
    }

    /// Index in the lineup, or `None`.
    pub fn line_pos(&self, slot: usize) -> Option<usize> {
        let side = Self::side_of(slot);
        self.line[side][..self.line_len[side] as usize]
            .iter()
            .position(|&s| s as usize == slot)
    }

    /// Sum of active buff amounts for a stat.
    #[inline]
    pub fn buff_sum(&self, slot: usize, stat: StatKind) -> f32 {
        let mut sum = 0.0;
        for b in self.buffs[slot].iter().flatten() {
            if b.stat == stat && self.stress[slot] > b.stress_above {
                sum += b.amount;
            }
        }
        sum
    }

    /// Count of active (non-corpse) units on a side.
    pub fn active_count(&self, side: usize) -> usize {
        (side * SIDE..side * SIDE + SIDE)
            .filter(|&s| self.active(s))
            .count()
    }
}
