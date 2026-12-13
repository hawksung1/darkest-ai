//! Heuristic combat Brain: teacher for imitation learning and the no-ML
//! fallback. Every number below is a hand-set weight [design], not a game fact.

use dd_sim::action::SimAction;
#[cfg(test)]
use dd_sim::action::{PASS, RETREAT};
use dd_sim::content::{Content, NONE16};
use dd_sim::sim::{shift, skill_target_mask};
use dd_sim::state::{BattleState, NO_SLOT, SIDE, SLOTS, flag};
use dd_sim::{NUM_ACTIONS, mask};

use crate::brain::{Brain, Decision};
use crate::features::{ActionInfo, action_info, acts_later};

/// Rule Brain weights. Defaults are hand-set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RuleBrain {
    /// Softmax temperature turning scores into probabilities.
    pub temperature: f32,
    /// Weight of kill chance x target threat.
    pub w_kill: f32,
    /// Weight of expected damage fraction x target threat.
    pub w_damage: f32,
    /// Weight of stun chance x target threat.
    pub w_stun: f32,
    /// Weight of marking an unmarked target.
    pub w_mark: f32,
    /// Weight of damage over time applied.
    pub w_dot: f32,
    /// Weight of healing x urgency.
    pub w_heal: f32,
    /// Weight of stress healing x party stress.
    pub w_stress: f32,
    /// Weight of the light-band gain of an item use (torch).
    pub w_light: f32,
}

impl Default for RuleBrain {
    fn default() -> Self {
        RuleBrain {
            temperature: 0.25,
            w_kill: 2.0,
            w_damage: 1.0,
            w_stun: 1.5,
            w_mark: 0.5,
            w_dot: 0.8,
            w_heal: 3.0,
            w_stress: 2.0,
            w_light: 6.0,
        }
    }
}

/// HP fraction of a slot (0 when empty).
fn hp_frac(s: &BattleState, slot: usize) -> f32 {
    if !s.occupied(slot) {
        return 0.0;
    }
    f32::from(s.hp[slot].max(0)) / f32::from(s.max_hp[slot].max(1))
}

/// How dangerous a unit is: corpses barely, monsters by their best average
/// skill damage, plus a bonus if they still act this round.
pub fn threat(c: &Content, s: &BattleState, slot: usize) -> f32 {
    if !s.occupied(slot) {
        return 0.0;
    }
    if s.has(slot, flag::CORPSE) {
        return 0.2;
    }
    let mut best = 0.0f32;
    if !s.has(slot, flag::HERO) && (s.class[slot] as usize) < c.monsters.len() {
        let def = &c.monsters[s.class[slot] as usize];
        for &sk in &def.skills[..def.n_skills as usize] {
            if sk == NONE16 {
                continue;
            }
            if let Some((lo, hi)) = c.skills[sk as usize].dmg {
                best = best.max((f32::from(lo) + f32::from(hi)) / 2.0);
            }
        }
    }
    let later = if acts_later(s, slot) { 0.5 } else { 0.0 };
    1.0 + best / 8.0 + later
}

/// Heuristic state value in [-1, 1]: party HP fraction minus enemy HP fraction.
pub fn heuristic_value(s: &BattleState) -> f32 {
    let (mut h, mut hm, mut e, mut em) = (0.0, 0.0, 0.0, 0.0);
    for slot in 0..SLOTS {
        if !s.active(slot) {
            if slot < SIDE {
                hm += f32::from(s.max_hp[slot].max(0));
            }
            continue;
        }
        let (hp, max) = (f32::from(s.hp[slot].max(0)), f32::from(s.max_hp[slot]));
        if slot < SIDE {
            h += hp;
            hm += max;
        } else {
            e += hp;
            em += max;
        }
    }
    let hf = if hm > 0.0 { h / hm } else { 0.0 };
    let ef = if em > 0.0 { e / em } else { 0.0 };
    (hf - ef).clamp(-1.0, 1.0)
}

