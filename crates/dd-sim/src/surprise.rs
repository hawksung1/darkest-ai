//! Surprise at the start of a fight (ledger row "Surprise", rules-coverage
//! backlog item 16).
//!
//! Sources: the wiki Surprise page (retrieved 2026-12-13 [wiki]): a surprised
//! party is shuffled and cannot retreat on the first turn; surprised monsters
//! act last on the first turn; base chance 10% unscouted, scouted rooms and
//! corridors give a 25% chance to surprise monsters and the party cannot be
//! surprised; the cap for either side is 65%; light adds to both chances;
//! the Shambler, the Fanatic and night ambushes always surprise the party.
//! `shared/rules.json` has the matching keys `surprise_*_base_chance`,
//! `surprise_max_*_surprised_chance` and the light columns
//! `heroes_surprised_increase` / `monsters_surprised_increase` [data].
//!
//! Unverified readings (marked [unverified] in the ledger): the chance is
//! `min(base + light increase, max)` (the wiki lists light as totals, the data
//! names the columns `*_increase`); a scouted place with base party chance 0
//! gives party chance 0 whatever the light; the units of the data keys (base
//! chances read as fractions, light columns as percent points, both
//! overridable in [`SurpriseUnits`]; a value outside 0..=1 after conversion is
//! an error, never clamped); the order of the two draws in [`roll`]; whether
//! "acts last" means all monsters act after every hero in round 1 (modelled)
//! or only that their initiative is lowered.
//!
//! Combat integration: [`apply`] sets the battle's surprise flag (and shuffles
//! the party for [`Surprise::Party`]) before the first round; `sim::start_round`
//! then orders round 1 and the action mask removes the retreat action in
//! round 1. A battle without it is unchanged.

use dd_data::rules::Rules;

use crate::content::Content;
use crate::rng::Pcg32;
use crate::sim;
use crate::state::BattleState;

/// Which side is surprised.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Surprise {
    /// Nobody.
    #[default]
    None,
    /// The party is surprised: shuffled, no retreat in round 1.
    Party,
    /// The monsters are surprised: they act after every hero in round 1.
    Monsters,
}

impl Surprise {
    /// Stored in `BattleState::surprise`.
    pub fn code(self) -> u8 {
        match self {
            Surprise::None => 0,
            Surprise::Party => 1,
            Surprise::Monsters => 2,
        }
    }

    /// Inverse of [`Surprise::code`] (unknown codes read as `None`).
    pub fn from_code(c: u8) -> Self {
        match c {
            1 => Surprise::Party,
            2 => Surprise::Monsters,
            _ => Surprise::None,
        }
    }
}

/// Corridor or room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// A hallway fight.
    Corridor,
    /// A room fight.
    Room,
}

/// What the party knows of the place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Knowledge {
    /// Not scouted.
    Unscouted,
    /// Scouted or already explored (`surprise_known_*` keys).
    Scouted,
}

/// Units of the data values [unverified].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SurpriseUnits {
    /// `surprise_*_chance` keys are percent points (else fractions).
    pub base_is_percent: bool,
    /// Light columns are percent points (else fractions); the other light
    /// columns of the file are percent points.
    pub light_is_percent: bool,
}

impl Default for SurpriseUnits {
    fn default() -> Self {
        SurpriseUnits {
            base_is_percent: false,
            light_is_percent: true,
        }
    }
}

/// Why the rules could not be read or a chance not computed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SurpriseError {
    /// Keys absent from `rules.json`.
    MissingKeys(Vec<String>),
    /// A value outside 0..=1 after unit conversion.
    OutOfRange(String),
    /// The light table has no band for the torch level, or a band lacks its
    /// bounds or surprise columns.
    NoLightBand(u8),
}

/// A band of the light table with its surprise columns (fractions).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Band {
    lower: f32,
    upper: f32,
    party: f32,
    monsters: f32,
}

/// A chance pair (fractions).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Chances {
    /// The party is surprised.
    pub party: f32,
    /// The monsters are surprised.
    pub monsters: f32,
}

