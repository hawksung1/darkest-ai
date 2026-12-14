//! Party legality, enumeration and trinket assignment for the `prep` module
//! (planner.md 5.2, A3). Pure functions over plain data, no I/O.
//!
//! Legality is the point of this file. A hero is **never** in a legal party
//! when the hero is in treatment, is below or above the quest's level
//! bracket, or when the quest needs a trinket class the party cannot field.
//! Every hero field that was not read is `None` and makes the hero ineligible
//! ([`HeroExclusion::Unread`]): legality cannot be proven from a guess
//! (rule 3).
//!
//! Sources and tags: trinket class restrictions (`hero_class_requirements`,
//! empty = any class) and the buff library are measured install schema
//! (`docs/research/trinket-format.md`). The level bracket numbers are **not**
//! in this crate: a quest carries its own [`LevelBracket`] (data, not yet
//! loaded; the wiki figures in rules-coverage are second-hand and unverified).
//! A hero below the minimum is excluded too, conservatively: the "20 stress
//! per level gap" rule is [unverified], so the planner does not rely on it.
//! "A quest requires a trinket class" has no DD1 source known to this repo; it
//! is a hook for quest data ([`QuestInfo::required_trinket_classes`]). It is
//! `None` (unread, blocks the quest) until the data is read. `Some(vec![])`
//! ("no requirement") may only be set from an explicit sourced decision
//! recorded in the decision log (for example "DD1 quests carry no
//! trinket-class requirement"), never as a default.

use std::collections::BTreeMap;

use dd_sim::content::{StatKind, TrinketEffects};

use crate::provision::QuestLength;

/// Heroes in a full party.
pub const PARTY_SIZE_MAX: usize = 4;
/// Trinket slots per hero (planner.md 5.2; [unverified] in the repo data).
pub const TRINKET_SLOTS: usize = 2;

/// One roster hero as the planner needs it. `None` = not read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HeroInfo {
    /// Stable hero id (save guid or a fixture name).
    pub id: String,
    /// Class id.
    pub class: Option<String>,
    /// Resolve level.
    pub level: Option<u8>,
    /// In Abbey, Tavern or Sanitarium treatment (unavailable).
    pub in_treatment: Option<bool>,
    /// Current stress.
    pub stress: Option<u16>,
    /// Trinket ids currently equipped.
    pub equipped: Option<Vec<String>>,
    /// Launch-rank masks of the equipped combat skills (bit 0 = rank 1, the
    /// same as `dd_sim::content::SkillDef::launch`).
    pub skill_launch_masks: Option<Vec<u8>>,
}

impl HeroInfo {
    /// Fraction of the equipped combat skills that can be launched from
    /// `rank` (1-4); `None` when the skills were not read or `rank` is not a
    /// party rank (0 or above 8 would overflow the mask shift).
    pub fn rank_fit(&self, rank: usize) -> Option<f64> {
        if !(1..=8).contains(&rank) {
            return None;
        }
        let masks = self.skill_launch_masks.as_ref()?;
        if masks.is_empty() {
            return Some(0.0);
        }
        let bit = 1u8 << (rank - 1);
        let usable = masks.iter().filter(|m| **m & bit != 0).count();
        Some(usable as f64 / masks.len() as f64)
    }
}

/// Hero levels a quest accepts, both ends inclusive. Data, never a default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LevelBracket {
    /// Lowest accepted level.
    pub min_level: u8,
    /// Highest accepted level.
    pub max_level: u8,
}

/// A quest on offer. `None` = not read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct QuestInfo {
    /// Quest id.
    pub id: String,
    /// Expedition length.
    pub length: Option<QuestLength>,
    /// Accepted hero levels.
    pub bracket: Option<LevelBracket>,
    /// Class ids of trinkets the party must be able to field: for each class
    /// a party hero of that class must carry (or be able to equip from the
    /// stash) a trinket restricted to that class. `Some(vec![])` = no
    /// requirement, to be set only from a sourced, logged decision; `None` =
    /// not read.
    pub required_trinket_classes: Option<Vec<String>>,
    /// Caller-normalised worth of the quest (reward or campaign priority);
    /// same unit as the other utility terms. `None` blocks the quest.
    pub value: Option<f64>,
}

