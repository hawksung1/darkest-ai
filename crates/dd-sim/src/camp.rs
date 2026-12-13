//! Camp hunger and meal model (rules-coverage backlog item 8).
//!
//! Source: wiki Camping page (retrieved 2026-12-11 [wiki]): food is spent per
//! party; Starve 0 food, each hero takes 20% damage and +15 stress; Half 2
//! food, no effect; Full 4 food, each hero heals 10%; Feast 8 food, heals 25%
//! and -10 stress; each dead party member cuts every tier's cost by a quarter
//! (3 heroes: Feast costs 6). `shared/rules.json` `meals_table` rows (`type`,
//! `rations_per`, `healing`, `stress`) are the data form [data]; the table is
//! parsed by `dd-data` and read here, nothing is defaulted: a row with an
//! absent field is rejected and listed.
//!
//! Unverified readings: `rations_per` is the party cost at a full party of 4
//! (matches the wiki numbers); the cost for fewer living heroes is
//! `rations * alive / 4` rounded by [`CostRounding`] (wiki gives only whole
//! examples); `healing` is a signed fraction of max HP (negative = starvation
//! damage) rounded to nearest; `stress` is applied as stored (positive adds,
//! negative relieves; a sign convention check is a user-PC item); starvation
//! may or may not kill (`starvation_can_kill`, default false: HP stays at
//! least 1; the wiki does not say). Stress Fasting, Tapeworm, afflicted heroes
//! refusing food and camping skills are not modelled.

use dd_data::rules::Rules;

/// Rounding of the scaled food cost [unverified].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CostRounding {
    /// Round up (never under-provision).
    #[default]
    Up,
    /// Round to nearest, halves up.
    Nearest,
    /// Round down.
    Down,
}

/// Camp knobs that are our choices, not data.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CampRules {
    /// Party size the table's costs are written for.
    pub full_party: u8,
    /// Cost rounding.
    pub rounding: CostRounding,
    /// Starvation damage may reduce a hero to 0 HP [unverified].
    pub starvation_can_kill: bool,
    /// Highest stress a meal can leave (`SimRules::max_stress`).
    pub max_stress: i16,
}

impl Default for CampRules {
    fn default() -> Self {
        CampRules {
            full_party: 4,
            rounding: CostRounding::Up,
            starvation_can_kill: false,
            max_stress: 200,
        }
    }
}

/// One meal tier.
#[derive(Debug, Clone, PartialEq)]
pub struct MealRow {
    /// `type` (the game's id, for example the starving tier).
    pub kind: String,
    /// `rations_per`: party cost at a full party.
    pub rations: f32,
    /// `healing`: fraction of max HP, negative = damage.
    pub healing: f32,
    /// `stress` delta.
    pub stress: f32,
}

/// The parsed meal table.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MealTable {
    /// Usable rows in file order.
    pub rows: Vec<MealRow>,
    /// Rows rejected for an absent field (index and field).
    pub rejected: Vec<(usize, &'static str)>,
}

impl MealTable {
    /// Reads `meals_table`.
    pub fn from_rules(r: &Rules) -> Self {
        let mut t = MealTable::default();
        for (i, m) in r.meals_table.iter().enumerate() {
            let (Some(kind), Some(rations), Some(healing), Some(stress)) =
                (m.kind.clone(), m.rations_per, m.healing, m.stress)
            else {
                let field = if m.kind.is_none() {
                    "type"
                } else if m.rations_per.is_none() {
                    "rations_per"
                } else if m.healing.is_none() {
                    "healing"
                } else {
                    "stress"
                };
                t.rejected.push((i, field));
                continue;
            };
            t.rows.push(MealRow {
                kind,
                rations: rations as f32,
                healing: healing as f32,
                stress: stress as f32,
            });
        }
        t
    }

    /// A row by its `type`.
    pub fn row(&self, kind: &str) -> Option<&MealRow> {
        self.rows.iter().find(|m| m.kind == kind)
    }
}

