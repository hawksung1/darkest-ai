//! Camping skill table types for the `camp` module (planner.md 5.4, A6).
//!
//! A [`SkillDef`] says what a camping skill costs, how often it may be used,
//! whom it targets and what it does. **Hero class skill tables are caller
//! data**: `dd-data` does not read the hero `.info` camping data yet
//! (`docs/research/rules-batch1-curios-town-camp.md` section 3), so this file
//! holds the *types* and only the effects a source states. An effect whose
//! number or target no source gives is [`SkillEffect::Unresolved`]: the
//! `camp` module then leaves that skill out and lists it (rule 3), it never
//! invents a number.
//!
//! Tags: [wiki] = second-hand wiki summary (`rules-batch1-curios-town-camp.md`,
//! page Camping_Skills), [unverified] = not in any source read, [guess] = an
//! id or a reading we made up and must replace with measured data (E-CAMP).

use std::collections::BTreeMap;

use crate::Unresolved;

/// Whom an effect lands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    /// The hero using the skill.
    User,
    /// The companion picked as the target ([`Choose::Ally`] only).
    Chosen,
    /// Every living hero of the party, the user included.
    Party,
    /// Every living hero but the user.
    Others,
}

/// How the target is picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choose {
    /// No target is picked (self or party skills).
    None,
    /// One living companion other than the user is picked.
    Ally,
}

/// One effect of a skill. Magnitudes are plain data, not code constants.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SkillEffect {
    /// Stress change in points (negative relieves, positive adds).
    Stress {
        /// Points, signed.
        amount: i16,
        /// Who.
        who: Who,
    },
    /// Heal a fraction of max HP, 0..=1.
    Heal {
        /// Fraction of max HP.
        fraction: f64,
        /// Who.
        who: Who,
    },
    /// Remove conditions (each needs its flag to have been read).
    Cure {
        /// Removes bleed.
        bleed: bool,
        /// Removes blight.
        blight: bool,
        /// Removes disease.
        disease: bool,
        /// Who.
        who: Who,
    },
    /// Less stress taken for some battles (percent, battles). Counted once
    /// per hero and skill [unverified: stacking].
    StressTakenReduction {
        /// Percent less stress taken, 0..=100.
        percent: f64,
        /// Battles it lasts.
        battles: u8,
        /// Who.
        who: Who,
    },
    /// Prevents the night ambush [wiki: Zealous Vigil, Bandit's Sense,
    /// Hound's Watch, Unspeakable Commune, Sanctuary].
    PreventAmbush,
    /// An effect no source quantifies (reason). The skill is left out.
    Unresolved(&'static str),
}

/// One camping skill.
#[derive(Debug, Clone, PartialEq)]
pub struct SkillDef {
    /// The game's skill id.
    pub id: String,
    /// Camp points it costs (`None`: not read; the skill is left out).
    pub cost: Option<u32>,
    /// Uses per camp and hero (`None`: not read; the config default, if any,
    /// fills it, see `CampConfig::default_uses`).
    pub uses_per_camp: Option<u32>,
    /// Whether a companion is picked.
    pub choose: Choose,
    /// What it does.
    pub effects: Vec<SkillEffect>,
    /// Classes that cannot use it (the Flagellant cannot use the shared
    /// skills [wiki]); the hero's class must have been read to use it.
    pub forbidden_classes: Vec<String>,
}

impl SkillDef {
    /// `Ok` when the definition is complete enough to value; otherwise the
    /// reason it is left out.
    pub fn validate(&self) -> Result<(), Unresolved> {
        if self.cost.is_none() {
            return Err(Unresolved::MissingInput("camp skill cost"));
        }
        if self.effects.is_empty() {
            return Err(Unresolved::Unsupported("camp skill without effects"));
        }
        for e in &self.effects {
            match *e {
                SkillEffect::Unresolved(why) => return Err(Unresolved::Unsupported(why)),
                SkillEffect::Heal { fraction, .. } if !(0.0..=1.0).contains(&fraction) => {
                    return Err(Unresolved::BadWeights);
                }
                SkillEffect::StressTakenReduction { percent, .. }
                    if !(0.0..=100.0).contains(&percent) =>
                {
                    return Err(Unresolved::BadWeights);
                }
                _ => {}
            }
            if self.choose == Choose::None && effect_uses_chosen(e) {
                return Err(Unresolved::Unsupported(
                    "effect on the chosen hero without one",
                ));
            }
        }
        Ok(())
    }
}