/// Why a hero cannot go on a quest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeroExclusion {
    /// The hero is in treatment.
    InTreatment,
    /// Above the bracket.
    OverBracket {
        /// Hero level.
        level: u8,
        /// Highest accepted level.
        max: u8,
    },
    /// Below the bracket.
    UnderBracket {
        /// Hero level.
        level: u8,
        /// Lowest accepted level.
        min: u8,
    },
    /// A field needed to prove legality was not read (field name).
    Unread(&'static str),
}

/// Why a quest cannot be prepared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestBlock {
    /// A quest or world field was not read (name).
    Unread(&'static str),
    /// No hero is eligible.
    NoEligibleHero,
    /// The listed trinket class cannot be fielded by any party.
    RequirementUnmet(String),
    /// The quest value was read but is negative or not finite.
    InvalidValue,
    /// More ordered parties than the enumeration cap allows.
    SpaceTooLarge,
}

/// A trinket as the planner knows it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrinketFact {
    /// Classes that may equip it (empty = any).
    pub classes: Vec<String>,
    /// Worth of its effect; `None` = effect not resolved (never a default).
    pub rating: Option<f64>,
}

/// Trinkets by id.
pub type TrinketBook = BTreeMap<String, TrinketFact>;

impl TrinketFact {
    /// Whether a hero of `class` may equip it.
    pub fn fits(&self, class: &str) -> bool {
        self.classes.is_empty() || self.classes.iter().any(|c| c == class)
    }

    /// Rates a trinket from the simulator's compiled effects. `None` when
    /// the effects are not fully resolved, or when any stat change is
    /// conditional (`stress_above`): a partial sum would be a guess.
    /// `weight` maps a stat to its worth (placeholder policy, caller-owned).
    pub fn rating_from_effects(
        effects: &TrinketEffects,
        weight: impl Fn(StatKind) -> f64,
        max_hp_weight: f64,
    ) -> Option<f64> {
        if !effects.unresolved.is_empty() || effects.deltas.iter().any(|d| d.stress_above.is_some())
        {
            return None;
        }
        let mut r = f64::from(effects.max_hp) * max_hp_weight;
        for d in &effects.deltas {
            r += weight(d.stat) * f64::from(d.amount);
        }
        r.is_finite().then_some(r)
    }
}

/// Whether `hero` may go on `quest`. Order: unread fields first, then
/// treatment, then the bracket.
pub fn hero_eligibility(hero: &HeroInfo, quest: &QuestInfo) -> Result<(), HeroExclusion> {
    let in_treatment = hero
        .in_treatment
        .ok_or(HeroExclusion::Unread("hero.in_treatment"))?;
    let level = hero.level.ok_or(HeroExclusion::Unread("hero.level"))?;
    if hero.class.is_none() {
        return Err(HeroExclusion::Unread("hero.class"));
    }
    if hero.stress.is_none() {
        return Err(HeroExclusion::Unread("hero.stress"));
    }
    if hero.equipped.is_none() {
        return Err(HeroExclusion::Unread("hero.equipped"));
    }
    if hero.skill_launch_masks.is_none() {
        return Err(HeroExclusion::Unread("hero.skill_launch_masks"));
    }
    if in_treatment {
        return Err(HeroExclusion::InTreatment);
    }
    let b = quest
        .bracket
        .ok_or(HeroExclusion::Unread("quest.bracket"))?;
    if level > b.max_level {
        return Err(HeroExclusion::OverBracket {
            level,
            max: b.max_level,
        });
    }
    if level < b.min_level {
        return Err(HeroExclusion::UnderBracket {
            level,
            min: b.min_level,
        });
    }
    Ok(())
}

