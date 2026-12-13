//! Stall penalty (ledger row "Stall penalty", rules-coverage backlog item 16).
//!
//! `shared/rules.json` has ten `stall_*` numbers and hero skills carry
//! `.is_stall_invalidating`, monsters `does_count_towards_stall_penalty`
//! [data]. **No public source read for this work describes what they mean**
//! (the wiki Expeditions and Surprise pages say nothing about a stall
//! penalty), so everything below the key names is our reading [unverified]
//! and the model is **off by default** ([`StallRules::active`] is false and
//! only [`StallRules::with_model_enabled`] turns it on; a fight without it
//! behaves exactly as before).
//!
//! The reading [unverified, design]:
//! - From round 2 on, each round start adds to a stall counter. The step is 1
//!   plus `stall_extra_round_size_amount` when the total size of the living
//!   stall-counting monsters is at most `stall_extra_round_size_threshold`
//!   (few enemies left), plus `stall_round_accelerated_only_increment` when
//!   every living monster counts towards the penalty, plus
//!   `stall_round_accelerated_only_consecutive_increment` when that also held
//!   at the previous round start.
//! - The counter only runs while the counting monsters' total size is at most
//!   `stall_enemy_size_threshold` (a fight against a big enemy is not a
//!   stall).
//! - If heroes used at least `stall_number_of_invalidating_skills_threshold`
//!   `is_stall_invalidating` skills in the previous round, the counter is set
//!   to 0 instead.
//! - Reaching `stall_round_stress_effect_threshold` fires a **stress** effect
//!   and `stall_round_summon_effect_threshold` a **summon** effect; reaching
//!   `stall_round_reset_threshold` fires them as due and then resets the
//!   counter to 0.
//! - `stall_party_size_threshold` is read but not applied (direction unknown).
//! - The data has **no amount** for the stress effect and no monster for the
//!   summon: the stress effect is applied to every living hero only when
//!   [`StallRules::stress_amount`] is set by the caller (our configuration, not
//!   data); otherwise it is counted in [`StallState::stress_events`] and
//!   nothing happens. The summon is only counted
//!   ([`StallState::summon_events`]).
//!
//! Nothing here draws random numbers.

use dd_data::rules::Rules;

/// `rules.json` keys the stall model reads, all required (a missing or
/// non-integer key makes the model unavailable, never defaulted).
pub const STALL_KEYS: &[&str] = &[
    "stall_enemy_size_threshold",
    "stall_round_stress_effect_threshold",
    "stall_round_summon_effect_threshold",
    "stall_party_size_threshold",
    "stall_number_of_invalidating_skills_threshold",
    "stall_extra_round_size_threshold",
    "stall_extra_round_size_amount",
    "stall_round_reset_threshold",
    "stall_round_accelerated_only_increment",
    "stall_round_accelerated_only_consecutive_increment",
];

/// Numbers of the stall model (`Copy`, lives in `SimRules`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StallRules {
    /// Every key of [`STALL_KEYS`] was read as a small integer.
    pub data_complete: bool,
    /// The model runs (off by default; needs `data_complete`).
    pub active: bool,
    /// Stress added to every living hero when the stress effect fires; `None`
    /// = only counted (no amount in the data).
    pub stress_amount: Option<i16>,
    /// `stall_enemy_size_threshold`.
    pub enemy_size_threshold: u8,
    /// `stall_round_stress_effect_threshold`.
    pub stress_threshold: u8,
    /// `stall_round_summon_effect_threshold`.
    pub summon_threshold: u8,
    /// `stall_party_size_threshold` (read, not applied).
    pub party_size_threshold: u8,
    /// `stall_number_of_invalidating_skills_threshold`.
    pub invalidating_threshold: u8,
    /// `stall_extra_round_size_threshold`.
    pub extra_size_threshold: u8,
    /// `stall_extra_round_size_amount`.
    pub extra_amount: u8,
    /// `stall_round_reset_threshold`.
    pub reset_threshold: u8,
    /// `stall_round_accelerated_only_increment`.
    pub accel_increment: u8,
    /// `stall_round_accelerated_only_consecutive_increment`.
    pub accel_consecutive_increment: u8,
}

fn small_int(r: &Rules, k: &str) -> Option<u8> {
    let v = r.scalar(k)?;
    ((0.0..=255.0).contains(&v) && v.fract() == 0.0).then_some(v as u8)
}