/// Surprise numbers read from `rules.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct SurpriseRules {
    /// `[unscouted, scouted] x [corridor, room]` base chances.
    base: [[Chances; 2]; 2],
    /// `surprise_ambush_*_base_chance`.
    ambush: Chances,
    /// `surprise_max_*_surprised_chance`.
    max: Chances,
    bands: Vec<Band>,
    lowest_excluded: bool,
}

const KEYS: &[&str] = &[
    "surprise_corridor_party_base_chance",
    "surprise_corridor_monsters_base_chance",
    "surprise_room_party_base_chance",
    "surprise_room_monsters_base_chance",
    "surprise_known_corridor_party_base_chance",
    "surprise_known_corridor_monsters_base_chance",
    "surprise_known_room_party_base_chance",
    "surprise_known_room_monsters_base_chance",
    "surprise_max_party_surprised_chance",
    "surprise_max_monsters_surprised_chance",
    "surprise_ambush_party_base_chance",
    "surprise_ambush_monsters_base_chance",
];

impl SurpriseRules {
    /// Reads the keys and the light columns. Every key is required (rule 3:
    /// nothing defaulted); light bands lacking bounds or a surprise column are
    /// left out, so a lookup in them fails with [`SurpriseError::NoLightBand`].
    pub fn from_rules(r: &Rules, units: SurpriseUnits) -> Result<Self, SurpriseError> {
        let missing: Vec<String> = KEYS
            .iter()
            .filter(|k| r.scalar(k).is_none())
            .map(|k| (*k).to_owned())
            .collect();
        if !missing.is_empty() {
            return Err(SurpriseError::MissingKeys(missing));
        }
        let base = |k: &str| -> Result<f32, SurpriseError> {
            let v = r.scalar(k).unwrap_or(f64::NAN);
            let v = if units.base_is_percent { v / 100.0 } else { v } as f32;
            if (0.0..=1.0).contains(&v) {
                Ok(v)
            } else {
                Err(SurpriseError::OutOfRange(k.to_owned()))
            }
        };
        let pair = |p: &str, m: &str| -> Result<Chances, SurpriseError> {
            Ok(Chances {
                party: base(p)?,
                monsters: base(m)?,
            })
        };
        let mut bands = Vec::new();
        for b in &r.darkness_range_table {
            let (Some(lo), Some(hi)) = (b.lower, b.upper) else {
                continue;
            };
            let (Some(p), Some(m)) = (
                b.values.get("heroes_surprised_increase"),
                b.values.get("monsters_surprised_increase"),
            ) else {
                continue;
            };
            let k = if units.light_is_percent { 100.0 } else { 1.0 };
            bands.push(Band {
                lower: lo as f32,
                upper: hi as f32,
                party: (*p / k) as f32,
                monsters: (*m / k) as f32,
            });
        }
        Ok(SurpriseRules {
            base: [
                [pair(KEYS[0], KEYS[1])?, pair(KEYS[2], KEYS[3])?],
                [pair(KEYS[4], KEYS[5])?, pair(KEYS[6], KEYS[7])?],
            ],
            ambush: pair(KEYS[10], KEYS[11])?,
            max: pair(KEYS[8], KEYS[9])?,
            bands,
            lowest_excluded: r.darkness_lowest_excluded.unwrap_or(true),
        })
    }

    fn light(&self, torch: u8) -> Result<(f32, f32), SurpriseError> {
        let t = f32::from(torch);
        self.bands
            .iter()
            .find(|b| {
                if self.lowest_excluded {
                    t > b.lower && t <= b.upper
                } else {
                    t >= b.lower && t < b.upper
                }
            })
            .map(|b| (b.party, b.monsters))
            .ok_or(SurpriseError::NoLightBand(torch))
    }

    /// Chances at the start of a fight. `torch` unknown (`None`) leaves the
    /// light part out (the caller should say so); a known torch without a
    /// matching band is an error.
    pub fn chances(
        &self,
        place: Place,
        knowledge: Knowledge,
        torch: Option<u8>,
    ) -> Result<Chances, SurpriseError> {
        let k = usize::from(knowledge == Knowledge::Scouted);
        let p = usize::from(place == Place::Room);
        let base = self.base[k][p];
        let (lp, lm) = match torch {
            Some(t) => self.light(t)?,
            None => (0.0, 0.0),
        };
        let mut party = (base.party + lp).clamp(0.0, self.max.party);
        // [wiki] scouted places cannot surprise the party; read as "base 0
        // stays 0" [unverified].
        if knowledge == Knowledge::Scouted && base.party == 0.0 {
            party = 0.0;
        }
        let monsters = (base.monsters + lm).clamp(0.0, self.max.monsters);
        Ok(Chances { party, monsters })
    }