/// Trinkets to add to each party hero (by slot order) from the stash.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrinketPlan {
    /// Per party slot: trinket ids to equip (fills free slots only; nothing
    /// already equipped is removed).
    pub equips: Vec<Vec<String>>,
    /// Sum of the ratings of the equips (rated trinkets only).
    pub rating: f64,
}

/// Reserves trinkets for the required classes, then (when `fill`) fills the
/// free slots with the best rated compatible stash trinkets. `None` when a
/// required class cannot be fielded (the party is illegal). Greedy: a
/// requirement it fails to satisfy this way makes the party illegal even if a
/// cleverer assignment exists (conservative).
pub fn plan_trinkets(
    party: &[&HeroInfo],
    required: &[String],
    book: &TrinketBook,
    stash: &[String],
    fill: bool,
) -> Option<TrinketPlan> {
    let mut free: Vec<usize> = party
        .iter()
        .map(|h| TRINKET_SLOTS.saturating_sub(h.equipped.as_ref().map_or(TRINKET_SLOTS, Vec::len)))
        .collect();
    let mut used = vec![false; stash.len()];
    let mut equips: Vec<Vec<String>> = vec![Vec::new(); party.len()];
    let mut rating = 0.0;

    for class in required {
        let class = class.as_str();
        // Already fielded: a hero of the class carries a trinket restricted
        // to it. An equipped trinket not in the book is unknown, not a match.
        let carried = party.iter().any(|h| {
            h.class.as_deref() == Some(class)
                && h.equipped.iter().flatten().any(|t| {
                    book.get(t)
                        .is_some_and(|f| f.classes.iter().any(|c| c == class))
                })
        });
        if carried {
            continue;
        }
        let mut done = false;
        'heroes: for (hi, h) in party.iter().enumerate() {
            if h.class.as_deref() != Some(class) || free[hi] == 0 {
                continue;
            }
            for (si, t) in stash.iter().enumerate() {
                if used[si] {
                    continue;
                }
                if let Some(f) = book.get(t)
                    && f.classes.iter().any(|c| c == class)
                {
                    used[si] = true;
                    free[hi] -= 1;
                    equips[hi].push(t.clone());
                    // An unrated reserved trinket adds nothing to the sum (never a 0 guess
                    // standing for a rating).
                    if let Some(r) = f.rating {
                        rating += r;
                    }
                    done = true;
                    break 'heroes;
                }
            }
        }
        if !done {
            return None;
        }
    }

    if fill {
        loop {
            // Best (rating, then stash order, then hero order) assignment.
            let mut best: Option<(f64, usize, usize)> = None;
            for (si, t) in stash.iter().enumerate() {
                if used[si] {
                    continue;
                }
                let Some(r) = book.get(t).and_then(|f| f.rating.map(|r| (f, r))) else {
                    continue;
                };
                if r.1 <= 0.0 {
                    continue;
                }
                for (hi, h) in party.iter().enumerate() {
                    let Some(class) = h.class.as_deref() else {
                        continue;
                    };
                    if free[hi] == 0 || !r.0.fits(class) {
                        continue;
                    }
                    if best.is_none_or(|b| r.1 > b.0) {
                        best = Some((r.1, si, hi));
                    }
                }
            }
            let Some((r, si, hi)) = best else { break };
            used[si] = true;
            free[hi] -= 1;
            equips[hi].push(stash[si].clone());
            rating += r;
        }
    }
    Some(TrinketPlan { equips, rating })
}

/// Why a proposed party is not legal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PartyIllegal {
    /// No hero, or more than four.
    BadSize,
    /// The same hero twice.
    Duplicate,
    /// A member is excluded (hero id, reason).
    Member(String, HeroExclusion),
    /// A required trinket class cannot be fielded.
    Requirement,
}

