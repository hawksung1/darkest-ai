//! Quirk handling for the `town` module (planner.md 5.1, backlog item 15,
//! A4): which quirks a hero carries, which negative ones are worth removing,
//! which positive ones are worth locking, and how much a quirk list changes
//! the worth of a hero or a recruit. Pure functions over plain data, no I/O.
//!
//! **What is sourced and what is caller data.** The quirk *table* (is a quirk
//! positive, how much does it matter) is caller data ([`QuirkBook`]): the
//! repo reads the 213 quirk files for their combat buffs only, and nothing
//! here invents a worth for a quirk id. A quirk id missing from the book, or
//! with an unread field, makes every answer that needs it [`Unresolved`]
//! (rule 3), never a default of zero. The rule *numbers* are in
//! [`QuirkRules`]; [`QuirkRules::wiki_unverified`] holds the second-hand
//! wiki figures (tag [wiki], `docs/research/rules-batch1-curios-town-camp.md`
//! section 2 for the Sanitarium limits, `docs/research/rules-coverage.md`
//! W-Quirks for the 5/5 caps), and a caller may replace any of them.
//!
//! Units: a quirk **value** is the signed change of a hero's usefulness as a
//! fraction of that hero (`-0.3` = a hero with this quirk is worth 30% less,
//! `+0.2` = 20% more). It is a placeholder scale [unverified]; only the sign
//! is checked against the book's `positive` flag.

use std::collections::BTreeMap;

use crate::{Resolved, Unresolved};

/// One quirk of the quirk table. `None` = not read.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct QuirkInfo {
    /// Whether the quirk is positive.
    pub positive: Option<bool>,
    /// Signed worth as a fraction of the hero (see the module docs).
    pub value: Option<f64>,
}

/// Quirk table keyed by internal quirk id (never by displayed text).
pub type QuirkBook = BTreeMap<String, QuirkInfo>;

/// A quirk on a hero.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeroQuirk {
    /// Internal quirk id.
    pub id: String,
    /// Locked (cannot be replaced or removed by the normal means). `None` =
    /// not read.
    pub locked: Option<bool>,
}

/// Quirk numbers. Every field is a rule that the caller states; the wiki
/// constructor is the second-hand default set, tagged [wiki]. Every number
/// here is [unverified] against the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuirkRules {
    /// Most positive quirks a hero can hold (5 [wiki: rules-coverage
    /// W-Quirks] [unverified]; "an 11th replaces a random one" is not
    /// modelled). Not used yet: no rule reads it.
    pub max_positive: u8,
    /// Most negative quirks a hero can hold (5 [wiki] [unverified]). Not
    /// used yet: no rule reads it.
    pub max_negative: u8,
    /// Most locked positive quirks per hero (3 [wiki: Sanitarium] [unverified]).
    pub max_locked_positive: u8,
    /// Negative quirks one treatment session can remove (1 [wiki] [unverified]).
    pub negative_per_session: u8,
    /// Positive quirks one treatment session can lock (1 [wiki] [unverified]).
    pub positive_per_session: u8,
}

impl QuirkRules {
    /// The second-hand wiki figures [wiki], unverified against the game.
    pub fn wiki_unverified() -> Self {
        Self {
            max_positive: 5,
            max_negative: 5,
            max_locked_positive: 3,
            negative_per_session: 1,
            positive_per_session: 1,
        }
    }
}

/// A validated quirk: sign and worth, both read and consistent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Known {
    /// Positive quirk.
    pub positive: bool,
    /// Signed worth (`>= 0` for a positive quirk, `<= 0` for a negative one).
    pub value: f64,
}

/// Looks one quirk up. [`Unresolved::MissingInput`] for an id the book does
/// not have or a field it did not read, [`Unresolved::Unsupported`] for a
/// worth that is not finite or whose sign disagrees with `positive` (the
/// book contradicts itself, so nothing can be concluded from it).
pub fn known(book: &QuirkBook, id: &str) -> Resolved<Known> {
    let info = book.get(id).ok_or(Unresolved::MissingInput("quirk.info"))?;
    let positive = info
        .positive
        .ok_or(Unresolved::MissingInput("quirk.positive"))?;
    let value = info.value.ok_or(Unresolved::MissingInput("quirk.value"))?;
    let sign_ok = if positive { value >= 0.0 } else { value <= 0.0 };
    if !value.is_finite() || !sign_ok {
        return Err(Unresolved::Unsupported("quirk value contradicts its sign"));
    }
    Ok(Known { positive, value })
}

/// Counts and total worth of one hero's quirk list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuirkSummary {
    /// Positive quirks held.
    pub positive: u8,
    /// Negative quirks held.
    pub negative: u8,
    /// Locked positive quirks.
    pub locked_positive: u8,
    /// Locked negative quirks.
    pub locked_negative: u8,
    /// Sum of the signed worths.
    pub value: f64,
}

