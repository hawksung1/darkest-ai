//! Rule numbers used by the step loop (design doc sections 4-5).
//!
//! [`SimRules::fallback`] holds the documented fallbacks: numbers paraphrased
//! from darkestdungeon.wiki.gg [wiki] or chosen by us [unverified]/[design]
//! (sources: design doc section 12). [`SimRules::with_data`] overrides them
//! from `shared/rules.json` wherever a key exists. Rules that exist only as
//! data keys (stress from crits, kills, Death's Door) are disabled when the
//! key is absent, never guessed; the absent keys are listed in
//! `ContentReport::missing_rules`, and strict scenarios reject them unless
//! they are allow-listed (`Content::allowed_missing_rules`).

use dd_data::rules::{CritStress, Rules};

use crate::stall::StallRules;

/// A chance and an amount (stress rules).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ChanceAmount {
    /// Probability.
    pub chance: f32,
    /// Amount.
    pub amount: i16,
}

/// How a fractional damage amount becomes an integer [unverified switch: one
/// guide says the PROT reduction rounds down, nothing else confirms it; a
/// damage-histogram oracle against real logs decides].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DamageRounding {
    /// Round half away from zero (v0 behaviour).
    #[default]
    Nearest,
    /// Round down.
    Floor,
}

/// When buff, mark, riposte and guard durations count down [unverified switch].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DurationTick {
    /// At the start of the owning unit's turn, before it acts (a community
    /// report says the game does this; a 3-round self-buff then covers two
    /// of the unit's own actions, and an effect applied on the unit's own
    /// turn always survives until its next turn).
    #[default]
    TurnStart,
    /// At the end of the owning unit's turn (v0 behaviour: an effect a unit
    /// applies to itself loses one tick in the same turn).
    TurnEnd,
}

/// One light band of `rules.json` `darkness.range_table` [data]: the torch
/// levels it covers and its combat columns as fractions (the file writes
/// percent points: `player_crit_increase` 1/2/3 in the three darkest bands
/// matches the +1/+2/+3% of S19; the other columns' units are
/// [unverified]).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LightBand {
    /// Lower bound (excluded when `SimRules::light_lowest_excluded`).
    pub lower: f32,
    /// Upper bound.
    pub upper: f32,
    /// Accuracy added to monster attacks (`monster_attack_increase`).
    pub monster_acc: f32,
    /// Damage multiplier delta of monster attacks (`monster_damage_increase`).
    pub monster_dmg: f32,
    /// Crit chance added to monster attacks (`monster_crit_increase`).
    pub monster_crit: f32,
    /// Crit chance added to hero attacks (`player_crit_increase`).
    pub hero_crit: f32,
    /// Dodge added to heroes (`player_def_increase`).
    pub hero_dodge: f32,
    /// Stress-received multiplier delta of heroes (`stress_damage_increase`;
    /// applied to every stress gain [unverified]).
    pub hero_stress: f32,
}

/// Most light bands read.
pub const MAX_LIGHT_BANDS: usize = 8;

/// `darkness.range_table` value columns the sim applies.
pub const LIGHT_COLUMNS: &[&str] = &[
    "monster_attack_increase",
    "monster_damage_increase",
    "monster_crit_increase",
    "player_crit_increase",
    "player_def_increase",
    "stress_damage_increase",
];

/// `darkness.range_table` columns with no meaning inside one fight (loot,
/// scouting, surprise at the fight's start).
pub const LIGHT_OUT_OF_COMBAT: &[&str] = &[
    "loot_increase_gold",
    "loot_increase_treasure_draws",
    "player_scouting_increase",
    "monsters_surprised_increase",
    "heroes_surprised_increase",
];

/// `rules.json` scalar keys whose rule is switched off when the key is absent.
pub const DATA_RULE_KEYS: &[&str] = &[
    "consecutive_miss_reduction_acc_buff",
    "killing_blow_relief_chance",
    "killing_blow_stress_relief",
    "deaths_door_companion_stress_chance",
    "deaths_door_companion_stress_dmg",
    "deaths_door_self_stress_chance",
    "deaths_door_self_stress_dmg",
    "death_party_stress_chance",
    "death_party_stress_damage",
    "passed_turn_stress_dmg",
    "monster_crit",
    "player_crit",
];