/// The legality predicate for an ordered party (front to back). This is the
/// single definition used by enumeration and by the tests.
pub fn party_is_legal(
    party: &[&HeroInfo],
    quest: &QuestInfo,
    book: &TrinketBook,
    stash: &[String],
) -> Result<(), PartyIllegal> {
    if party.is_empty() || party.len() > PARTY_SIZE_MAX {
        return Err(PartyIllegal::BadSize);
    }
    for (i, h) in party.iter().enumerate() {
        if party[..i].iter().any(|o| o.id == h.id) {
            return Err(PartyIllegal::Duplicate);
        }
        hero_eligibility(h, quest).map_err(|e| PartyIllegal::Member(h.id.clone(), e))?;
    }
    let required = quest.required_trinket_classes.as_deref().unwrap_or(&[]);
    // `None` (unread) is not "no requirement".
    if quest.required_trinket_classes.is_none()
        || plan_trinkets(party, required, book, stash, false).is_none()
    {
        return Err(PartyIllegal::Requirement);
    }
    Ok(())
}

/// Number of ordered selections of `k` from `n` (`n!/(n-k)!`), saturating.
pub fn ordered_count(n: usize, k: usize) -> u128 {
    if k > n {
        return 0;
    }
    (n - k + 1..=n).fold(1u128, |a, x| a.saturating_mul(x as u128))
}

/// Calls `f` with every ordered selection of `k` indices out of `0..n`, in
/// lexicographic order.
pub fn for_each_ordered(n: usize, k: usize, f: &mut dyn FnMut(&[usize])) {
    fn go(
        n: usize,
        k: usize,
        cur: &mut Vec<usize>,
        used: &mut [bool],
        f: &mut dyn FnMut(&[usize]),
    ) {
        if cur.len() == k {
            f(cur);
            return;
        }
        for i in 0..n {
            if used[i] {
                continue;
            }
            used[i] = true;
            cur.push(i);
            go(n, k, cur, used, f);
            cur.pop();
            used[i] = false;
        }
    }
    if k == 0 || k > n {
        return;
    }
    go(n, k, &mut Vec::with_capacity(k), &mut vec![false; n], f);
}