impl StallRules {
    /// Keys of [`STALL_KEYS`] that are absent or not small non-negative integers.
    pub fn missing_keys(r: &Rules) -> Vec<&'static str> {
        STALL_KEYS
            .iter()
            .copied()
            .filter(|k| small_int(r, k).is_none())
            .collect()
    }

    /// Reads the keys. The result is inactive; `data_complete` says whether
    /// every key was usable (if not, all numbers stay 0 and the model cannot
    /// be enabled).
    pub fn from_rules(r: &Rules) -> Self {
        if !Self::missing_keys(r).is_empty() {
            return Self::default();
        }
        let g = |k: &str| small_int(r, k).unwrap_or(0);
        StallRules {
            data_complete: true,
            active: false,
            stress_amount: None,
            enemy_size_threshold: g("stall_enemy_size_threshold"),
            stress_threshold: g("stall_round_stress_effect_threshold"),
            summon_threshold: g("stall_round_summon_effect_threshold"),
            party_size_threshold: g("stall_party_size_threshold"),
            invalidating_threshold: g("stall_number_of_invalidating_skills_threshold"),
            extra_size_threshold: g("stall_extra_round_size_threshold"),
            extra_amount: g("stall_extra_round_size_amount"),
            reset_threshold: g("stall_round_reset_threshold"),
            accel_increment: g("stall_round_accelerated_only_increment"),
            accel_consecutive_increment: g("stall_round_accelerated_only_consecutive_increment"),
        }
    }

    /// Turns the model on. `None` when the data is incomplete (the model is
    /// never run on guessed numbers).
    pub fn with_model_enabled(mut self, stress_amount: Option<i16>) -> Option<Self> {
        if !self.data_complete {
            return None;
        }
        self.active = true;
        self.stress_amount = stress_amount;
        Some(self)
    }
}

/// Stall bookkeeping of one battle (`Copy`, part of `BattleState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StallState {
    /// Current counter.
    pub counter: u8,
    /// Stall-invalidating hero skills used since the last round start.
    pub invalidating_used: u8,
    /// Every living monster counted towards the penalty at the last round
    /// start.
    pub last_accelerated: bool,
    /// Times the stress effect fired.
    pub stress_events: u8,
    /// Times the summon effect fired (counted only; no summon is made).
    pub summon_events: u8,
}

/// What a round start's update fired.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StallEffects {
    /// The stress effect is due.
    pub stress: bool,
    /// The summon effect is due.
    pub summon: bool,
}

/// Updates the counter at a round start (round 2 or later) and reports the
/// effects due. `counting_size` is the total size of the living monsters
/// that count towards the penalty, `all_count` is true when every living
/// monster counts (and at least one lives). Consumes `invalidating_used`.
pub fn on_round_start(
    rules: &StallRules,
    st: &mut StallState,
    counting_size: u8,
    all_count: bool,
) -> StallEffects {
    let invalidated = st.invalidating_used >= rules.invalidating_threshold.max(1);
    st.invalidating_used = 0;
    let accelerated_before = st.last_accelerated;
    st.last_accelerated = all_count;
    if invalidated {
        st.counter = 0;
        return StallEffects::default();
    }
    if counting_size > rules.enemy_size_threshold {
        return StallEffects::default();
    }
    let mut step = 1u16;
    if counting_size <= rules.extra_size_threshold {
        step += u16::from(rules.extra_amount);
    }
    if all_count {
        step += u16::from(rules.accel_increment);
        if accelerated_before {
            step += u16::from(rules.accel_consecutive_increment);
        }
    }
    st.counter = (u16::from(st.counter) + step).min(255) as u8;
    let mut fx = StallEffects::default();
    if rules.stress_threshold > 0 && st.counter >= rules.stress_threshold {
        fx.stress = true;
        st.stress_events = st.stress_events.saturating_add(1);
    }
    if rules.summon_threshold > 0 && st.counter >= rules.summon_threshold {
        fx.summon = true;
        st.summon_events = st.summon_events.saturating_add(1);
    }
    if rules.reset_threshold > 0 && st.counter >= rules.reset_threshold {
        st.counter = 0;
    }
    fx
}

#[cfg(test)]
mod tests {
    use super::*;
    use dd_data::Diagnostics;