/// Usable skill entries of the actor after moving it `delta` lineup steps.
fn usable_after_move(c: &Content, s: &BattleState, delta: i32) -> u32 {
    let actor = s.actor as usize;
    let mut t = *s;
    shift(&mut t, actor, delta);
    (0..4)
        .filter(|&e| skill_target_mask(c, &t, actor, e) != 0)
        .count() as u32
}

impl RuleBrain {
    /// Score of one legal action (higher is better).
    pub fn score(&self, c: &Content, s: &BattleState, a: u8, info: &ActionInfo) -> f32 {
        let actor = s.actor as usize;
        match SimAction::decode(a) {
            Some(SimAction::Skill { .. }) => self.skill_score(c, s, info),
            Some(SimAction::Move { rank }) => {
                let now = usable_after_move(c, s, 0);
                let delta = i32::from(rank) - i32::from(s.rank_of(actor));
                let after = usable_after_move(c, s, delta);
                if now == 0 && after > 0 {
                    0.5 + 0.1 * after as f32
                } else {
                    -0.3 - 0.05 * delta.unsigned_abs() as f32
                }
            }
            Some(SimAction::UseItem { .. }) => {
                // Worth using when the modelled gain is positive (torch: the
                // light bands improve; supply: cures and buffs on the target
                // hero), below a good attack, above a pass. A use without
                // gain is worse than passing.
                if info.item_gain > 0.0 {
                    (self.w_light * info.item_gain).min(0.6) - 0.1
                } else {
                    -0.6
                }
            }
            Some(SimAction::Pass) => -0.5 - f32::from(s.stress[actor].max(0)) / 200.0,
            Some(SimAction::Retreat) => {
                let heroes = s.active_count(0);
                let alone_and_low =
                    heroes == 1 && (0..SIDE).any(|h| s.active(h) && hp_frac(s, h) < 0.25);
                if alone_and_low && heuristic_value(s) < -0.5 {
                    1.0
                } else {
                    -2.0
                }
            }
            None => f32::NEG_INFINITY,
        }
    }

    fn skill_score(&self, c: &Content, s: &BattleState, i: &ActionInfo) -> f32 {
        let t = i.target as usize;
        if t >= SLOTS {
            return 0.15; // self skill with nothing we can read (riposte, buffs)
        }
        if i.offensive {
            let th = threat(c, s, t);
            let area = if i.area {
                0.6 + 0.4 * f32::from(i.targets)
            } else {
                1.0
            };
            let stun_now = if acts_later(s, t) { 1.5 } else { 1.0 };
            let mut v = self.w_kill * i.kill * th
                + self.w_damage * i.dmg_frac.min(1.0) * th * area
                + self.w_stun * i.stun * th * stun_now
                + self.w_mark * i.mark
                + self.w_dot * i.dot_frac.min(1.0);
            if s.has(t, flag::CORPSE) {
                v *= 0.3;
            }
            return v + 0.05 * i.hit;
        }
        // Own side.
        let frac = hp_frac(s, t);
        let urgency = if s.has(t, flag::DEATHS_DOOR) {
            3.0
        } else if frac < 0.35 {
            2.0
        } else if frac < 0.6 {
            1.0
        } else {
            0.2
        };
        let mut v = self.w_heal * i.heal_frac * urgency;
        if s.has(t, flag::DEATHS_DOOR) && i.heal_frac > 0.0 {
            v += 1.5;
        }
        let mean_stress = {
            let (n, sum) = (0..SIDE)
                .filter(|&h| s.active(h))
                .fold((0.0, 0.0), |(n, x), h| {
                    (n + 1.0, x + f32::from(s.stress[h]))
                });
            if n > 0.0 { sum / n } else { 0.0 }
        };
        v += self.w_stress
            * i.stress_heal
            * (1.0 + mean_stress / 100.0)
            * f32::from(i.targets.max(1));
        if i.guard && s.guard_by[t] == NO_SLOT {
            v += if frac < 0.5 { 0.6 } else { 0.1 };
        }
        if i.cure {
            v += 0.4;
        }
        v.max(0.05)
    }