/// Every number the simulator needs. `Copy`; edit fields to change a rule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SimRules {
    /// Initiative die size: roll is SPD + 1..=die [wiki].
    pub initiative_die: i32,
    /// Hidden accuracy added to every attack [wiki].
    pub hidden_acc_bonus: f32,
    /// Lowest hit chance [wiki].
    pub hit_floor: f32,
    /// Highest hit chance [design].
    pub hit_ceiling: f32,
    /// Accuracy added per consecutive miss after the first [data].
    pub miss_streak_bonus: f32,
    /// Hero crit damage multiplier on max damage [data, wiki fallback].
    pub hero_crit_mult: f32,
    /// Resistance gained per resolve level (stun, blight, bleed, move,
    /// debuff; not disease or death blow) [wiki W-Resolve: 0.10; the game
    /// data file that holds it is not located, so the install is not read
    /// for it; unverified against the game].
    pub resolve_resist_per_level: f32,
    /// Monster crit damage multiplier [data, wiki fallback].
    pub monster_crit_mult: f32,
    /// Protection cap [unverified: the wiki glossary only hints at 80%].
    pub prot_cap: f32,
    /// Rounding of damage after protection [unverified switch].
    pub damage_rounding: DamageRounding,
    /// Smallest damage of a damaging hit after rounding [unverified; one guide
    /// says a hit can be reduced to 0].
    pub min_damage: i16,
    /// Deathblow resistance cap [wiki].
    pub deathblow_cap: f32,
    /// Death's Door fallback penalties when a class has no DD buff data:
    /// accuracy, damage multiplier, speed, stress multiplier [wiki].
    pub dd_fallback: [f32; 4],
    /// Stress on the target of a monster crit, and on its companions [data].
    pub monster_crit_stress: (ChanceAmount, ChanceAmount),
    /// Stress relief for a hero crit, and for companions [data].
    pub hero_crit_relief: (ChanceAmount, ChanceAmount),
    /// Stress relief for a killing blow [data].
    pub kill_relief: ChanceAmount,
    /// Stress on companions when a hero enters Death's Door [data].
    pub dd_companion_stress: ChanceAmount,
    /// Stress on the hero entering Death's Door [data].
    pub dd_self_stress: ChanceAmount,
    /// Stress on the party when a hero dies [data].
    pub death_party_stress: ChanceAmount,
    /// Stress for passing a turn [data, meaning unverified].
    pub passed_turn_stress: i16,
    /// Resolve check threshold [wiki].
    pub resolve_threshold: i16,
    /// Max stress / heart attack threshold [wiki].
    pub max_stress: i16,
    /// Base chance a resolve check gives a virtue [wiki: 25%; level gaps and
    /// trinkets change it, not modelled].
    pub virtue_chance: f32,
    /// Stress after a virtue [wiki].
    pub virtue_stress: i16,
    /// Stress relief for every other hero when one turns virtuous [wiki
    /// Stress page: 6; the Virtue page says only "a small amount"].
    pub virtue_party_relief: i16,
    /// Stress of a virtuous hero that reaches `max_stress`: the virtue is
    /// lost and no heart attack happens [wiki: 0].
    pub virtue_break_stress: i16,
    /// Stress after a heart attack [unverified: one Steam comment says 150].
    pub heart_attack_stress: i16,
    /// Chance a combat retreat succeeds [data key if present, else unverified].
    pub retreat_chance: f32,
    /// Retreat action enabled.
    pub allow_retreat: bool,
    /// Using a combat item ends the hero's turn. Default `false`: the item
    /// is a separate action and the same hero acts again in the same turn
    /// (user-stated 2026-12-13, "using an item does not end the turn"; **not
    /// yet measured**, experiment in `docs/phase0-recon.md`; no written
    /// source found). `true` makes the item replace the hero's action. Each
    /// use consumes one item, so a turn cannot loop forever. Reported as
    /// approximated whenever an item is usable.
    pub item_ends_turn: bool,
    /// `clear_debuff` (medicinal herbs) removes the timed stat changes that
    /// hurt the unit, never the battle-long ones (diseases, quirks,
    /// trinkets) [unverified: no source defines what the game clears;
    /// `false` leaves every item that uses it out of the action space,
    /// reported]. See `items`.
    pub clear_debuff_timed: bool,
    /// When durations count down [unverified switch].
    pub duration_tick: DurationTick,
    /// Rounds a stat buff/debuff effect lasts when its `.duration` is absent
    /// [wiki S13: buffs and debuffs default to three rounds when no other
    /// duration is given]; `None` makes such effects unsupported (v0
    /// behaviour).
    pub default_buff_duration: Option<u8>,
    /// `.duration -1` on a buff lasts the whole battle [wiki S16: the
    /// Madman's stress debuff, written with `-1`, stays until the party next
    /// camps]; `false` makes it unsupported.
    pub negative_duration_is_battle: bool,
    /// Removal of life-linked units when the last unit of their base family
    /// dies [community S17 for the Necromancer; other bosses unverified];
    /// `false` makes fights where a link can trigger unsupported.
    pub life_link: bool,
    /// Chance of an effect without `.chance` [data convention: the 12 such
    /// effects of the base game are guards, curio buffs and a curio heal,
    /// which always apply; wiki S13 lists hero guards with a duration and
    /// no chance]; `None` makes them unsupported (v0 behaviour).
    pub absent_effect_chance: Option<f32>,
    /// Lowest and highest final virtue chance [wiki S2: 1% to 95%]
    /// (review m-1).
    pub virtue_chance_range: (f32, f32),
    /// Light bands from `darkness.range_table` [data]; empty without data.
    pub light_bands: [LightBand; MAX_LIGHT_BANDS],
    /// Used entries of `light_bands`.
    pub n_light_bands: u8,
    /// `darkness.lowest_excluded` [data]: a band is `(lower, upper]`.
    pub light_lowest_excluded: bool,
    /// `darkness.range_table` value columns the sim does not apply (for
    /// example `stress_chance_increase`), reported when the torch is known.
    pub light_unmodelled: [&'static str; 4],
    /// Stall penalty numbers from `rules.json` (`stall_*` keys) and whether
    /// the model runs; off by default, see the `stall` module [unverified].
    pub stall: StallRules,
    /// Affliction and virtue behaviour (act-outs, onset weights); off by
    /// default, see the `affliction` module [unverified].
    pub affliction: crate::affliction::AfflictionRules,
    /// Truncation after this many rounds [design].
    pub max_rounds: u16,
}

