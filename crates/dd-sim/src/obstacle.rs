//! Obstacle clearing (rules-coverage backlog item 7).
//!
//! Source: wiki Obstacles page (retrieved 2026-10-20 [wiki]): a shovel
//! removes an obstacle with no listed cost; clearing by hand costs every hero
//! 20% of max HP and 15 stress and drops the light meter by 20, the light drop
//! happening before the stress is applied; hand clearing can kill a hero (an
//! achievement exists for it); the Courtyard's Shifting Mist needs a torch,
//! by hand each hero takes about 18 stress and the party is teleported to a
//! random explored place. The numbers are not in `rules.json` as far as the
//! repo knows, so they are [`ObstacleRules`] fields with the wiki values and
//! can be overridden [unverified: confirm on the user PC].
//!
//! Interaction with the sim's light bands: stress is multiplied by
//! `1 + band.hero_stress` of the torch level *after* the light drop (the same
//! `stress_damage_increase` reading the combat code uses, itself [unverified]).
//! With an unknown torch the stress is applied unscaled and
//! [`ClearOutcome::light_known`] is false. Hand damage rounds to nearest
//! [unverified]; a hero reduced to 0 HP or below is dead (no Death's Door)
//! [unverified; the wiki implies a death is possible]. Stress crossing the
//! resolve threshold is reported, not rolled (the resolve check is a combat
//! mechanism of `sim::add_stress`).

use crate::rules::SimRules;

/// Obstacle kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObstacleKind {
    /// A plain obstacle (shovel or hand).
    Standard,
    /// The Courtyard's Shifting Mist (torch or hand).
    ShiftingMist,
}

/// How the party clears it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    /// A shovel (Standard) or a torch (Shifting Mist): one item, no other cost.
    Item,
    /// By hand.
    Hand,
}

/// Numbers (wiki defaults).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ObstacleRules {
    /// Max HP fraction every hero loses clearing a standard obstacle by hand.
    pub hand_hp_fraction: f32,
    /// Stress every hero gains clearing a standard obstacle by hand.
    pub hand_stress: i16,
    /// Light lost clearing a standard obstacle by hand.
    pub hand_light: u8,
    /// Stress every hero gains clearing the Shifting Mist by hand.
    pub mist_hand_stress: i16,
}

impl Default for ObstacleRules {
    fn default() -> Self {
        ObstacleRules {
            hand_hp_fraction: 0.20,
            hand_stress: 15,
            hand_light: 20,
            mist_hand_stress: 18,
        }
    }
}

/// A hero in the party.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Walker {
    /// HP.
    pub hp: i16,
    /// Max HP.
    pub max_hp: i16,
    /// Stress.
    pub stress: i16,
    /// Alive.
    pub alive: bool,
}

/// Items held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Supplies {
    /// Shovels.
    pub shovels: u32,
    /// Torches.
    pub torches: u32,
}

/// What clearing did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ClearOutcome {
    /// Torch level after (`None` if it was unknown).
    pub light_after: Option<u8>,
    /// The torch level was known (stress could be scaled by the light band).
    pub light_known: bool,
    /// Heroes that died.
    pub deaths: u8,
    /// Bit i set: hero i went from below to at or above the resolve threshold
    /// (the resolve check is not rolled here).
    pub resolve_crossed: u8,
    /// The party is teleported to a random explored place (Shifting Mist by
    /// hand); the destination is not modelled.
    pub teleported: bool,
    /// Shovels spent.
    pub shovels_used: u8,
    /// Torches spent.
    pub torches_used: u8,
}

/// Why clearing failed (nothing changed).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClearError {
    /// The item for this obstacle is not held.
    NoItem,
    /// More than 4 heroes.
    BadParty,
}

/// The tool the cheapest plan uses: the item if held, else by hand.
pub fn cheapest_tool(kind: ObstacleKind, s: &Supplies) -> Tool {
    let have = match kind {
        ObstacleKind::Standard => s.shovels,
        ObstacleKind::ShiftingMist => s.torches,
    };
    if have > 0 { Tool::Item } else { Tool::Hand }
}

