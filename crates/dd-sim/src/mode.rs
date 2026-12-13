//! Campaign-mode overlay on the simulator content (rules-coverage backlog
//! item 13): Stygian (`new_game_plus`), Bloodmoon, Radiant.
//!
//! `dd-data::modes` reads each mode layer as a typed overlay (rules diff,
//! effects, monsters). This module compiles base data plus a layer into a
//! [`Content`], so every rule the mode changes in `rules.json` (crit tables,
//! stress values, Death's Door and death stress, retreat and passed-turn
//! stress, darkness bands, ...) flows through the normal `SimRules::with_data`
//! path, mode effects replace base effects and extra mode monsters join the
//! monster table. Monster max HP is scaled by the mode's
//! `new_game_plus_monster_max_hp_modifier` once, at compile time, for every
//! monster including summoned ones (the live-advice path scales only the
//! listed monsters; `Content::mode_monster_max_hp` stays empty here so a
//! caller must not scale again).
//!
//! Real-install facts (measured by the coordinator on the user's PC, format
//! only, 2026-12-13 [confirmed-install]): Stygian and Bloodmoon rules are equal
//! except `new_game_plus_week_limit` (86 / 100) and
//! `new_game_plus_hero_death_limit` (12 / 16); Stygian vs base: monster HP
//! modifier 0.15 -> 0.2, monster crit modifier 0.025 -> 0.03 and higher stress
//! rules. Radiant differs only in stress threshold constants and darkness
//! dodge. What the `new_game_plus_*` crit modifier means in combat, whether
//! the game applies the HP modifier to base mode, and rounding of scaled HP
//! (nearest; live run 15 -> 18) are [unverified] beyond that live run. The
//! campaign clocks (week and death limits) are exposed in [`ModeClocks`] only;
//! no campaign model consumes them yet.

use std::collections::BTreeMap;

use dd_data::GameData;
use dd_data::modes::{ModeDiff, ModeOverlay, apply_mode, monster_hp_modifier};

use crate::content::Content;
use crate::rules::SimRules;

/// Campaign limits of a mode (`new_game_plus_week_limit`,
/// `new_game_plus_hero_death_limit`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ModeClocks {
    /// Weeks before the campaign fails.
    pub week_limit: Option<u32>,
    /// Hero deaths before the campaign fails.
    pub hero_death_limit: Option<u32>,
}

/// Content compiled for one mode.
#[derive(Debug, Clone)]
pub struct ModeContent {
    /// The compiled content (monster HP already scaled).
    pub content: Content,
    /// What the layer changed.
    pub diff: ModeDiff,
    /// The monster HP delta applied (0.2 = +20%); `Some(0.0)` for modes
    /// without HP scaling.
    pub hp_modifier: Option<f32>,
    /// Campaign limits read from the merged rules.
    pub clocks: ModeClocks,
}

/// Why no mode content was built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModeError {
    /// The mode is not `darkest`/`radiant` and has no layer.
    UnknownMode(String),
}

/// Scales every monster's max HP by `1 + modifier` (nearest). Monsters
/// without HP stay without.
pub fn scale_monster_hp(c: &mut Content, modifier: f32) {
    for m in &mut c.monsters {
        if let Some(h) = m.hp {
            m.hp = Some(
                ((f32::from(h)) * (1.0 + modifier))
                    .round()
                    .clamp(1.0, f32::from(i16::MAX)) as i16,
            );
        }
    }
}