impl SimRules {
    /// Documented fallbacks (see field docs).
    pub fn fallback() -> Self {
        let zero = ChanceAmount::default();
        SimRules {
            initiative_die: 8,
            hidden_acc_bonus: 0.05,
            hit_floor: 0.05,
            hit_ceiling: 1.0,
            miss_streak_bonus: 0.0,
            hero_crit_mult: 1.5,
            resolve_resist_per_level: 0.10,
            monster_crit_mult: 1.5,
            prot_cap: 0.8,
            damage_rounding: DamageRounding::Nearest,
            min_damage: 1,
            deathblow_cap: 0.87,
            dd_fallback: [-0.10, -0.25, -5.0, 0.33],
            monster_crit_stress: (zero, zero),
            hero_crit_relief: (zero, zero),
            kill_relief: zero,
            dd_companion_stress: zero,
            dd_self_stress: zero,
            death_party_stress: zero,
            passed_turn_stress: 0,
            resolve_threshold: 100,
            max_stress: 200,
            virtue_chance: 0.25,
            virtue_stress: 45,
            virtue_party_relief: 6,
            virtue_break_stress: 0,
            heart_attack_stress: 150,
            retreat_chance: 0.75,
            allow_retreat: true,
            item_ends_turn: false,
            clear_debuff_timed: true,
            duration_tick: DurationTick::TurnStart,
            default_buff_duration: Some(3),
            negative_duration_is_battle: true,
            life_link: true,
            absent_effect_chance: Some(1.0),
            virtue_chance_range: (0.01, 0.95),
            light_bands: [LightBand::default(); MAX_LIGHT_BANDS],
            n_light_bands: 0,
            light_lowest_excluded: true,
            light_unmodelled: [""; 4],
            stall: StallRules {
                data_complete: false,
                active: false,
                stress_amount: None,
                enemy_size_threshold: 0,
                stress_threshold: 0,
                summon_threshold: 0,
                party_size_threshold: 0,
                invalidating_threshold: 0,
                extra_size_threshold: 0,
                extra_amount: 0,
                reset_threshold: 0,
                accel_increment: 0,
                accel_consecutive_increment: 0,
            },
            affliction: crate::affliction::AfflictionRules::fallback(),
            max_rounds: 50,
        }
    }

    /// The fallbacks with every data-only rule disabled (no `rules.json`):
    /// every key of [`DATA_RULE_KEYS`] goes to `missing` and every fallback
    /// number to `fallback`.
    pub fn without_data(
        self,
        missing: &mut Vec<&'static str>,
        fallback: &mut Vec<&'static str>,
    ) -> Self {
        missing.extend_from_slice(DATA_RULE_KEYS);
        fallback.extend_from_slice(&[
            "combat_retreat_chance",
            "player_crit_multiplier_table",
            "monster_crit_multiplier_table",
        ]);
        self
    }