#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;

    pub fn hero(id: &str, class: &str, level: u8, stress: u16, masks: &[u8]) -> HeroInfo {
        HeroInfo {
            id: id.into(),
            class: Some(class.into()),
            level: Some(level),
            in_treatment: Some(false),
            stress: Some(stress),
            equipped: Some(vec![]),
            skill_launch_masks: Some(masks.to_vec()),
        }
    }

    pub fn quest(id: &str, min: u8, max: u8) -> QuestInfo {
        QuestInfo {
            id: id.into(),
            length: Some(QuestLength::Medium),
            bracket: Some(LevelBracket {
                min_level: min,
                max_level: max,
            }),
            required_trinket_classes: Some(vec![]),
            value: Some(1.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;

    fn book() -> TrinketBook {
        let mut b = TrinketBook::new();
        b.insert(
            "crusader_charm".into(),
            TrinketFact {
                classes: vec!["crusader".into()],
                rating: Some(2.0),
            },
        );
        b.insert(
            "any_ring".into(),
            TrinketFact {
                classes: vec![],
                rating: Some(1.0),
            },
        );
        b.insert(
            "mystery".into(),
            TrinketFact {
                classes: vec![],
                rating: None,
            },
        );
        b
    }

    #[test]
    fn rank_fit_counts_launchable_skills() {
        let h = hero("a", "crusader", 3, 0, &[0b0011, 0b0001, 0b1100, 0b0110]);
        assert_eq!(h.rank_fit(1), Some(0.5));
        assert_eq!(h.rank_fit(2), Some(0.5));
        assert_eq!(h.rank_fit(3), Some(0.5));
        assert_eq!(h.rank_fit(4), Some(0.25));
        assert_eq!(h.rank_fit(0), None);
        assert_eq!(h.rank_fit(9), None);
        assert!(h.rank_fit(8).is_some());
        let mut u = h;
        u.skill_launch_masks = None;
        assert_eq!(u.rank_fit(1), None);
    }

    #[test]
    fn treatment_bracket_and_unread_exclude() {
        let q = quest("q", 3, 4);
        let ok = hero("ok", "crusader", 3, 0, &[1]);
        assert_eq!(hero_eligibility(&ok, &q), Ok(()));
        let mut t = ok.clone();
        t.in_treatment = Some(true);
        assert_eq!(hero_eligibility(&t, &q), Err(HeroExclusion::InTreatment));
        let over = hero("o", "crusader", 5, 0, &[1]);
        assert_eq!(
            hero_eligibility(&over, &q),
            Err(HeroExclusion::OverBracket { level: 5, max: 4 })
        );
        let under = hero("u", "crusader", 1, 0, &[1]);
        assert_eq!(
            hero_eligibility(&under, &q),
            Err(HeroExclusion::UnderBracket { level: 1, min: 3 })
        );
        for (field, f) in [
            (
                "hero.in_treatment",
                (|h: &mut HeroInfo| h.in_treatment = None) as fn(&mut HeroInfo),
            ),
            ("hero.level", |h| h.level = None),
            ("hero.class", |h| h.class = None),
            ("hero.stress", |h| h.stress = None),
            ("hero.equipped", |h| h.equipped = None),
            ("hero.skill_launch_masks", |h| h.skill_launch_masks = None),
        ] {
            let mut h = ok.clone();
            f(&mut h);
            assert_eq!(hero_eligibility(&h, &q), Err(HeroExclusion::Unread(field)));
        }
        let mut qb = q.clone();
        qb.bracket = None;
        assert_eq!(
            hero_eligibility(&ok, &qb),
            Err(HeroExclusion::Unread("quest.bracket"))
        );
    }

    #[test]
    fn party_legality_rejects_each_violation() {
        let q = quest("q", 1, 6);
        let a = hero("a", "crusader", 3, 0, &[1]);
        let b = hero("b", "vestal", 3, 0, &[2]);
        let bk = book();
        assert_eq!(party_is_legal(&[&a, &b], &q, &bk, &[]), Ok(()));
        assert_eq!(
            party_is_legal(&[], &q, &bk, &[]),
            Err(PartyIllegal::BadSize)
        );
        assert_eq!(
            party_is_legal(&[&a, &a], &q, &bk, &[]),
            Err(PartyIllegal::Duplicate)
        );
        let mut t = b.clone();
        t.in_treatment = Some(true);
        assert!(matches!(
            party_is_legal(&[&a, &t], &q, &bk, &[]),
            Err(PartyIllegal::Member(id, HeroExclusion::InTreatment)) if id == "b"
        ));
        let mut qr = q.clone();
        qr.required_trinket_classes = Some(vec!["crusader".into()]);
        // Required class, no trinket anywhere.
        assert_eq!(
            party_is_legal(&[&a, &b], &qr, &bk, &[]),
            Err(PartyIllegal::Requirement)
        );
        // Stash has it but the crusader is not in the party.
        let stash = vec!["crusader_charm".to_string()];
        assert_eq!(
            party_is_legal(&[&b], &qr, &bk, &stash),
            Err(PartyIllegal::Requirement)
        );
        // Crusader present and can equip it.
        assert_eq!(party_is_legal(&[&a, &b], &qr, &bk, &stash), Ok(()));
        // Unread requirement is not "none".
        let mut qu = q;
        qu.required_trinket_classes = None;
        assert_eq!(
            party_is_legal(&[&a], &qu, &bk, &stash),
            Err(PartyIllegal::Requirement)
        );
    }

    #[test]
    fn unrated_reserved_trinket_adds_nothing_to_the_rating() {
        let mut qr = quest("q", 1, 6);
        qr.required_trinket_classes = Some(vec!["crusader".into()]);
        let a = hero("a", "crusader", 3, 0, &[1]);
        let mut bk = book();
        bk.insert(
            "crusader_unknown".into(),
            TrinketFact {
                classes: vec!["crusader".into()],
                rating: None,
            },
        );
        let stash = vec!["crusader_unknown".to_string()];
        let p = plan_trinkets(
            &[&a],
            qr.required_trinket_classes.as_deref().unwrap(),
            &bk,
            &stash,
            false,
        )
        .unwrap();
        assert_eq!(p.equips[0], vec!["crusader_unknown".to_string()]);
        assert_eq!(p.rating, 0.0);
    }

    #[test]
    fn required_class_already_carried_needs_no_stash() {
        let mut qr = quest("q", 1, 6);
        qr.required_trinket_classes = Some(vec!["crusader".into()]);
        let mut a = hero("a", "crusader", 3, 0, &[1]);
        a.equipped = Some(vec!["crusader_charm".into()]);
        assert_eq!(party_is_legal(&[&a], &qr, &book(), &[]), Ok(()));
        // An equipped trinket missing from the book is unknown, not a match.
        a.equipped = Some(vec!["unknown_thing".into()]);
        assert_eq!(
            party_is_legal(&[&a], &qr, &book(), &[]),
            Err(PartyIllegal::Requirement)
        );
    }

    #[test]
    fn trinket_fill_uses_only_rated_class_compatible_trinkets() {
        let a = hero("a", "crusader", 3, 0, &[1]);
        let b = hero("b", "vestal", 3, 0, &[1]);
        let stash: Vec<String> = ["crusader_charm", "mystery", "any_ring", "any_ring"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let p = plan_trinkets(&[&a, &b], &[], &book(), &stash, true).unwrap();
        // crusader_charm (2.0) goes to the crusader; the unrated "mystery" is
        // never used; two rings fill the remaining three slots as far as they go.
        assert_eq!(p.equips[0][0], "crusader_charm");
        let all: Vec<&String> = p.equips.iter().flatten().collect();
        assert!(all.iter().all(|t| t.as_str() != "mystery"));
        assert_eq!(all.len(), 3);
        assert!((p.rating - 4.0).abs() < 1e-9);
        // A vestal never gets the crusader trinket.
        assert!(!p.equips[1].iter().any(|t| t == "crusader_charm"));
        // Without fill, nothing is equipped.
        let p0 = plan_trinkets(&[&a, &b], &[], &book(), &stash, false).unwrap();
        assert!(p0.equips.iter().all(Vec::is_empty));
    }

    #[test]
    fn full_slots_take_no_new_trinket() {
        let mut a = hero("a", "crusader", 3, 0, &[1]);
        a.equipped = Some(vec!["x".into(), "y".into()]);
        let stash = vec!["any_ring".to_string()];
        let p = plan_trinkets(&[&a], &[], &book(), &stash, true).unwrap();
        assert!(p.equips[0].is_empty());
    }

    #[test]
    fn rating_from_effects_refuses_unresolved_or_conditional() {
        use dd_sim::content::BuffDelta;
        let mut e = TrinketEffects::default();
        e.deltas.push(BuffDelta {
            stat: StatKind::Acc,
            amount: 0.1,
            stress_above: None,
        });
        e.max_hp = 0.1;
        let r = TrinketFact::rating_from_effects(&e, |_| 10.0, 5.0).unwrap();
        assert!((r - 1.5).abs() < 1e-6);
        let mut cond = e.clone();
        cond.deltas[0].stress_above = Some(50);
        assert_eq!(TrinketFact::rating_from_effects(&cond, |_| 10.0, 5.0), None);
        let mut unres = e;
        unres.unresolved.push("x: buff not modelled".into());
        assert_eq!(
            TrinketFact::rating_from_effects(&unres, |_| 10.0, 5.0),
            None
        );
    }

    #[test]
    fn ordered_enumeration_matches_the_count() {
        for (n, k) in [(4, 4), (5, 3), (6, 4), (3, 4), (0, 2)] {
            let mut seen = 0u128;
            let mut sorted_ok = true;
            for_each_ordered(n, k, &mut |s| {
                seen += 1;
                sorted_ok &= (0..s.len()).all(|i| s[..i].iter().all(|x| *x != s[i]));
            });
            assert_eq!(seen, ordered_count(n, k), "n={n} k={k}");
            assert!(sorted_ok);
        }
    }
}