/// Clears one obstacle. `torch` is the light level (0-100) or `None` if
/// unknown; `sim_rules` supplies the light bands and resolve threshold.
pub fn clear(
    kind: ObstacleKind,
    tool: Tool,
    party: &mut [Walker],
    supplies: &mut Supplies,
    torch: &mut Option<u8>,
    rules: &ObstacleRules,
    sim_rules: &SimRules,
) -> Result<ClearOutcome, ClearError> {
    if party.len() > 4 {
        return Err(ClearError::BadParty);
    }
    let mut out = ClearOutcome {
        light_known: torch.is_some(),
        ..ClearOutcome::default()
    };
    match tool {
        Tool::Item => {
            let slot = match kind {
                ObstacleKind::Standard => (&mut supplies.shovels, &mut out.shovels_used),
                ObstacleKind::ShiftingMist => (&mut supplies.torches, &mut out.torches_used),
            };
            if *slot.0 == 0 {
                return Err(ClearError::NoItem);
            }
            *slot.0 -= 1;
            *slot.1 = 1;
            out.light_after = *torch;
            return Ok(out);
        }
        Tool::Hand => {}
    }
    let (hp_fraction, stress, light) = match kind {
        ObstacleKind::Standard => (rules.hand_hp_fraction, rules.hand_stress, rules.hand_light),
        ObstacleKind::ShiftingMist => (0.0, rules.mist_hand_stress, 0),
    };
    out.teleported = kind == ObstacleKind::ShiftingMist;
    // The light drops first; the stress is then scaled by the new band.
    if let Some(t) = torch.as_mut() {
        *t = t.saturating_sub(light);
    }
    out.light_after = *torch;
    let scale = torch
        .and_then(|t| sim_rules.light_band(t))
        .map_or(1.0, |b| 1.0 + b.hero_stress);
    for (i, h) in party.iter_mut().enumerate().filter(|(_, h)| h.alive) {
        if hp_fraction > 0.0 {
            h.hp =
                h.hp.saturating_sub((hp_fraction * f32::from(h.max_hp)).round() as i16);
            if h.hp <= 0 {
                h.hp = 0;
                h.alive = false;
                out.deaths += 1;
                continue;
            }
        }
        let add = (f32::from(stress) * scale.max(0.0)).round() as i16;
        let before = h.stress;
        h.stress = before.saturating_add(add).clamp(0, sim_rules.max_stress);
        if before < sim_rules.resolve_threshold && h.stress >= sim_rules.resolve_threshold {
            out.resolve_crossed |= 1 << i;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::LightBand;

    fn party() -> Vec<Walker> {
        (0..4)
            .map(|i| Walker {
                hp: 30,
                max_hp: 30 + 10 * (i % 2),
                stress: 10 + 40 * i,
                alive: true,
            })
            .collect()
    }

    /// Light bands invented for the test: bright 0%, dim +50% stress.
    fn sim_rules() -> SimRules {
        let mut r = SimRules::fallback();
        r.light_bands[0] = LightBand {
            lower: 50.0,
            upper: 1000.0,
            ..LightBand::default()
        };
        r.light_bands[1] = LightBand {
            lower: -1000.0,
            upper: 50.0,
            hero_stress: 0.5,
            ..LightBand::default()
        };
        r.n_light_bands = 2;
        r
    }

    #[test]
    fn shovel_is_free_and_consumed() {
        let mut p = party();
        let before = p.clone();
        let mut s = Supplies {
            shovels: 2,
            torches: 0,
        };
        let mut torch = Some(70);
        let o = clear(
            ObstacleKind::Standard,
            Tool::Item,
            &mut p,
            &mut s,
            &mut torch,
            &ObstacleRules::default(),
            &sim_rules(),
        )
        .unwrap();
        assert_eq!(
            (p, s.shovels, torch, o.shovels_used),
            (before, 1, Some(70), 1)
        );
    }

    #[test]
    fn missing_item_is_an_error_and_cheapest_tool_falls_back_to_hand() {
        let mut s = Supplies::default();
        let mut p = party();
        let mut torch = None;
        assert_eq!(
            clear(
                ObstacleKind::Standard,
                Tool::Item,
                &mut p,
                &mut s,
                &mut torch,
                &ObstacleRules::default(),
                &sim_rules()
            ),
            Err(ClearError::NoItem)
        );
        assert_eq!(cheapest_tool(ObstacleKind::Standard, &s), Tool::Hand);
        s.shovels = 1;
        assert_eq!(cheapest_tool(ObstacleKind::Standard, &s), Tool::Item);
        assert_eq!(cheapest_tool(ObstacleKind::ShiftingMist, &s), Tool::Hand);
    }

    #[test]
    fn hand_costs_hp_stress_and_light_with_light_first() {
        let mut p = party();
        let mut s = Supplies::default();
        // 60 -> 40 light: the dim band (+50% stress) applies to the stress.
        let mut torch = Some(60);
        let o = clear(
            ObstacleKind::Standard,
            Tool::Hand,
            &mut p,
            &mut s,
            &mut torch,
            &ObstacleRules::default(),
            &sim_rules(),
        )
        .unwrap();
        assert_eq!(
            (torch, o.light_after, o.light_known),
            (Some(40), Some(40), true)
        );
        assert_eq!(p[0].hp, 24, "30 - 20%");
        assert_eq!(p[1].hp, 30 - 8, "20% of max 40");
        assert_eq!(p[0].stress, 10 + 23, "15 x 1.5 = 22.5 rounds to 23");
        // Hero 2 had 90 stress: 90 + 23 crosses 100.
        assert_eq!(o.resolve_crossed, 0b0100);
        assert_eq!(o.deaths, 0);
        assert!(!o.teleported);
    }

    #[test]
    fn unknown_torch_applies_unscaled_stress_and_says_so() {
        let mut p = party();
        let mut torch = None;
        let o = clear(
            ObstacleKind::Standard,
            Tool::Hand,
            &mut p,
            &mut Supplies::default(),
            &mut torch,
            &ObstacleRules::default(),
            &sim_rules(),
        )
        .unwrap();
        assert_eq!((o.light_known, o.light_after, torch), (false, None, None));
        assert_eq!(p[0].stress, 25);
    }

    #[test]
    fn hand_clearing_can_kill_and_light_floors_at_zero() {
        let mut p = party();
        p[1].hp = 8; // loses 8 of 40: dies
        let mut torch = Some(10);
        let o = clear(
            ObstacleKind::Standard,
            Tool::Hand,
            &mut p,
            &mut Supplies::default(),
            &mut torch,
            &ObstacleRules::default(),
            &sim_rules(),
        )
        .unwrap();
        assert_eq!((o.deaths, p[1].alive, p[1].hp), (1, false, 0));
        assert_eq!(torch, Some(0));
        assert_eq!(p[1].stress, 50, "a dead hero gains no stress");
    }

    #[test]
    fn shifting_mist_torch_or_hand() {
        let mut p = party();
        let mut s = Supplies {
            shovels: 5,
            torches: 1,
        };
        let mut torch = Some(80);
        let o = clear(
            ObstacleKind::ShiftingMist,
            Tool::Item,
            &mut p,
            &mut s,
            &mut torch,
            &ObstacleRules::default(),
            &sim_rules(),
        )
        .unwrap();
        assert_eq!(
            (s.torches, s.shovels, o.torches_used, o.teleported),
            (0, 5, 1, false)
        );
        let o = clear(
            ObstacleKind::ShiftingMist,
            Tool::Hand,
            &mut p,
            &mut s,
            &mut torch,
            &ObstacleRules::default(),
            &sim_rules(),
        )
        .unwrap();
        assert!(o.teleported);
        assert_eq!((p[0].hp, p[0].stress, torch), (30, 28, Some(80)));
    }
}