    /// Overrides from `rules.json`. Absent keys whose rule is then off go to
    /// `missing`; absent keys replaced by a documented fallback number go to
    /// `fallback`.
    pub fn with_data(
        mut self,
        r: &Rules,
        missing: &mut Vec<&'static str>,
        fallback: &mut Vec<&'static str>,
    ) -> Self {
        let mut scalar = |k: &'static str| {
            let v = r.scalar(k);
            if v.is_none() {
                missing.push(k);
            }
            v
        };
        if let Some(v) = scalar("consecutive_miss_reduction_acc_buff") {
            self.miss_streak_bonus = v as f32;
        }
        // A pair needs both keys; one absent key disables the rule (and is
        // listed in `missing`).
        let pair = |c: Option<f64>, a: Option<f64>| match (c, a) {
            (Some(c), Some(a)) => ChanceAmount {
                chance: c as f32,
                amount: a as i16,
            },
            _ => ChanceAmount::default(),
        };
        let kc = scalar("killing_blow_relief_chance");
        let ka = scalar("killing_blow_stress_relief");
        self.kill_relief = pair(kc, ka);
        let c = scalar("deaths_door_companion_stress_chance");
        let a = scalar("deaths_door_companion_stress_dmg");
        self.dd_companion_stress = pair(c, a);
        let c = scalar("deaths_door_self_stress_chance");
        let a = scalar("deaths_door_self_stress_dmg");
        self.dd_self_stress = pair(c, a);
        let c = scalar("death_party_stress_chance");
        let a = scalar("death_party_stress_damage");
        self.death_party_stress = pair(c, a);
        if let Some(v) = scalar("passed_turn_stress_dmg") {
            self.passed_turn_stress = v as i16;
        }
        match r.scalar("combat_retreat_chance") {
            Some(v) => self.retreat_chance = v as f32,
            None => fallback.push("combat_retreat_chance"),
        }
        let crit = |c: &Option<CritStress>| match c {
            Some(c) => (
                pair(c.chance, c.amount),
                pair(c.companion_chance, c.companion_amount),
            ),
            None => (ChanceAmount::default(), ChanceAmount::default()),
        };
        // A crit-stress record with any absent field disables that part.
        let complete = |c: &Option<CritStress>| {
            c.as_ref().is_some_and(|c| {
                c.chance.is_some()
                    && c.amount.is_some()
                    && c.companion_chance.is_some()
                    && c.companion_amount.is_some()
            })
        };
        if !complete(&r.monster_crit) {
            missing.push("monster_crit");
        }
        if !complete(&r.player_crit) {
            missing.push("player_crit");
        }
        self.monster_crit_stress = crit(&r.monster_crit);
        self.hero_crit_relief = crit(&r.player_crit);
        match r.player_crit_multiplier_table.first().and_then(|c| c.value) {
            Some(v) => self.hero_crit_mult = v as f32,
            None => fallback.push("player_crit_multiplier_table"),
        }
        match r
            .monster_crit_multiplier_table
            .first()
            .and_then(|c| c.value)
        {
            Some(v) => self.monster_crit_mult = v as f32,
            None => fallback.push("monster_crit_multiplier_table"),
        }
        self.read_light(r);
        // Stall numbers are read; the model stays off until the caller turns
        // it on (`StallRules::with_model_enabled`).
        self.stall = StallRules::from_rules(r);
        self
    }

    /// Reads `darkness.range_table` (bands with both bounds; at most
    /// [`MAX_LIGHT_BANDS`]). A band without a bound or with an unknown
    /// value column leaves the table empty and is noted in
    /// `light_unmodelled`, so a scenario with a known torch is unsupported.
    fn read_light(&mut self, r: &Rules) {
        self.n_light_bands = 0;
        self.light_unmodelled = [""; 4];
        let mut unmodelled: Vec<&'static str> = Vec::new();
        let mut bands = Vec::new();
        for b in &r.darkness_range_table {
            let (Some(lo), Some(hi)) = (b.lower, b.upper) else {
                unmodelled.push("band without bounds");
                continue;
            };
            // A missing combat column is never read as 0 (review m-B,
            // CLAUDE.md rule 3): it makes the table unusable like a band
            // without bounds.
            if LIGHT_COLUMNS.iter().any(|k| !b.values.contains_key(*k)) {
                if !unmodelled.contains(&"band missing a combat column") {
                    unmodelled.push("band missing a combat column");
                }
                continue;
            }
            // Every column read here is present (checked above).
            let v = |k: &str| b.values.get(k).copied().unwrap_or(f64::NAN) as f32 / 100.0;
            for k in b.values.keys() {
                if LIGHT_COLUMNS.contains(&k.as_str()) || LIGHT_OUT_OF_COMBAT.contains(&k.as_str())
                {
                    continue;
                }
                let name: &'static str = match k.as_str() {
                    "stress_chance_increase" => "stress_chance_increase not modelled",
                    _ => "unknown column",
                };
                if !unmodelled.contains(&name) {
                    unmodelled.push(name);
                }
            }
            bands.push(LightBand {
                lower: lo as f32,
                upper: hi as f32,
                monster_acc: v("monster_attack_increase"),
                monster_dmg: v("monster_damage_increase"),
                monster_crit: v("monster_crit_increase"),
                hero_crit: v("player_crit_increase"),
                hero_dodge: v("player_def_increase"),
                hero_stress: v("stress_damage_increase"),
            });
        }
        if bands.len() > MAX_LIGHT_BANDS {
            unmodelled.push("more than 8 bands");
            bands.clear();
        }
        if unmodelled.contains(&"band without bounds")
            || unmodelled.contains(&"unknown column")
            || unmodelled.contains(&"band missing a combat column")
        {
            bands.clear();
        }
        self.light_bands[..bands.len()].copy_from_slice(&bands);
        self.n_light_bands = bands.len() as u8;
        self.light_lowest_excluded = r.darkness_lowest_excluded.unwrap_or(true);
        if r.darkness_lowest_excluded.is_none() && !bands.is_empty() {
            unmodelled.push("lowest_excluded absent: read as true");
        }
        for (i, u) in unmodelled.into_iter().take(4).enumerate() {
            self.light_unmodelled[i] = u;
        }
    }

    /// The light band of a torch level (0-100), if the table has one.
    pub fn light_band(&self, torch: u8) -> Option<&LightBand> {
        let t = f32::from(torch);
        self.light_bands[..self.n_light_bands as usize]
            .iter()
            .find(|b| {
                if self.light_lowest_excluded {
                    t > b.lower && t <= b.upper
                } else {
                    t >= b.lower && t < b.upper
                }
            })
    }
}