/// One quirk of a list with its validated data and lock state.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Quirk id.
    pub id: String,
    /// Sign and worth.
    pub known: Known,
    /// Locked.
    pub locked: bool,
}

/// Validates a whole list: every id must be in the book with all fields
/// read, and every `locked` must be read. One bad entry makes the list
/// unresolved: a partial sum would be a guess.
pub fn entries(quirks: &[HeroQuirk], book: &QuirkBook) -> Resolved<Vec<Entry>> {
    quirks
        .iter()
        .map(|q| {
            Ok(Entry {
                id: q.id.clone(),
                known: known(book, &q.id)?,
                locked: q.locked.ok_or(Unresolved::MissingInput("quirk.locked"))?,
            })
        })
        .collect()
}

/// Summary of a validated list.
pub fn summarize(list: &[Entry]) -> QuirkSummary {
    let count = |pos: bool, locked: bool| {
        list.iter()
            .filter(|e| e.known.positive == pos && e.locked == locked)
            .count()
            .min(usize::from(u8::MAX)) as u8
    };
    let positive_locked = count(true, true);
    let negative_locked = count(false, true);
    QuirkSummary {
        positive: count(true, false).saturating_add(positive_locked),
        negative: count(false, false).saturating_add(negative_locked),
        locked_positive: positive_locked,
        locked_negative: negative_locked,
        value: list.iter().map(|e| e.known.value).sum(),
    }
}

/// Worth of a hero (or a recruit) with these quirks, relative to the base
/// worth: `base * (1 + sum of quirk worths)`, never below zero (a hero is not
/// worth less than nothing, so dismissing never gains on its own).
pub fn adjusted_worth(base: f64, quirk_value_sum: f64) -> f64 {
    (base * (1.0 + quirk_value_sum)).max(0.0)
}

/// Worth of a quirk id list (recruit offers, which have no lock state).
/// Unresolved when any id is unknown or incomplete.
pub fn value_sum(ids: &[String], book: &QuirkBook) -> Resolved<f64> {
    ids.iter().map(|id| known(book, id).map(|k| k.value)).sum()
}

/// A negative quirk that a treatment session could remove.
#[derive(Debug, Clone, PartialEq)]
pub struct Removal {
    /// Quirk id.
    pub quirk: String,
    /// Locked (a different, higher price applies, [wiki]).
    pub locked: bool,
    /// Gain of removing it: the magnitude of its worth (`>= 0`).
    pub gain: f64,
}

/// Negative quirks worth removing, worst first (ties keep list order). A
/// quirk with a zero worth is not a candidate: removing it changes nothing
/// the model can see. Empty when the rules allow no removal per session.
pub fn removal_targets(list: &[Entry], rules: &QuirkRules) -> Vec<Removal> {
    if rules.negative_per_session == 0 {
        return Vec::new();
    }
    let mut out: Vec<Removal> = list
        .iter()
        .filter(|e| !e.known.positive && e.known.value < 0.0)
        .map(|e| Removal {
            quirk: e.id.clone(),
            locked: e.locked,
            gain: -e.known.value,
        })
        .collect();
    out.sort_by(|a, b| b.gain.total_cmp(&a.gain));
    out
}

/// A positive quirk that a treatment session could lock.
#[derive(Debug, Clone, PartialEq)]
pub struct Lock {
    /// Quirk id.
    pub quirk: String,
    /// Worth protected by locking (`> 0`).
    pub value: f64,
}

/// Positive, unlocked quirks worth locking, best first (ties keep list
/// order). Empty when the hero already holds the most locked positives the
/// rules allow (a further lock needs an unlock first, which this model does
/// not plan) or the rules allow no lock per session.
pub fn lock_targets(list: &[Entry], rules: &QuirkRules) -> Vec<Lock> {
    let locked = list.iter().filter(|e| e.known.positive && e.locked).count();
    if rules.positive_per_session == 0 || locked >= usize::from(rules.max_locked_positive) {
        return Vec::new();
    }
    let mut out: Vec<Lock> = list
        .iter()
        .filter(|e| e.known.positive && !e.locked && e.known.value > 0.0)
        .map(|e| Lock {
            quirk: e.id.clone(),
            value: e.known.value,
        })
        .collect();
    out.sort_by(|a, b| b.value.total_cmp(&a.value));
    out
}

