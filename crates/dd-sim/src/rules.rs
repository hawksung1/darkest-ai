//! Rule numbers used by the step loop (design doc sections 4-5).
//!
//! [`SimRules::fallback`] holds the documented fallbacks: numbers paraphrased
//! from darkestdungeon.wiki.gg [wiki] or chosen by us [unverified]/[design].
//! [`SimRules::with_data`] overrides them from `shared/rules.json` wherever a
//! key exists. Rules that exist only as data keys (stress from crits, kills,
//! Death's Door) are disabled when the key is absent, never guessed.

use dd_data::rules::{CritStress, Rules};

/// A chance and an amount (stress rules).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ChanceAmount {
    /// Probability.
    pub chance: f32,
    /// Amount.
    pub amount: i16,
}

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
    /// Monster crit damage multiplier [data, wiki fallback].
    pub monster_crit_mult: f32,
    /// Protection cap [wiki].
    pub prot_cap: f32,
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
    /// Chance a resolve check gives a virtue [unverified].
    pub virtue_chance: f32,
    /// Stress after a virtue [wiki].
    pub virtue_stress: i16,
    /// Stress after a heart attack [unverified].
    pub heart_attack_stress: i16,
    /// Chance a combat retreat succeeds [data key if present, else unverified].
    pub retreat_chance: f32,
    /// Retreat action enabled.
    pub allow_retreat: bool,
    /// Rounds for effects without `.duration` [unverified].
    pub default_buff_rounds: u8,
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
            monster_crit_mult: 1.5,
            prot_cap: 0.8,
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
            heart_attack_stress: 100,
            retreat_chance: 0.75,
            allow_retreat: true,
            default_buff_rounds: 3,
            max_rounds: 50,
        }
    }

    /// The fallbacks with every data-only rule disabled (no `rules.json`).
    pub fn without_data(self) -> Self {
        self
    }

    /// Overrides from `rules.json`; absent keys are pushed to `missing`.
    pub fn with_data(mut self, r: &Rules, missing: &mut Vec<&'static str>) -> Self {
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
        if let Some(v) = r.scalar("combat_retreat_chance") {
            self.retreat_chance = v as f32;
        }
        let crit = |c: &Option<CritStress>| match c {
            Some(c) => (
                pair(c.chance, c.amount),
                pair(c.companion_chance, c.companion_amount),
            ),
            None => (ChanceAmount::default(), ChanceAmount::default()),
        };
        if r.monster_crit.is_none() {
            missing.push("monster_crit");
        }
        if r.player_crit.is_none() {
            missing.push("player_crit");
        }
        self.monster_crit_stress = crit(&r.monster_crit);
        self.hero_crit_relief = crit(&r.player_crit);
        if let Some(v) = r.player_crit_multiplier_table.first().and_then(|c| c.value) {
            self.hero_crit_mult = v as f32;
        }
        if let Some(v) = r
            .monster_crit_multiplier_table
            .first()
            .and_then(|c| c.value)
        {
            self.monster_crit_mult = v as f32;
        }
        self
    }
}

impl Default for SimRules {
    fn default() -> Self {
        Self::fallback()
    }
}