    /// Scores of every action (`-inf` for illegal ones).
    pub fn scores(&self, c: &Content, s: &BattleState, mask: u32) -> [f32; NUM_ACTIONS] {
        let mut out = [f32::NEG_INFINITY; NUM_ACTIONS];
        if s.actor == NO_SLOT {
            return out;
        }
        for a in 0..NUM_ACTIONS as u8 {
            if mask & (1 << a) == 0 {
                continue;
            }
            let info = action_info(c, s, a);
            out[a as usize] = self.score(c, s, a, &info);
        }
        out
    }

    /// Deterministic best action (highest score, lowest index on ties).
    pub fn act(&self, c: &Content, s: &BattleState) -> Option<u8> {
        let m = mask(c, s);
        let sc = self.scores(c, s, m);
        (0..NUM_ACTIONS as u8)
            .filter(|&a| m & (1 << a) != 0)
            .fold(None, |best: Option<u8>, a| match best {
                Some(b) if sc[b as usize] >= sc[a as usize] => Some(b),
                _ => Some(a),
            })
    }
}

impl Brain for RuleBrain {
    fn name(&self) -> &'static str {
        "rule"
    }

    fn evaluate(&self, c: &Content, s: &BattleState, mask: u32) -> Decision {
        let sc = self.scores(c, s, mask);
        let max = sc.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let mut probs = [0.0; NUM_ACTIONS];
        if max.is_finite() {
            let t = self.temperature.max(1e-3);
            for a in 0..NUM_ACTIONS {
                if sc[a].is_finite() {
                    probs[a] = ((sc[a] - max) / t).exp();
                }
            }
        }
        Decision {
            probs,
            value: heuristic_value(s),
        }
        .masked(mask)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::decide;
    use crate::testutil::{play_states, setup};
    use dd_sim::{DefaultReward, Seed, step};

    #[test]
    fn best_action_is_always_legal_and_matches_probabilities() {
        let (c, sc) = setup();
        let rb = RuleBrain::default();
        for s in play_states(&c, &sc, 8) {
            let m = mask(&c, &s);
            let a = rb.act(&c, &s).expect("hero acting");
            assert!(m & (1 << a) != 0);
            let d = decide(&rb, &c, &s);
            assert_eq!(d.best(m), Some(a));
            assert!((d.probs.iter().sum::<f32>() - 1.0).abs() < 1e-4);
            assert!((-1.0..=1.0).contains(&d.value));
        }
    }

    #[test]
    fn never_passes_or_retreats_when_an_attack_is_available() {
        let (c, sc) = setup();
        let rb = RuleBrain::default();
        for s in play_states(&c, &sc, 8) {
            let m = mask(&c, &s);
            let attack =
                (0..16u8).any(|a| m & (1 << a) != 0 && action_info(&c, &s, a).dmg_frac > 0.0);
            let a = rb.act(&c, &s).unwrap();
            if attack {
                assert!(
                    a != PASS && a != RETREAT,
                    "picked {a} with an attack available"
                );
            }
        }
    }

    #[test]
    fn takes_a_sure_kill_shot_on_a_living_monster() {
        let (c, sc) = setup();
        let rb = RuleBrain::default();
        let mut seen = 0;
        for s in play_states(&c, &sc, 16) {
            let m = mask(&c, &s);
            // Kill shots on live (non-corpse) monsters only: finishing a corpse
            // is deliberately worth little.
            let sure = (0..16u8).filter(|&a| m & (1 << a) != 0).find(|&a| {
                let i = action_info(&c, &s, a);
                i.kill >= 0.9 && !s.has(i.target as usize, flag::CORPSE)
            });
            if let Some(k) = sure {
                let a = rb.act(&c, &s).unwrap();
                let picked = action_info(&c, &s, a);
                let kill_value = |i: &ActionInfo| i.kill * threat(&c, &s, i.target as usize);
                assert!(
                    kill_value(&picked) >= 0.5 * kill_value(&action_info(&c, &s, k))
                        || picked.heal_frac > 0.0,
                    "ignored a kill shot: picked {a} {picked:?}"
                );
                seen += 1;
            }
        }
        assert!(seen > 0, "no kill-shot situation found");
    }

    #[test]
    fn heals_an_ally_at_deaths_door_when_it_can() {
        let (c, sc) = setup();
        let rb = RuleBrain::default();
        // Healer (slot 3) acting, ally slot 0 at Death's Door, no kill shots.
        let mut s = sc[0].spawn(&c, Seed::single(5));
        let reward = DefaultReward::default();
        while s.actor != 3 && !s.outcome.is_over() {
            let a = rb.act(&c, &s).unwrap();
            step(&c, &mut s, a, &reward).unwrap();
            if s.outcome.is_over() {
                s = sc[0].spawn(&c, Seed::single(6));
            }
        }
        s.hp[0] = 0;
        s.flags[0] |= flag::DEATHS_DOOR;
        for m in 4..8 {
            if s.active(m) {
                s.hp[m] = s.max_hp[m];
            }
        }
        let a = rb.act(&c, &s).unwrap();
        let i = action_info(&c, &s, a);
        assert!(i.heal_frac > 0.0 && i.target == 0, "action {a}: {i:?}");
    }

    /// A supply item from effect data is scored by its modelled benefit: a
    /// bandage on a heavy bleed is worth more than passing and its gain
    /// feeds the feature encoder; with nothing to cure it is not legal.
    #[test]
    fn a_bandage_on_a_heavy_bleed_beats_passing() {
        use dd_sim::state::Dot;
        let c = dd_sim::synthetic::supply_content();
        let mut sc = dd_sim::synthetic::mechanics_scenarios().remove(0);
        sc.torch = Some(60);
        let compiled = dd_sim::compile(&c, &sc, false).unwrap();
        let mut s = compiled.template;
        let inv = [dd_sim::items::InventoryEntry {
            slot: 0,
            id: "bandage".into(),
            count: 2,
        }];
        dd_sim::items::install(&c, &mut s, &inv);
        dd_sim::sim::advance(&c, &mut s);
        for dots in s.bleed.iter_mut() {
            *dots = [Dot::default(); 4];
        }
        let kind = c.items.iter().position(|d| d.id == "bandage").unwrap() as u8;
        let a = dd_sim::ITEM_BASE + kind;
        assert_eq!(mask(&c, &s) & (1 << a), 0, "no bleed: not legal");
        s.bleed[1][0] = Dot {
            amount: 4,
            rounds: 4,
        };
        let rb = RuleBrain::default();
        let info = action_info(&c, &s, a);
        assert!(info.legal && info.item && info.item_gain > 0.0, "{info:?}");
        assert!(rb.score(&c, &s, a, &info) > rb.score(&c, &s, PASS, &action_info(&c, &s, PASS)));
    }

    #[test]
    fn rule_brain_beats_random_play() {
        let (c, sc) = setup();
        let rb = RuleBrain::default();
        let reward = DefaultReward::default();
        let (mut rule_wins, mut rand_wins) = (0, 0);
        for e in 0..40u64 {
            let scen = &sc[e as usize % sc.len()];
            let mut s = scen.spawn(&c, Seed::single(1000 + e));
            while !s.outcome.is_over() {
                let a = rb.act(&c, &s).unwrap();
                step(&c, &mut s, a, &reward).unwrap();
            }
            rule_wins += u32::from(s.outcome == dd_sim::Outcome::Victory);
            let mut s = scen.spawn(&c, Seed::single(1000 + e));
            let mut rng = dd_sim::Pcg32::new(e, 7);
            while !s.outcome.is_over() {
                let a = dd_sim::random_legal(mask(&c, &s) & !(1 << RETREAT), &mut rng).unwrap();
                step(&c, &mut s, a, &reward).unwrap();
            }
            rand_wins += u32::from(s.outcome == dd_sim::Outcome::Victory);
        }
        assert!(
            rule_wins > rand_wins,
            "rule {rule_wins} vs random {rand_wins}"
        );
    }
}