    /// Invented numbers (not the game's).
    pub(crate) const RULES: &str = r#"{
      "stall_enemy_size_threshold": 3, "stall_round_stress_effect_threshold": 3,
      "stall_round_summon_effect_threshold": 5, "stall_party_size_threshold": 2,
      "stall_number_of_invalidating_skills_threshold": 1,
      "stall_extra_round_size_threshold": 1, "stall_extra_round_size_amount": 1,
      "stall_round_reset_threshold": 6,
      "stall_round_accelerated_only_increment": 0,
      "stall_round_accelerated_only_consecutive_increment": 1
    }"#;

    fn rules(text: &str) -> Rules {
        let mut d = Diagnostics::new();
        dd_data::rules::parse_rules(text, &mut d).unwrap()
    }

    fn active() -> StallRules {
        StallRules::from_rules(&rules(RULES))
            .with_model_enabled(Some(4))
            .unwrap()
    }

    #[test]
    fn needs_every_key_and_never_defaults() {
        assert!(StallRules::missing_keys(&rules(RULES)).is_empty());
        let no_reset = RULES.replace("\"stall_round_reset_threshold\": 6,", "");
        let r = rules(&no_reset);
        assert_eq!(
            StallRules::missing_keys(&r),
            ["stall_round_reset_threshold"]
        );
        let sr = StallRules::from_rules(&r);
        assert!(!sr.data_complete);
        assert_eq!(sr.with_model_enabled(None), None);
        // A fractional value is not a small integer either.
        let frac = RULES.replace(
            "\"stall_round_reset_threshold\": 6",
            "\"stall_round_reset_threshold\": 6.5",
        );
        assert_eq!(
            StallRules::missing_keys(&rules(&frac)),
            ["stall_round_reset_threshold"]
        );
        assert!(
            !StallRules::from_rules(&rules(RULES)).active,
            "off by default"
        );
    }

    #[test]
    fn counter_runs_fires_effects_and_resets() {
        let r = active();
        let mut st = StallState::default();
        // A big enemy (size 4 > threshold 3) never stalls.
        for _ in 0..10 {
            assert_eq!(
                on_round_start(&r, &mut st, 4, false),
                StallEffects::default()
            );
        }
        assert_eq!(st.counter, 0);
        // Size 2, not all counting: +1 per round; stress at 3.
        let fx: Vec<_> = (0..3)
            .map(|_| on_round_start(&r, &mut st, 2, false))
            .collect();
        assert_eq!(
            fx.iter().map(|f| f.stress).collect::<Vec<_>>(),
            [false, false, true]
        );
        assert_eq!(st.counter, 3);
        assert_eq!(st.stress_events, 1);
        // Round 4 and 5: counter 4, 5; the summon is due at 5; stress stays due.
        let f4 = on_round_start(&r, &mut st, 2, false);
        let f5 = on_round_start(&r, &mut st, 2, false);
        assert!(f4.stress && !f4.summon);
        assert!(f5.stress && f5.summon);
        assert_eq!(st.summon_events, 1);
        // Reset threshold 6: fires, then the counter is 0.
        let f6 = on_round_start(&r, &mut st, 2, false);
        assert!(f6.stress && f6.summon);
        assert_eq!(st.counter, 0);
    }

    #[test]
    fn small_enemy_total_and_consecutive_all_counting_accelerate() {
        let r = active();
        let mut st = StallState::default();
        // Size 1 <= extra threshold 1: step 2.
        on_round_start(&r, &mut st, 1, false);
        assert_eq!(st.counter, 2);
        // All counting twice in a row: first +0 (accel 0), second +1 (consecutive).
        let mut st = StallState::default();
        on_round_start(&r, &mut st, 2, true);
        assert_eq!(st.counter, 1);
        on_round_start(&r, &mut st, 2, true);
        assert_eq!(st.counter, 3, "1 + (1 + 0 + consecutive 1)");
    }

    #[test]
    fn invalidating_skills_reset_the_counter() {
        let r = active();
        let mut st = StallState::default();
        on_round_start(&r, &mut st, 2, false);
        on_round_start(&r, &mut st, 2, false);
        assert_eq!(st.counter, 2);
        st.invalidating_used = 1;
        assert_eq!(
            on_round_start(&r, &mut st, 2, false),
            StallEffects::default()
        );
        assert_eq!(st.counter, 0);
        assert_eq!(st.invalidating_used, 0, "consumed");
    }
}