fn effect_uses_chosen(e: &SkillEffect) -> bool {
    matches!(
        e,
        SkillEffect::Stress {
            who: Who::Chosen,
            ..
        } | SkillEffect::Heal {
            who: Who::Chosen,
            ..
        } | SkillEffect::Cure {
            who: Who::Chosen,
            ..
        } | SkillEffect::StressTakenReduction {
            who: Who::Chosen,
            ..
        }
    )
}

/// Skills by id.
pub type SkillTable = BTreeMap<String, SkillDef>;

/// The shared camping skills as far as the wiki summary states them
/// (2 points each [wiki]). Ids are **[guess]** (`encourage`, `wound_care`,
/// `pep_talk`): replace them with the ids read from the install. Only
/// Encourage is fully sourced ("one companion, -15 stress"). Wound Care
/// (heal 15 %, cure bleed and blight) and Pep Talk (-15 % stress damage for
/// 4 battles) are stated without a target, so they carry an
/// [`SkillEffect::Unresolved`] marker until E-CAMP (or the data) gives it;
/// their amounts are kept so the marker is the only thing to remove. The
/// Flagellant cannot use any of the three [wiki]. `uses_per_camp` is not
/// stated: `None`.
pub fn shared_wiki_table() -> SkillTable {
    let forbidden = |v: bool| {
        if v {
            vec!["flagellant".to_string()]
        } else {
            Vec::new()
        }
    };
    let mut t = SkillTable::new();
    let mut add = |id: &str, effects: Vec<SkillEffect>, choose: Choose| {
        t.insert(
            id.to_string(),
            SkillDef {
                id: id.to_string(),
                cost: Some(2),
                uses_per_camp: None,
                choose,
                effects,
                // The page excludes the Flagellant from all three shared skills.
                forbidden_classes: forbidden(true),
            },
        );
    };
    add(
        "encourage",
        vec![SkillEffect::Stress {
            amount: -15,
            who: Who::Chosen,
        }],
        Choose::Ally,
    );
    add(
        "wound_care",
        vec![
            SkillEffect::Unresolved("wound care: the source states no target (E-CAMP)"),
            SkillEffect::Heal {
                fraction: 0.15,
                who: Who::User,
            },
            SkillEffect::Cure {
                bleed: true,
                blight: true,
                disease: false,
                who: Who::User,
            },
        ],
        Choose::None,
    );
    add(
        "pep_talk",
        vec![
            SkillEffect::Unresolved("pep talk: the source states no target (E-CAMP)"),
            SkillEffect::StressTakenReduction {
                percent: 15.0,
                battles: 4,
                who: Who::User,
            },
        ],
        Choose::None,
    );
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_encourage_is_complete_in_the_wiki_table() {
        let t = shared_wiki_table();
        assert_eq!(t.len(), 3);
        // Encourage is sourced fully except the uses count.
        assert_eq!(t["encourage"].validate(), Ok(()));
        assert!(matches!(
            t["wound_care"].validate(),
            Err(Unresolved::Unsupported(_))
        ));
        assert!(matches!(
            t["pep_talk"].validate(),
            Err(Unresolved::Unsupported(_))
        ));
        assert!(t.values().all(|d| d.cost == Some(2)));
        assert!(t.values().all(|d| d.uses_per_camp.is_none()));
        assert!(
            t.values()
                .all(|d| d.forbidden_classes == ["flagellant".to_string()])
        );
    }

    #[test]
    fn validate_rejects_incomplete_or_bad_definitions() {
        let ok = SkillDef {
            id: "x".into(),
            cost: Some(1),
            uses_per_camp: Some(1),
            choose: Choose::None,
            effects: vec![SkillEffect::Heal {
                fraction: 0.2,
                who: Who::User,
            }],
            forbidden_classes: vec![],
        };
        assert_eq!(ok.validate(), Ok(()));
        let mut d = ok.clone();
        d.cost = None;
        assert_eq!(
            d.validate(),
            Err(Unresolved::MissingInput("camp skill cost"))
        );
        let mut d = ok.clone();
        d.effects.clear();
        assert!(matches!(d.validate(), Err(Unresolved::Unsupported(_))));
        let mut d = ok.clone();
        d.effects = vec![SkillEffect::Heal {
            fraction: 1.5,
            who: Who::User,
        }];
        assert_eq!(d.validate(), Err(Unresolved::BadWeights));
        let mut d = ok.clone();
        d.effects = vec![SkillEffect::Stress {
            amount: -5,
            who: Who::Chosen,
        }];
        assert!(matches!(d.validate(), Err(Unresolved::Unsupported(_))));
    }
}