    /// Chances of an ambush (night ambush, wandering bosses): the data's base
    /// numbers, no light, no cap [unverified].
    pub fn ambush(&self) -> Chances {
        self.ambush
    }
}

/// Rolls the surprise of a fight: one draw for the party, then one for the
/// monsters (always two draws, even at 0 or 1); the party result wins a tie
/// [unverified].
pub fn roll(rng: &mut Pcg32, c: Chances) -> Surprise {
    let party = rng.chance(c.party);
    let monsters = rng.chance(c.monsters);
    if party {
        Surprise::Party
    } else if monsters {
        Surprise::Monsters
    } else {
        Surprise::None
    }
}

/// Marks a not-yet-started battle as surprised. For [`Surprise::Party`] the
/// hero lineup is shuffled (Fisher-Yates over the living heroes, one combat
/// draw per swap candidate [design]). Call before the first `advance`
/// (`CompiledScenario::spawn_surprised` does).
pub fn apply(s: &mut BattleState, surprise: Surprise) {
    s.surprise = surprise.code();
    if surprise == Surprise::Party {
        let n = s.line_len[0] as usize;
        for i in (1..n).rev() {
            let j = s.rng.combat.range_i32(0, i as i32) as usize;
            s.line[0].swap(i, j);
        }
    }
}

/// True when the retreat action must be hidden: the party is surprised and no
/// round has finished yet [wiki: no escape on the first turn].
pub fn blocks_retreat(s: &BattleState) -> bool {
    Surprise::from_code(s.surprise) == Surprise::Party && s.round <= 1
}