#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;

    /// A small quirk book: ids `good`, `great`, `bad`, `awful`, `meh`.
    pub fn book() -> QuirkBook {
        let q = |positive, value| QuirkInfo {
            positive: Some(positive),
            value: Some(value),
        };
        [
            ("good", q(true, 0.1)),
            ("great", q(true, 0.3)),
            ("bad", q(false, -0.2)),
            ("awful", q(false, -0.6)),
            ("meh", q(false, -0.02)),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect()
    }

    /// A hero quirk.
    pub fn hq(id: &str, locked: bool) -> HeroQuirk {
        HeroQuirk {
            id: id.to_string(),
            locked: Some(locked),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;

    #[test]
    fn unknown_or_unread_quirks_are_unresolved_never_zero() {
        let mut b = book();
        assert_eq!(
            known(&b, "nope"),
            Err(Unresolved::MissingInput("quirk.info"))
        );
        b.insert("blank".into(), QuirkInfo::default());
        assert_eq!(
            known(&b, "blank"),
            Err(Unresolved::MissingInput("quirk.positive"))
        );
        b.insert(
            "half".into(),
            QuirkInfo {
                positive: Some(true),
                value: None,
            },
        );
        assert_eq!(
            known(&b, "half"),
            Err(Unresolved::MissingInput("quirk.value"))
        );
        // A list with one unknown id is unresolved as a whole.
        assert!(entries(&[hq("good", false), hq("nope", false)], &b).is_err());
        // An unread lock state is unresolved too.
        let unread = HeroQuirk {
            id: "good".into(),
            locked: None,
        };
        assert_eq!(
            entries(&[unread], &b),
            Err(Unresolved::MissingInput("quirk.locked"))
        );
    }

    #[test]
    fn sign_must_agree_with_the_flag() {
        let mut b = book();
        b.insert(
            "liar".into(),
            QuirkInfo {
                positive: Some(true),
                value: Some(-0.1),
            },
        );
        b.insert(
            "nan".into(),
            QuirkInfo {
                positive: Some(false),
                value: Some(f64::NAN),
            },
        );
        assert!(matches!(known(&b, "liar"), Err(Unresolved::Unsupported(_))));
        assert!(matches!(known(&b, "nan"), Err(Unresolved::Unsupported(_))));
    }

    #[test]
    fn summary_counts_and_sums() {
        let b = book();
        let list = entries(
            &[
                hq("good", true),
                hq("great", false),
                hq("bad", false),
                hq("awful", true),
            ],
            &b,
        )
        .unwrap();
        let s = summarize(&list);
        assert_eq!((s.positive, s.negative), (2, 2));
        assert_eq!((s.locked_positive, s.locked_negative), (1, 1));
        assert!((s.value - (0.1 + 0.3 - 0.2 - 0.6)).abs() < 1e-12);
    }

    #[test]
    fn removal_targets_worst_first_and_skip_positive() {
        let b = book();
        let list = entries(
            &[hq("bad", false), hq("good", false), hq("awful", true)],
            &b,
        )
        .unwrap();
        let r = removal_targets(&list, &QuirkRules::wiki_unverified());
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].quirk, "awful");
        assert!(r[0].locked);
        assert!((r[0].gain - 0.6).abs() < 1e-12);
        assert_eq!(r[1].quirk, "bad");
        // No removal allowed per session: nothing is offered.
        let none = QuirkRules {
            negative_per_session: 0,
            ..QuirkRules::wiki_unverified()
        };
        assert!(removal_targets(&list, &none).is_empty());
    }

    #[test]
    fn lock_cap_blocks_a_fourth_lock() {
        let b = book();
        let rules = QuirkRules::wiki_unverified();
        // Two locked: a third lock is allowed.
        let two = entries(
            &[hq("good", true), hq("good", true), hq("great", false)],
            &b,
        )
        .unwrap();
        assert_eq!(lock_targets(&two, &rules).len(), 1);
        // Three locked: the cap is reached, nothing is offered even though an
        // unlocked positive remains (an unlock is a separate, unplanned step).
        let three = entries(
            &[
                hq("good", true),
                hq("good", true),
                hq("good", true),
                hq("great", false),
            ],
            &b,
        )
        .unwrap();
        assert!(lock_targets(&three, &rules).is_empty());
        // A caller rule of 4 changes the answer: the cap is data.
        let four = QuirkRules {
            max_locked_positive: 4,
            ..rules
        };
        assert_eq!(lock_targets(&three, &four).len(), 1);
    }

    #[test]
    fn adjusted_worth_floors_at_zero() {
        assert!((adjusted_worth(2.0, -0.25) - 1.5).abs() < 1e-12);
        assert_eq!(adjusted_worth(2.0, -3.0), 0.0);
        assert_eq!(value_sum(&[], &book()), Ok(0.0));
        assert!(value_sum(&["nope".to_string()], &book()).is_err());
    }
}
