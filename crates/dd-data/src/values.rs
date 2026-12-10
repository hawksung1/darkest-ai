//! Small typed values used by the `.darkest` records.

use std::fmt;

/// A percentage. The number is stored as written (`72.5%` keeps `72.5`), so
/// [`Percent::points`] is exact; [`Percent::fraction`] divides by 100.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Percent(f64);

impl Percent {
    /// Builds from a fraction (`0.725` for `72.5%`).
    pub fn from_fraction(f: f64) -> Self {
        Percent(f * 100.0)
    }

    /// The value as a fraction (`0.725` for `72.5%`).
    pub fn fraction(self) -> f64 {
        self.0 / 100.0
    }

    /// The value in percent points (`72.5` for `72.5%`).
    pub fn points(self) -> f64 {
        self.0
    }

    /// Parses text such as `72.5%` or `-60%`. Returns `None` for anything
    /// that is not a finite number followed by `%`.
    pub fn parse(text: &str) -> Option<Self> {
        let num = text.strip_suffix('%')?;
        Some(Percent(parse_finite(num)?))
    }
}

/// Parses a finite decimal number (no `nan`, `inf`, or empty text).
pub(crate) fn parse_finite(text: &str) -> Option<f64> {
    if text.is_empty()
        || !text
            .chars()
            .all(|c| c.is_ascii_digit() || "+-.".contains(c))
    {
        return None;
    }
    text.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// An inclusive integer range written as two numbers (`.dmg 6 12`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IntRange {
    /// Lower bound as written.
    pub min: i32,
    /// Upper bound as written.
    pub max: i32,
}

/// A set of formation ranks 1..=4 (1 is the front rank).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct RankSet(u8);

impl RankSet {
    /// The empty set.
    pub const EMPTY: RankSet = RankSet(0);

    /// Parses digits `1`..`4`. Returns the first offending character on
    /// failure. Duplicates and any order are accepted.
    pub fn from_digits(digits: &str) -> Result<Self, char> {
        let mut bits = 0u8;
        for c in digits.chars() {
            match c {
                '1'..='4' => bits |= 1 << (c as u8 - b'1'),
                other => return Err(other),
            }
        }
        Ok(RankSet(bits))
    }

    /// Builds from rank numbers; numbers outside 1..=4 are ignored.
    pub fn from_ranks(ranks: &[u8]) -> Self {
        let mut bits = 0u8;
        for r in ranks {
            if (1..=4).contains(r) {
                bits |= 1 << (r - 1);
            }
        }
        RankSet(bits)
    }

    /// True if `rank` (1..=4) is in the set.
    pub fn contains(self, rank: u8) -> bool {
        (1..=4).contains(&rank) && self.0 & (1 << (rank - 1)) != 0
    }

    /// True if no rank is in the set.
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Number of ranks in the set.
    pub fn len(self) -> usize {
        self.0.count_ones() as usize
    }

    /// Ranks in ascending order (front first).
    pub fn iter(self) -> impl Iterator<Item = u8> {
        (1..=4u8).filter(move |r| self.contains(*r))
    }
}

impl fmt::Display for RankSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for r in self.iter() {
            write!(f, "{r}")?;
        }
        Ok(())
    }
}

/// The `.target` value of a skill: optional prefix flags plus a rank set.
///
/// An empty rank set with no prefixes (`.target` with nothing after it) is a
/// valid, distinct state: the skill has no ranked target (self or none). The
/// meaning of the prefixes comes from third-party notes and is **not yet
/// verified against the game**: `@` marks the performer's own side, `~` marks
/// an area (all listed ranks), `?` is carried through without interpretation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct TargetSpec {
    /// Ranks listed after the prefixes.
    pub ranks: RankSet,
    /// `@` prefix present.
    pub at_prefix: bool,
    /// `~` prefix present.
    pub tilde_prefix: bool,
    /// `?` prefix present.
    pub question_prefix: bool,
}

impl TargetSpec {
    /// Parses `[@~?]*[1-4]*`. Returns the first offending character.
    pub fn parse(text: &str) -> Result<Self, char> {
        let mut spec = TargetSpec::default();
        let mut rest = text;
        while let Some(c) = rest.chars().next() {
            match c {
                '@' => spec.at_prefix = true,
                '~' => spec.tilde_prefix = true,
                '?' => spec.question_prefix = true,
                _ => break,
            }
            rest = &rest[c.len_utf8()..];
        }
        spec.ranks = RankSet::from_digits(rest)?;
        Ok(spec)
    }

    /// True if `@` was written (targets the performer's own side).
    pub fn is_ally_side(&self) -> bool {
        self.at_prefix
    }

    /// True if `~` was written (area attack over the listed ranks).
    pub fn is_area(&self) -> bool {
        self.tilde_prefix
    }
}

/// The `.move a b` pair of a skill or move skill. The order
/// (`backward`, `forward`) comes from one third-party note and is **unverified**.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MoveSpec {
    /// First number as written.
    pub backward: u8,
    /// Second number as written.
    pub forward: u8,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_parses_and_rejects() {
        assert_eq!(Percent::parse("72.5%").unwrap().fraction(), 0.725);
        assert_eq!(Percent::parse("-60%").unwrap().points(), -60.0);
        assert!(Percent::parse("12").is_none());
        assert!(Percent::parse("%").is_none());
        assert!(Percent::parse("nan%").is_none());
        assert!(Percent::parse("inf%").is_none());
        assert!(Percent::parse("1e3%").is_none());
        assert!(Percent::parse("--5%").is_none());
    }

    #[test]
    fn rank_sets() {
        let s = RankSet::from_digits("4321").unwrap();
        assert_eq!(s.len(), 4);
        assert_eq!(s.to_string(), "1234");
        assert!(s.contains(1) && s.contains(4) && !s.contains(0) && !s.contains(5));
        assert_eq!(RankSet::from_digits("5"), Err('5'));
        assert_eq!(RankSet::from_digits("1x"), Err('x'));
        assert!(RankSet::from_digits("").unwrap().is_empty());
        assert_eq!(
            RankSet::from_digits("32")
                .unwrap()
                .iter()
                .collect::<Vec<_>>(),
            [2, 3]
        );
    }

    #[test]
    fn target_specs() {
        let t = TargetSpec::parse("~@123").unwrap();
        assert!(t.is_area() && t.is_ally_side() && !t.question_prefix);
        assert_eq!(t.ranks.to_string(), "123");
        let t = TargetSpec::parse("@~123").unwrap();
        assert!(t.is_area() && t.is_ally_side());
        let t = TargetSpec::parse("?1234").unwrap();
        assert!(t.question_prefix && t.ranks.len() == 4);
        let empty = TargetSpec::parse("").unwrap();
        assert!(empty.ranks.is_empty() && !empty.is_area());
        assert_eq!(TargetSpec::parse("@~9"), Err('9'));
        assert_eq!(TargetSpec::parse("12@"), Err('@'));
    }
}