impl Default for SimRules {
    fn default() -> Self {
        Self::fallback()
    }
}

/// Resolve level (0-6) of a hero from its `resolveXp`, by the wiki's total
/// XP table [wiki W-Resolve: Radiant 2/7/13/21/29/40, Darkest and Stygian
/// 2/8/14/24/36/48 for levels 1-6; whether the save stores the same total
/// is unverified]. `game_mode` is the profile's `game_mode` word; `None`
/// for an unknown mode (no guess), a negative XP, or an unreadable value.
pub fn resolve_level_from_xp(xp: Option<i32>, game_mode: Option<&str>) -> Option<u8> {
    const RADIANT: [i32; 6] = [2, 7, 13, 21, 29, 40];
    const DARKEST: [i32; 6] = [2, 8, 14, 24, 36, 48];
    let table = match game_mode? {
        "radiant" => &RADIANT,
        // Bloodmoon is read like Stygian [unverified].
        "darkest" | "new_game_plus" | "bloodmoon" => &DARKEST,
        _ => return None,
    };
    let xp = xp?;
    if xp < 0 {
        return None;
    }
    Some(table.iter().filter(|&&t| xp >= t).count() as u8)
}

#[cfg(test)]
mod resolve_tests {
    use super::resolve_level_from_xp as lvl;

    #[test]
    fn levels_follow_the_table_and_unknowns_stay_none() {
        assert_eq!(lvl(Some(0), Some("darkest")), Some(0));
        assert_eq!(lvl(Some(7), Some("darkest")), Some(1));
        assert_eq!(lvl(Some(7), Some("radiant")), Some(2));
        assert_eq!(lvl(Some(48), Some("bloodmoon")), Some(6));
        assert_eq!(lvl(Some(500), Some("new_game_plus")), Some(6));
        assert_eq!(lvl(Some(5), None), None);
        assert_eq!(lvl(Some(5), Some("mystery")), None);
        assert_eq!(lvl(None, Some("darkest")), None);
        assert_eq!(lvl(Some(-1), Some("darkest")), None);
    }
}