/// Starts a battle with the given surprise and advances it to the first hero
/// decision (the surprised variant of `CompiledScenario::spawn`).
pub fn spawn(
    c: &Content,
    template: &BattleState,
    seed: crate::rng::Seed,
    surprise: Surprise,
) -> BattleState {
    let mut s = *template;
    s.rng = crate::rng::Streams::from_seed(seed);
    apply(&mut s, surprise);
    sim::advance(c, &mut s);
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use dd_data::Diagnostics;

    /// Invented numbers shaped like the wiki page, not the install's.
    pub(crate) const RULES: &str = r#"{
      "surprise_corridor_party_base_chance": 0.10, "surprise_corridor_monsters_base_chance": 0.10,
      "surprise_room_party_base_chance": 0.10, "surprise_room_monsters_base_chance": 0.10,
      "surprise_known_corridor_party_base_chance": 0.0, "surprise_known_corridor_monsters_base_chance": 0.25,
      "surprise_known_room_party_base_chance": 0.0, "surprise_known_room_monsters_base_chance": 0.25,
      "surprise_max_party_surprised_chance": 0.65, "surprise_max_monsters_surprised_chance": 0.65,
      "surprise_ambush_party_base_chance": 1.0, "surprise_ambush_monsters_base_chance": 0.0,
      "darkness": {"lowest_excluded": true, "range_table": [
        {"range": {"lower": 75, "upper": 1e9}, "value": {"heroes_surprised_increase": 0, "monsters_surprised_increase": 15}},
        {"range": {"lower": 25, "upper": 75}, "value": {"heroes_surprised_increase": 15, "monsters_surprised_increase": 10}},
        {"range": {"lower": 0, "upper": 25}, "value": {"heroes_surprised_increase": 30, "monsters_surprised_increase": 0}},
        {"range": {"lower": -1e9, "upper": 0}, "value": {"heroes_surprised_increase": 80}}
      ]}
    }"#;

    pub(crate) fn rules() -> SurpriseRules {
        let mut d = Diagnostics::new();
        let r = dd_data::rules::parse_rules(RULES, &mut d).unwrap();
        SurpriseRules::from_rules(&r, SurpriseUnits::default()).unwrap()
    }

    #[test]
    fn chances_follow_base_light_and_cap() {
        let r = rules();
        let c = |k, t| r.chances(Place::Room, k, t).unwrap();
        // Bright, unscouted: base 10% + light 0 / 15.
        let a = c(Knowledge::Unscouted, Some(100));
        assert!((a.party - 0.10).abs() < 1e-6 && (a.monsters - 0.25).abs() < 1e-6);
        // Dim: 10% + 30%.
        let b = c(Knowledge::Unscouted, Some(10));
        assert!((b.party - 0.40).abs() < 1e-6 && (b.monsters - 0.10).abs() < 1e-6);
        // Scouted: the party cannot be surprised even at 10 torch.
        let s = c(Knowledge::Scouted, Some(10));
        assert_eq!(s.party, 0.0);
        assert!((s.monsters - 0.25).abs() < 1e-6);
        // Unknown torch: base only.
        let u = c(Knowledge::Unscouted, None);
        assert!((u.party - 0.10).abs() < 1e-6 && (u.monsters - 0.10).abs() < 1e-6);
        // The darkest band has no monsters column: not usable, not read as 0.
        assert_eq!(
            r.chances(Place::Room, Knowledge::Unscouted, Some(0)),
            Err(SurpriseError::NoLightBand(0))
        );
        assert_eq!(
            r.ambush(),
            Chances {
                party: 1.0,
                monsters: 0.0
            }
        );
    }

    #[test]
    fn cap_applies() {
        let mut d = Diagnostics::new();
        let text = RULES.replace(
            "\"heroes_surprised_increase\": 30",
            "\"heroes_surprised_increase\": 90",
        );
        let r = dd_data::rules::parse_rules(&text, &mut d).unwrap();
        let r = SurpriseRules::from_rules(&r, SurpriseUnits::default()).unwrap();
        let c = r
            .chances(Place::Corridor, Knowledge::Unscouted, Some(10))
            .unwrap();
        assert!((c.party - 0.65).abs() < 1e-6, "{c:?}");
    }

    #[test]
    fn missing_or_out_of_range_keys_are_errors() {
        let mut d = Diagnostics::new();
        let text = RULES.replace("\"surprise_ambush_party_base_chance\": 1.0,", "");
        let r = dd_data::rules::parse_rules(&text, &mut d).unwrap();
        assert_eq!(
            SurpriseRules::from_rules(&r, SurpriseUnits::default()),
            Err(SurpriseError::MissingKeys(vec![
                "surprise_ambush_party_base_chance".into()
            ]))
        );
        // Percent values read as fractions are out of range, not clamped.
        let text = RULES.replace(
            "\"surprise_room_party_base_chance\": 0.10",
            "\"surprise_room_party_base_chance\": 10",
        );
        let r = dd_data::rules::parse_rules(&text, &mut d).unwrap();
        assert_eq!(
            SurpriseRules::from_rules(&r, SurpriseUnits::default()),
            Err(SurpriseError::OutOfRange(
                "surprise_room_party_base_chance".into()
            ))
        );
    }

    #[test]
    fn roll_draws_twice_and_party_wins() {
        let mut a = Pcg32::new(7, 1);
        let mut b = Pcg32::new(7, 1);
        let out = roll(
            &mut a,
            Chances {
                party: 1.0,
                monsters: 1.0,
            },
        );
        assert_eq!(out, Surprise::Party);
        b.next_u32();
        b.next_u32();
        assert_eq!(a.next_u32(), b.next_u32(), "exactly two draws");
        assert_eq!(
            roll(
                &mut a,
                Chances {
                    party: 0.0,
                    monsters: 1.0
                }
            ),
            Surprise::Monsters
        );
        assert_eq!(roll(&mut a, Chances::default()), Surprise::None);
    }

    #[test]
    fn code_round_trip() {
        for s in [Surprise::None, Surprise::Party, Surprise::Monsters] {
            assert_eq!(Surprise::from_code(s.code()), s);
        }
        assert_eq!(Surprise::from_code(99), Surprise::None);
    }
}