/// Builds content for a save's `game_mode` word. `darkest` has no layer and no
/// HP scaling; `radiant` applies its layer (if any) but no HP scaling
/// [unverified, same as `Content::monster_max_hp_modifier`]; `new_game_plus`
/// and `bloodmoon` apply their layer and its HP modifier.
pub fn content_for_mode(
    base: &GameData,
    overlays: &BTreeMap<String, ModeOverlay>,
    mode: &str,
    sim_rules: SimRules,
) -> Result<ModeContent, ModeError> {
    let no_hp = matches!(mode, "darkest" | "radiant");
    let (data, diff) = match overlays.get(mode) {
        Some(ov) => apply_mode(base, ov),
        None if mode == "darkest" => (
            base.clone(),
            ModeDiff {
                mode: mode.to_owned(),
                ..ModeDiff::default()
            },
        ),
        None => return Err(ModeError::UnknownMode(mode.to_owned())),
    };
    let mut content = Content::from_game_data(&data, sim_rules);
    let hp_modifier = if no_hp {
        Some(0.0)
    } else {
        data.rules
            .as_ref()
            .and_then(monster_hp_modifier)
            .map(|v| v as f32)
    };
    if let Some(m) = hp_modifier
        && m != 0.0
    {
        scale_monster_hp(&mut content, m);
    }
    let clocks = data
        .rules
        .as_ref()
        .map(|r| ModeClocks {
            week_limit: r.scalar("new_game_plus_week_limit").map(|v| v as u32),
            hero_death_limit: r.scalar("new_game_plus_hero_death_limit").map(|v| v as u32),
        })
        .unwrap_or_default();
    Ok(ModeContent {
        content,
        diff,
        hp_modifier,
        clocks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthetic;
    use dd_data::Diagnostics;
    use dd_data::rules::parse_rules;

    fn base() -> GameData {
        let mut g = synthetic::game_data();
        // Add the mode keys to the base rules (invented numbers).
        let mut d = Diagnostics::new();
        let mut r = g.rules.take().unwrap();
        let extra = parse_rules(
            r#"{"new_game_plus_monster_max_hp_modifier": 0.15, "new_game_plus_week_limit": 91,
                "new_game_plus_hero_death_limit": 13, "passed_turn_stress_dmg": 2,
                "excessCritMult": 0.5}"#,
            &mut d,
        )
        .unwrap();
        r.scalars.extend(extra.scalars);
        g.rules = Some(r);
        g
    }

    fn overlay(name: &str, rules: &str) -> ModeOverlay {
        let mut d = Diagnostics::new();
        ModeOverlay {
            mode: name.into(),
            rules: parse_rules(rules, &mut d),
            ..ModeOverlay::default()
        }
    }

    fn overlays() -> BTreeMap<String, ModeOverlay> {
        let mut m = BTreeMap::new();
        m.insert(
            "new_game_plus".into(),
            overlay(
                "new_game_plus",
                r#"{"new_game_plus_monster_max_hp_modifier": 0.2, "new_game_plus_week_limit": 86,
                    "new_game_plus_hero_death_limit": 12, "passed_turn_stress_dmg": 4,
                    "exessCritMult": 0.5,
                    "monster_crit": {"stress_chance": 1.0, "stress_damage": 12, "companion_stress_chance": 0.55, "companion_stress_damage": 3}}"#,
            ),
        );
        m.insert(
            "radiant".into(),
            overlay("radiant", r#"{"passed_turn_stress_dmg": 2}"#),
        );
        m
    }

    #[test]
    fn stygian_changes_rules_and_scales_hp_once() {
        let g = base();
        let plain = Content::from_game_data(&g, SimRules::fallback());
        let m = content_for_mode(&g, &overlays(), "new_game_plus", SimRules::fallback()).unwrap();
        assert_eq!(m.hp_modifier, Some(0.2));
        assert_eq!(m.content.rules.passed_turn_stress, 4);
        assert_eq!(plain.rules.passed_turn_stress, 2);
        // The crit-stress record changed through the normal rules path.
        assert_eq!(m.content.rules.monster_crit_stress.0.amount, 12);
        assert_eq!(plain.rules.monster_crit_stress.0.amount, 8);
        let id = plain.monster("syn_grunt").unwrap() as usize;
        assert_eq!(plain.monsters[id].hp, Some(15));
        assert_eq!(m.content.monsters[id].hp, Some(18), "15 x 1.2");
        assert_eq!(m.clocks.week_limit, Some(86));
        assert_eq!(m.clocks.hero_death_limit, Some(12));
        // The typo spelling is not a rule change.
        assert!(m.diff.rule("excessCritMult").is_none());
        assert!(m.diff.rule("exessCritMult").is_none());
        assert!(
            m.content.mode_monster_max_hp.is_empty(),
            "no double scaling hook"
        );
    }

    #[test]
    fn darkest_and_radiant_have_no_hp_scaling() {
        let g = base();
        let d = content_for_mode(&g, &overlays(), "darkest", SimRules::fallback()).unwrap();
        assert_eq!(d.hp_modifier, Some(0.0));
        assert!(d.diff.is_empty());
        let r = content_for_mode(&g, &overlays(), "radiant", SimRules::fallback()).unwrap();
        assert_eq!(r.hp_modifier, Some(0.0));
        let id = r.content.monster("syn_grunt").unwrap() as usize;
        assert_eq!(r.content.monsters[id].hp, Some(15));
        assert_eq!(r.content.rules.passed_turn_stress, 2);
    }

    #[test]
    fn unknown_mode_is_an_error_not_a_guess() {
        assert_eq!(
            content_for_mode(&base(), &overlays(), "bloodmoon", SimRules::fallback()).err(),
            Some(ModeError::UnknownMode("bloodmoon".into()))
        );
    }

    #[test]
    fn mode_monsters_join_the_table_and_hp_scales_for_them_too() {
        let g = base();
        let mut ov = overlays();
        let mut d = Diagnostics::new();
        let extra = dd_data::monster::parse_monster(
            "syn_extra",
            "display: .size 1\nstats: .hp 10 .def 0% .prot 0 .spd 1 .stun_resist 0% .poison_resist 0% .bleed_resist 0% .debuff_resist 0% .move_resist 0%\n",
            &mut d,
        );
        ov.get_mut("new_game_plus")
            .unwrap()
            .monsters
            .insert("syn_extra".into(), extra);
        let m = content_for_mode(&g, &ov, "new_game_plus", SimRules::fallback()).unwrap();
        assert_eq!(m.diff.monsters_added, ["syn_extra"]);
        let id = m.content.monster("syn_extra").unwrap() as usize;
        assert_eq!(m.content.monsters[id].hp, Some(12));
    }
}