/// Food needed for a meal with `alive` living heroes.
pub fn meal_cost(row: &MealRow, alive: u8, rules: &CampRules) -> u32 {
    let full = f32::from(rules.full_party.max(1));
    let x = row.rations * f32::from(alive.min(rules.full_party)) / full;
    (match rules.rounding {
        CostRounding::Up => (x - 1e-4).ceil(),
        CostRounding::Nearest => (x + 0.5 - 1e-4).floor(),
        CostRounding::Down => (x + 1e-4).floor(),
    })
    .max(0.0) as u32
}

/// A hero at camp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CampHero {
    /// Current HP.
    pub hp: i16,
    /// Max HP.
    pub max_hp: i16,
    /// Stress.
    pub stress: i16,
    /// Dead heroes are skipped and cut the cost.
    pub alive: bool,
}

/// What a meal did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MealOutcome {
    /// Food spent.
    pub food: u32,
    /// Heroes that died of starvation (only with `starvation_can_kill`).
    pub deaths: u8,
}

/// Why a meal could not be eaten.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MealError {
    /// Not enough food.
    NotEnoughFood {
        /// Needed.
        needed: u32,
        /// Held.
        have: u32,
    },
}

/// Eats `row` with the given food: spends it and applies healing and stress to
/// every living hero. Nothing changes on error. A tier with cost 0 never fails.
pub fn eat(
    row: &MealRow,
    heroes: &mut [CampHero],
    food: &mut u32,
    rules: &CampRules,
) -> Result<MealOutcome, MealError> {
    let alive = heroes.iter().filter(|h| h.alive).count().min(255) as u8;
    let cost = meal_cost(row, alive, rules);
    if cost > *food {
        return Err(MealError::NotEnoughFood {
            needed: cost,
            have: *food,
        });
    }
    *food -= cost;
    let mut out = MealOutcome {
        food: cost,
        deaths: 0,
    };
    for h in heroes.iter_mut().filter(|h| h.alive) {
        let delta = (row.healing * f32::from(h.max_hp)).round() as i16;
        let mut hp = h.hp.saturating_add(delta).min(h.max_hp);
        if hp <= 0 {
            if rules.starvation_can_kill {
                h.alive = false;
                out.deaths += 1;
                hp = 0;
            } else {
                hp = 1;
            }
        }
        h.hp = hp;
        h.stress = h
            .stress
            .saturating_add(row.stress.round() as i16)
            .clamp(0, rules.max_stress);
    }
    Ok(out)
}

/// The tier with the highest healing the food covers; ties go to the cheaper
/// one. `None` if the table is empty. Starvation (cost 0) is a valid answer
/// when nothing else is affordable only if its row exists.
pub fn best_affordable<'a>(
    table: &'a MealTable,
    alive: u8,
    food: u32,
    rules: &CampRules,
) -> Option<&'a MealRow> {
    table
        .rows
        .iter()
        .filter(|m| meal_cost(m, alive, rules) <= food)
        .max_by(|a, b| {
            a.healing
                .total_cmp(&b.healing)
                .then(b.stress.total_cmp(&a.stress))
                .then(meal_cost(b, alive, rules).cmp(&meal_cost(a, alive, rules)))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use dd_data::Diagnostics;

    /// Invented ids; numbers copy the wiki's tiers.
    const RULES: &str = r#"{"meals_table": [
      {"type": "syn_starve", "rations_per": 0, "healing": -0.2, "stress": 15},
      {"type": "syn_half", "rations_per": 2, "healing": 0, "stress": 0},
      {"type": "syn_full", "rations_per": 4, "healing": 0.1, "stress": 0},
      {"type": "syn_feast", "rations_per": 8, "healing": 0.25, "stress": -10},
      {"type": "syn_broken", "rations_per": 3, "healing": 0.1}
    ]}"#;

    fn table() -> MealTable {
        let mut d = Diagnostics::new();
        MealTable::from_rules(&dd_data::rules::parse_rules(RULES, &mut d).unwrap())
    }

    fn party(n: usize) -> Vec<CampHero> {
        (0..n)
            .map(|i| CampHero {
                hp: 20 + i as i16,
                max_hp: 40,
                stress: 30,
                alive: true,
            })
            .collect()
    }

    #[test]
    fn table_rejects_incomplete_rows_without_defaults() {
        let t = table();
        assert_eq!(t.rows.len(), 4);
        assert_eq!(t.rejected, [(4, "stress")]);
        assert!(t.row("syn_feast").is_some());
    }

    #[test]
    fn dead_heroes_cut_cost_by_a_quarter() {
        let t = table();
        let r = CampRules::default();
        let feast = t.row("syn_feast").unwrap();
        assert_eq!(meal_cost(feast, 4, &r), 8);
        assert_eq!(meal_cost(feast, 3, &r), 6, "wiki example");
        assert_eq!(meal_cost(feast, 2, &r), 4);
        let half = t.row("syn_half").unwrap();
        assert_eq!(meal_cost(half, 3, &r), 2, "1.5 rounds up");
        let down = CampRules {
            rounding: CostRounding::Down,
            ..r
        };
        assert_eq!(meal_cost(half, 3, &down), 1);
        assert_eq!(meal_cost(t.row("syn_starve").unwrap(), 4, &r), 0);
    }

    #[test]
    fn feast_heals_relieves_and_spends_food() {
        let t = table();
        let mut p = party(4);
        let mut food = 10;
        let out = eat(
            t.row("syn_feast").unwrap(),
            &mut p,
            &mut food,
            &CampRules::default(),
        )
        .unwrap();
        assert_eq!((out.food, food), (8, 2));
        assert_eq!(p[0].hp, 30, "20 + 25% of 40");
        assert_eq!(p[0].stress, 20);
    }

    #[test]
    fn not_enough_food_changes_nothing() {
        let t = table();
        let mut p = party(4);
        let before = p.clone();
        let mut food = 7;
        let e = eat(
            t.row("syn_feast").unwrap(),
            &mut p,
            &mut food,
            &CampRules::default(),
        );
        assert_eq!(e, Err(MealError::NotEnoughFood { needed: 8, have: 7 }));
        assert_eq!((p, food), (before, 7));
    }

    #[test]
    fn starvation_hurts_and_only_kills_when_allowed() {
        let t = table();
        let starve = t.row("syn_starve").unwrap();
        let mut p = party(2);
        p[0].hp = 5;
        let mut food = 0;
        let o = eat(starve, &mut p, &mut food, &CampRules::default()).unwrap();
        assert_eq!((p[0].hp, p[0].stress, o.deaths), (1, 45, 0));
        assert_eq!(p[1].hp, 21 - 8);
        let mut p = party(2);
        p[0].hp = 5;
        let lethal = CampRules {
            starvation_can_kill: true,
            ..CampRules::default()
        };
        let o = eat(starve, &mut p, &mut food, &lethal).unwrap();
        assert_eq!((o.deaths, p[0].alive, p[0].hp), (1, false, 0));
    }

    #[test]
    fn dead_heroes_are_untouched_and_best_meal_follows_food() {
        let t = table();
        let r = CampRules::default();
        let mut p = party(4);
        p[3].alive = false;
        let before = p[3];
        let mut food = 6;
        eat(t.row("syn_feast").unwrap(), &mut p, &mut food, &r).unwrap();
        assert_eq!((p[3], food), (before, 0));
        assert_eq!(best_affordable(&t, 4, 8, &r).unwrap().kind, "syn_feast");
        assert_eq!(best_affordable(&t, 4, 7, &r).unwrap().kind, "syn_full");
        assert_eq!(best_affordable(&t, 3, 6, &r).unwrap().kind, "syn_feast");
        assert_eq!(best_affordable(&t, 4, 1, &r).unwrap().kind, "syn_starve");
    }
}
