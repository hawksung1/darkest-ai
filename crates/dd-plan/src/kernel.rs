//! Fight kernel tables (planner.md 3.4, 10 question 3): outcome samples of one
//! fight, produced offline by `dd-sim` rollouts (`dd-train` `kernel_gen`) and
//! looked up by the expedition simulator instead of re-simulating the fight.
//!
//! A table is a map from a [`KernelKey`] (encounter, party, light band, party
//! HP band, mode) to a list of empirical [`FightSample`]s. Sampling a whole
//! record keeps the per-hero outcomes of one fight correlated (a fight that
//! killed hero 2 also cost the others HP).
//!
//! **Version stamp.** A kernel is valid only for the combat policy, content
//! and format it was generated with (planner.md 10 question 3). The
//! [`KernelStamp`] is written first in the byte form and compared with the
//! stamp the reader expects: a mismatch is refused, never loaded (test
//! `stamp_mismatch_is_refused`).
//!
//! The byte form is a small hand-written little-endian format (no
//! third-party crate; dd-plan depends on dd-core, dd-data and dd-sim only):
//! magic, format, stamp, entries, FNV-1a 64 checksum. Reading never panics:
//! truncated or garbled input is an error.
//!
//! Facts and tags: the five light bands and their ranges are **[wiki,
//! second-hand]** (`docs/research/rules-batch1-afflictions-light-food.md`
//! section 5). The three HP bands and their representative fractions are
//! **[design]**, an approximation chosen here, not a game rule. The
//! representative torch level per band used to generate a table is
//! **[design]**.

use std::collections::BTreeMap;
use std::fmt;

/// Byte-format version. Part of every stamp; bump on any layout change.
pub const KERNEL_FORMAT: u16 = 1;

const MAGIC: &[u8; 4] = b"DDKT";
/// Longest stamp string accepted when reading.
const MAX_STR: usize = 4096;
/// Most heroes in a party.
pub const MAX_PARTY: usize = 4;

/// Light band by torch level **[wiki, second-hand]**: Radiant 76-100, Dim
/// 51-75, Shadowy 26-50, Dark 1-25, Black as Pitch 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LightBand {
    /// 76-100.
    Radiant,
    /// 51-75.
    Dim,
    /// 26-50.
    Shadowy,
    /// 1-25.
    Dark,
    /// 0.
    BlackAsPitch,
}

impl LightBand {
    /// All bands, brightest first.
    pub const ALL: [LightBand; 5] = [
        LightBand::Radiant,
        LightBand::Dim,
        LightBand::Shadowy,
        LightBand::Dark,
        LightBand::BlackAsPitch,
    ];

    /// The band of a torch level. `None` above 100 (not a light level).
    pub fn from_level(level: u8) -> Option<Self> {
        match level {
            76..=100 => Some(Self::Radiant),
            51..=75 => Some(Self::Dim),
            26..=50 => Some(Self::Shadowy),
            1..=25 => Some(Self::Dark),
            0 => Some(Self::BlackAsPitch),
            _ => None,
        }
    }

    /// Torch level a generator uses for this band **[design]**: the middle of
    /// the band (0 for Black as Pitch). The real fight light varies inside the
    /// band; this is the approximation.
    pub fn representative_level(self) -> u8 {
        match self {
            Self::Radiant => 88,
            Self::Dim => 63,
            Self::Shadowy => 38,
            Self::Dark => 13,
            Self::BlackAsPitch => 0,
        }
    }

    /// Stable index 0..5.
    pub fn index(self) -> usize {
        self as usize
    }

    fn code(self) -> u8 {
        self as u8
    }

    fn from_code(c: u8) -> Option<Self> {
        Self::ALL.get(usize::from(c)).copied()
    }
}

/// Party HP band at fight start **[design]**: the mean HP fraction of the
/// living heroes, bucketed. An approximation of "heroes start the fight hurt".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HpBand {
    /// Mean fraction at least 0.835.
    Full,
    /// Mean fraction 0.5 up to 0.835.
    Hurt,
    /// Mean fraction below 0.5.
    Weak,
}

impl HpBand {
    /// All bands, healthiest first.
    pub const ALL: [HpBand; 3] = [HpBand::Full, HpBand::Hurt, HpBand::Weak];

    /// The band of a mean HP fraction (0..=1). `None` for NaN.
    pub fn from_fraction(f: f64) -> Option<Self> {
        if f.is_nan() {
            None
        } else if f >= 0.835 {
            Some(Self::Full)
        } else if f >= 0.5 {
            Some(Self::Hurt)
        } else {
            Some(Self::Weak)
        }
    }

    /// Fraction of max HP a generator gives each hero at fight start
    /// **[design]**.
    pub fn representative_fraction(self) -> f64 {
        match self {
            Self::Full => 1.0,
            Self::Hurt => 0.67,
            Self::Weak => 0.33,
        }
    }

    fn code(self) -> u8 {
        self as u8
    }

    fn from_code(c: u8) -> Option<Self> {
        Self::ALL.get(usize::from(c)).copied()
    }
}

/// Mode overlay a kernel was generated under (the combat sim applies the
/// overlay; the key only records which).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ModeKey {
    /// No difficulty overlay.
    Base,
    /// Stygian.
    Stygian,
    /// Bloodmoon.
    Bloodmoon,
}

impl ModeKey {
    fn code(self) -> u8 {
        self as u8
    }

    fn from_code(c: u8) -> Option<Self> {
        [Self::Base, Self::Stygian, Self::Bloodmoon]
            .get(usize::from(c))
            .copied()
    }
}

/// How a fight ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FightResult {
    /// All monsters gone.
    Win,
    /// All heroes dead.
    Defeat,
    /// The party retreated.
    Retreat,
    /// Round cap reached: not an outcome the expedition can use.
    Truncated,
}

impl FightResult {
    fn code(self) -> u8 {
        self as u8
    }

    fn from_code(c: u8) -> Option<Self> {
        [Self::Win, Self::Defeat, Self::Retreat, Self::Truncated]
            .get(usize::from(c))
            .copied()
    }
}

/// What one fight did to one hero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HeroDelta {
    /// HP lost as thousandths of max HP (negative: healed).
    pub loss_permille: i16,
    /// Stress change (negative: relieved).
    pub stress: i16,
    /// The hero died.
    pub died: bool,
}

/// One recorded fight.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FightSample {
    /// How it ended.
    pub result: FightResult,
    /// Rounds fought (capped at `u16::MAX`).
    pub rounds: u16,
    /// Per hero, in party order (front rank first).
    pub heroes: Vec<HeroDelta>,
}

/// What a sample list is looked up by.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KernelKey {
    /// Encounter id (a label chosen by the generator, for example a
    /// dungeon-and-room-type id; game ids, never displayed text).
    pub encounter: String,
    /// Party label: hero class ids front to back joined with `+`
    /// ([`party_label`]).
    pub party: String,
    /// Light band at fight start.
    pub light: LightBand,
    /// Party HP band at fight start.
    pub hp: HpBand,
    /// Mode overlay.
    pub mode: ModeKey,
}

/// `a+b+c`: the party part of a [`KernelKey`], classes in rank order.
pub fn party_label<S: AsRef<str>>(classes: &[S]) -> String {
    let mut out = String::new();
    for (i, c) in classes.iter().enumerate() {
        if i > 0 {
            out.push('+');
        }
        out.push_str(c.as_ref());
    }
    out
}

/// Number of heroes in a party label.
fn label_len(label: &str) -> usize {
    if label.is_empty() {
        0
    } else {
        label.split('+').count()
    }
}

/// What a kernel is valid for. Two stamps must be equal for a table to load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KernelStamp {
    /// Byte-format version ([`KERNEL_FORMAT`]).
    pub format: u16,
    /// Identifies the game content the fights were simulated on (for example
    /// a hash of the install's data, or `synthetic-v1`).
    pub content_id: String,
    /// Identifies the combat policy and `dd-sim` build that played the
    /// fights.
    pub policy_id: String,
}

impl KernelStamp {
    /// A stamp for the current byte format.
    pub fn new(content_id: &str, policy_id: &str) -> Self {
        Self {
            format: KERNEL_FORMAT,
            content_id: content_id.to_owned(),
            policy_id: policy_id.to_owned(),
        }
    }
}

/// Why a kernel could not be built or read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KernelError {
    /// Not a kernel file.
    BadMagic,
    /// A different byte-format version.
    FormatMismatch {
        /// Found in the bytes.
        found: u16,
    },
    /// The stamp differs from the one the reader expected: the kernel was
    /// made for another content or policy and is refused.
    StampMismatch {
        /// What the reader asked for.
        expected: Box<KernelStamp>,
        /// What the bytes carry.
        found: Box<KernelStamp>,
    },
    /// The bytes end early.
    Truncated,
    /// The checksum or a field is wrong.
    Corrupt(&'static str),
    /// An entry that must not be inserted.
    Invalid(&'static str),
}

impl fmt::Display for KernelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadMagic => write!(f, "not a fight kernel"),
            Self::FormatMismatch { found } => {
                write!(f, "kernel format {found}, expected {KERNEL_FORMAT}")
            }
            Self::StampMismatch { expected, found } => write!(
                f,
                "kernel stamp mismatch: expected {expected:?}, found {found:?}"
            ),
            Self::Truncated => write!(f, "kernel bytes end early"),
            Self::Corrupt(w) => write!(f, "kernel corrupt: {w}"),
            Self::Invalid(w) => write!(f, "invalid kernel entry: {w}"),
        }
    }
}

impl std::error::Error for KernelError {}

/// The table: key to samples, plus the stamp it is valid for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KernelTable {
    stamp: KernelStamp,
    entries: BTreeMap<KernelKey, Vec<FightSample>>,
}

impl KernelTable {
    /// An empty table with a stamp.
    pub fn new(stamp: KernelStamp) -> Self {
        Self {
            stamp,
            entries: BTreeMap::new(),
        }
    }

    /// The stamp.
    pub fn stamp(&self) -> &KernelStamp {
        &self.stamp
    }

    /// Number of keys.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// No keys.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// All keys in order.
    pub fn keys(&self) -> impl Iterator<Item = &KernelKey> {
        self.entries.keys()
    }

    /// Adds (or replaces) the samples of a key. Refused: no samples, more
    /// than `u16::MAX` samples, a party that is empty or has more than four
    /// heroes, a sample whose hero count differs from the party label's, an
    /// encounter id or party label over 4096 bytes (the reader's cap).
    pub fn insert(&mut self, key: KernelKey, samples: Vec<FightSample>) -> Result<(), KernelError> {
        let n = label_len(&key.party);
        if n == 0 || n > MAX_PARTY {
            return Err(KernelError::Invalid("party size"));
        }
        if key.encounter.len() > MAX_STR || key.party.len() > MAX_STR {
            return Err(KernelError::Invalid("string longer than 4096 bytes"));
        }
        if samples.is_empty() || samples.len() > usize::from(u16::MAX) {
            return Err(KernelError::Invalid("sample count"));
        }
        if samples.iter().any(|s| s.heroes.len() != n) {
            return Err(KernelError::Invalid("hero count differs from party label"));
        }
        self.entries.insert(key, samples);
        Ok(())
    }

    /// The samples of a key (never empty), or `None` when the table has no
    /// such key: the caller answers "n/a", it does not guess a nearby key.
    pub fn samples(&self, key: &KernelKey) -> Option<&[FightSample]> {
        self.entries.get(key).map(Vec::as_slice)
    }

    /// Serialises the table. `Err(Invalid)` when a stamp id is longer than
    /// 4096 bytes (the reader refuses longer strings, so the table would not
    /// load); entry strings are checked by [`insert`](Self::insert).
    pub fn to_bytes(&self) -> Result<Vec<u8>, KernelError> {
        if self.stamp.content_id.len() > MAX_STR || self.stamp.policy_id.len() > MAX_STR {
            return Err(KernelError::Invalid("stamp string longer than 4096 bytes"));
        }
        let mut b = Vec::new();
        b.extend_from_slice(MAGIC);
        b.extend_from_slice(&self.stamp.format.to_le_bytes());
        put_str(&mut b, &self.stamp.content_id);
        put_str(&mut b, &self.stamp.policy_id);
        b.extend_from_slice(&(self.entries.len() as u32).to_le_bytes());
        for (k, samples) in &self.entries {
            put_str(&mut b, &k.encounter);
            put_str(&mut b, &k.party);
            b.push(k.light.code());
            b.push(k.hp.code());
            b.push(k.mode.code());
            b.extend_from_slice(&(samples.len() as u16).to_le_bytes());
            for s in samples {
                b.push(s.result.code());
                b.extend_from_slice(&s.rounds.to_le_bytes());
                b.push(s.heroes.len() as u8);
                for h in &s.heroes {
                    b.extend_from_slice(&h.loss_permille.to_le_bytes());
                    b.extend_from_slice(&h.stress.to_le_bytes());
                    b.push(u8::from(h.died));
                }
            }
        }
        let sum = fnv1a(&b);
        b.extend_from_slice(&sum.to_le_bytes());
        Ok(b)
    }

    /// The stamp stored in `bytes` without reading the entries (the checksum
    /// is still verified).
    pub fn peek_stamp(bytes: &[u8]) -> Result<KernelStamp, KernelError> {
        let body = check_frame(bytes)?;
        let mut r = Reader { b: body, at: 4 };
        read_stamp(&mut r)
    }

    /// Reads a table, refusing it unless its stamp equals `expected`.
    pub fn from_bytes(bytes: &[u8], expected: &KernelStamp) -> Result<Self, KernelError> {
        let body = check_frame(bytes)?;
        let mut r = Reader { b: body, at: 4 };
        let found = read_stamp(&mut r)?;
        if &found != expected {
            return Err(KernelError::StampMismatch {
                expected: Box::new(expected.clone()),
                found: Box::new(found),
            });
        }
        let n = r.u32()? as usize;
        let mut t = KernelTable::new(found);
        let mut prev: Option<KernelKey> = None;
        for _ in 0..n {
            let encounter = r.string()?;
            let party = r.string()?;
            let light = LightBand::from_code(r.u8()?).ok_or(KernelError::Corrupt("light band"))?;
            let hp = HpBand::from_code(r.u8()?).ok_or(KernelError::Corrupt("hp band"))?;
            let mode = ModeKey::from_code(r.u8()?).ok_or(KernelError::Corrupt("mode"))?;
            let count = usize::from(r.u16()?);
            let mut samples = Vec::new();
            for _ in 0..count {
                let result =
                    FightResult::from_code(r.u8()?).ok_or(KernelError::Corrupt("result"))?;
                let rounds = r.u16()?;
                let nh = usize::from(r.u8()?);
                let mut heroes = Vec::new();
                for _ in 0..nh {
                    heroes.push(HeroDelta {
                        loss_permille: r.i16()?,
                        stress: r.i16()?,
                        died: match r.u8()? {
                            0 => false,
                            1 => true,
                            _ => return Err(KernelError::Corrupt("died flag")),
                        },
                    });
                }
                samples.push(FightSample {
                    result,
                    rounds,
                    heroes,
                });
            }
            let key = KernelKey {
                encounter,
                party,
                light,
                hp,
                mode,
            };
            // The writer emits keys in strictly increasing order; anything
            // else is a duplicate or a reordered (damaged) file.
            if prev.as_ref().is_some_and(|p| *p >= key) {
                return Err(KernelError::Corrupt("duplicate or out-of-order key"));
            }
            prev = Some(key.clone());
            t.insert(key, samples)
                .map_err(|_| KernelError::Corrupt("entry"))?;
        }
        if r.at != r.b.len() {
            return Err(KernelError::Corrupt("trailing bytes"));
        }
        Ok(t)
    }
}

fn put_str(b: &mut Vec<u8>, s: &str) {
    b.extend_from_slice(&(s.len() as u16).to_le_bytes());
    b.extend_from_slice(s.as_bytes());
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &x in bytes {
        h ^= u64::from(x);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Checks magic, format and checksum; returns the bytes without the checksum.
fn check_frame(bytes: &[u8]) -> Result<&[u8], KernelError> {
    if bytes.len() < MAGIC.len() || &bytes[..4] != MAGIC {
        return Err(if bytes.len() < MAGIC.len() {
            KernelError::Truncated
        } else {
            KernelError::BadMagic
        });
    }
    if bytes.len() < 4 + 2 + 8 {
        return Err(KernelError::Truncated);
    }
    let found = u16::from_le_bytes([bytes[4], bytes[5]]);
    if found != KERNEL_FORMAT {
        return Err(KernelError::FormatMismatch { found });
    }
    let (body, sum) = bytes.split_at(bytes.len() - 8);
    let want = u64::from_le_bytes(sum.try_into().map_err(|_| KernelError::Truncated)?);
    if fnv1a(body) != want {
        return Err(KernelError::Corrupt("checksum"));
    }
    Ok(body)
}

fn read_stamp(r: &mut Reader<'_>) -> Result<KernelStamp, KernelError> {
    let format = r.u16()?;
    let content_id = r.string()?;
    let policy_id = r.string()?;
    Ok(KernelStamp {
        format,
        content_id,
        policy_id,
    })
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], KernelError> {
        let end = self.at.checked_add(n).ok_or(KernelError::Truncated)?;
        let s = self.b.get(self.at..end).ok_or(KernelError::Truncated)?;
        self.at = end;
        Ok(s)
    }

    fn u8(&mut self) -> Result<u8, KernelError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, KernelError> {
        let s = self.take(2)?;
        Ok(u16::from_le_bytes([s[0], s[1]]))
    }

    fn i16(&mut self) -> Result<i16, KernelError> {
        let s = self.take(2)?;
        Ok(i16::from_le_bytes([s[0], s[1]]))
    }

    fn u32(&mut self) -> Result<u32, KernelError> {
        let s = self.take(4)?;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    fn string(&mut self) -> Result<String, KernelError> {
        let n = usize::from(self.u16()?);
        if n > MAX_STR {
            return Err(KernelError::Corrupt("string length"));
        }
        let s = self.take(n)?;
        String::from_utf8(s.to_vec()).map_err(|_| KernelError::Corrupt("utf-8"))
    }
}

/// A hand-built kernel with **invented numbers**, for tests and the
/// throughput example only (never a statement about the game). The fights are
/// deadlier in darker light and with a hurt party, so that provisioning
/// matters in the tests; every number is a fixture.
pub mod demo {
    use super::*;

    /// The four demo hero classes, front to back.
    pub const CLASSES: [&str; 4] = ["demo_a", "demo_b", "demo_c", "demo_d"];
    /// The demo encounter id.
    pub const ENCOUNTER: &str = "demo_fight";
    /// Samples per key.
    pub const SAMPLES: u16 = 64;

    /// Chance (in 64ths) that a fight is a Defeat, by light band and HP band.
    fn defeat_64ths(light: LightBand, hp: HpBand) -> u16 {
        let l = match light {
            LightBand::Radiant | LightBand::Dim => 0,
            LightBand::Shadowy => 8,
            LightBand::Dark => 24,
            LightBand::BlackAsPitch => 48,
        };
        let h = match hp {
            HpBand::Full => 0,
            HpBand::Hurt => 12,
            HpBand::Weak => 32,
        };
        (l + h).min(64)
    }

    /// Base HP loss per hero in permille, by light band.
    fn loss_permille(light: LightBand) -> i16 {
        match light {
            LightBand::Radiant => 30,
            LightBand::Dim => 40,
            LightBand::Shadowy => 80,
            LightBand::Dark => 150,
            LightBand::BlackAsPitch => 250,
        }
    }

    /// All non-empty parties that keep the rank order (15 for four heroes),
    /// every light band, every HP band, base mode, one encounter.
    pub fn table() -> KernelTable {
        let mut t = KernelTable::new(KernelStamp::new("demo-v1", "demo-policy-v1"));
        for mask in 1u8..16 {
            let party: Vec<&str> = (0..4)
                .filter(|i| mask & (1 << i) != 0)
                .map(|i| CLASSES[i])
                .collect();
            let n = party.len();
            for light in LightBand::ALL {
                for hp in HpBand::ALL {
                    let defeats = defeat_64ths(light, hp);
                    let samples: Vec<FightSample> = (0..SAMPLES)
                        .map(|j| {
                            let defeat = j < defeats;
                            FightSample {
                                result: if defeat {
                                    FightResult::Defeat
                                } else {
                                    FightResult::Win
                                },
                                rounds: 4 + j % 5,
                                heroes: (0..n)
                                    .map(|i| HeroDelta {
                                        loss_permille: loss_permille(light) + (j % 4) as i16 * 10,
                                        stress: 2 + (i as i16 + j as i16) % 3,
                                        died: defeat,
                                    })
                                    .collect(),
                            }
                        })
                        .collect();
                    let key = KernelKey {
                        encounter: ENCOUNTER.to_owned(),
                        party: party_label(&party),
                        light,
                        hp,
                        mode: ModeKey::Base,
                    };
                    t.insert(key, samples).expect("demo entry is valid");
                }
            }
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp() -> KernelStamp {
        KernelStamp::new("content-a", "policy-a")
    }

    #[test]
    fn bands_cover_every_level() {
        for lvl in 0..=100u8 {
            let b = LightBand::from_level(lvl).unwrap();
            assert_eq!(
                LightBand::from_level(b.representative_level()),
                Some(b),
                "representative level of {b:?} is in its band"
            );
        }
        assert_eq!(LightBand::from_level(101), None);
        assert_eq!(LightBand::from_level(0), Some(LightBand::BlackAsPitch));
        assert_eq!(LightBand::from_level(25), Some(LightBand::Dark));
        assert_eq!(LightBand::from_level(26), Some(LightBand::Shadowy));
        assert_eq!(LightBand::from_level(76), Some(LightBand::Radiant));
        for b in HpBand::ALL {
            assert_eq!(HpBand::from_fraction(b.representative_fraction()), Some(b));
        }
        assert_eq!(HpBand::from_fraction(f64::NAN), None);
    }

    #[test]
    fn round_trip_is_exact() {
        let t = demo::table();
        assert_eq!(t.len(), 15 * 5 * 3);
        let bytes = t.to_bytes().unwrap();
        let back = KernelTable::from_bytes(&bytes, t.stamp()).unwrap();
        assert_eq!(back, t);
        assert_eq!(back.to_bytes().unwrap(), bytes, "serialisation is stable");
        assert_eq!(KernelTable::peek_stamp(&bytes).unwrap(), *t.stamp());
        let key = t.keys().next().unwrap().clone();
        assert_eq!(back.samples(&key), t.samples(&key));
    }

    #[test]
    fn stamp_mismatch_is_refused() {
        let t = demo::table();
        let bytes = t.to_bytes().unwrap();
        for other in [
            KernelStamp::new("demo-v2", "demo-policy-v1"),
            KernelStamp::new("demo-v1", "demo-policy-v2"),
            KernelStamp {
                format: KERNEL_FORMAT + 1,
                ..t.stamp().clone()
            },
        ] {
            assert!(
                matches!(
                    KernelTable::from_bytes(&bytes, &other),
                    Err(KernelError::StampMismatch { .. })
                ),
                "{other:?}"
            );
        }
    }

    #[test]
    fn damaged_bytes_are_errors_never_panics() {
        let t = demo::table();
        let bytes = t.to_bytes().unwrap();
        // Every truncation.
        for n in (0..bytes.len()).step_by(97).chain([bytes.len() - 1]) {
            assert!(KernelTable::from_bytes(&bytes[..n], t.stamp()).is_err());
        }
        // A flipped byte in the body is caught by the checksum.
        let mut bad = bytes.clone();
        bad[40] ^= 0x55;
        assert!(matches!(
            KernelTable::from_bytes(&bad, t.stamp()),
            Err(KernelError::Corrupt(_))
        ));
        let mut magic = bytes.clone();
        magic[0] = b'X';
        assert_eq!(
            KernelTable::from_bytes(&magic, t.stamp()),
            Err(KernelError::BadMagic)
        );
        let mut fmt = bytes;
        fmt[4] = 9;
        assert!(matches!(
            KernelTable::from_bytes(&fmt, t.stamp()),
            Err(KernelError::FormatMismatch { found: 9 })
        ));
        // Garbage with a valid checksum frame but nonsense inside: still an
        // error, not a panic.
        let mut junk = Vec::new();
        junk.extend_from_slice(MAGIC);
        junk.extend_from_slice(&KERNEL_FORMAT.to_le_bytes());
        junk.extend_from_slice(&[0xff; 40]);
        let sum = fnv1a(&junk);
        junk.extend_from_slice(&sum.to_le_bytes());
        assert!(KernelTable::from_bytes(&junk, &stamp()).is_err());
    }

    #[test]
    fn insert_refuses_shape_errors() {
        let mut t = KernelTable::new(stamp());
        let key = |party: &str| KernelKey {
            encounter: "e".into(),
            party: party.into(),
            light: LightBand::Dim,
            hp: HpBand::Full,
            mode: ModeKey::Base,
        };
        let sample = |n: usize| FightSample {
            result: FightResult::Win,
            rounds: 1,
            heroes: vec![
                HeroDelta {
                    loss_permille: 0,
                    stress: 0,
                    died: false
                };
                n
            ],
        };
        assert!(t.insert(key("a+b"), vec![sample(2)]).is_ok());
        assert!(t.insert(key("a+b"), vec![sample(1)]).is_err());
        assert!(t.insert(key("a+b"), vec![]).is_err());
        assert!(t.insert(key(""), vec![sample(0)]).is_err());
        assert!(
            t.insert(key("a+b+c+d+e"), vec![sample(5)]).is_err(),
            "more than four heroes"
        );
        assert!(t.samples(&key("a")).is_none(), "no nearby-key fallback");
    }

    #[test]
    fn party_label_joins_in_rank_order() {
        assert_eq!(party_label(&["a", "b"]), "a+b");
        assert_eq!(label_len("a+b+c"), 3);
        assert_eq!(label_len(""), 0);
    }

    #[test]
    fn long_strings_are_refused_not_truncated() {
        let mut t = KernelTable::new(stamp());
        let key = |enc: String, party: &str| KernelKey {
            encounter: enc,
            party: party.into(),
            light: LightBand::Dim,
            hp: HpBand::Full,
            mode: ModeKey::Base,
        };
        let s = FightSample {
            result: FightResult::Win,
            rounds: 1,
            heroes: vec![HeroDelta {
                loss_permille: 0,
                stress: 0,
                died: false,
            }],
        };
        assert!(
            t.insert(key("e".repeat(MAX_STR), "a"), vec![s.clone()])
                .is_ok()
        );
        assert!(
            t.insert(key("e".repeat(MAX_STR + 1), "a"), vec![s.clone()])
                .is_err()
        );
        assert!(
            t.insert(key("e".into(), &"p".repeat(MAX_STR + 1)), vec![s])
                .is_err()
        );
        // A table at the cap still round-trips.
        let bytes = t.to_bytes().unwrap();
        assert_eq!(KernelTable::from_bytes(&bytes, &stamp()).unwrap(), t);
        // An oversized stamp string is refused by the writer.
        let long = KernelStamp::new(&"c".repeat(MAX_STR + 1), "p");
        assert!(matches!(
            KernelTable::new(long).to_bytes(),
            Err(KernelError::Invalid(_))
        ));
    }

    #[test]
    fn duplicate_or_out_of_order_keys_are_corrupt() {
        let sample = FightSample {
            result: FightResult::Win,
            rounds: 1,
            heroes: vec![HeroDelta {
                loss_permille: 0,
                stress: 0,
                died: false,
            }],
        };
        let one = |enc: &str| {
            let mut t = KernelTable::new(stamp());
            t.insert(
                KernelKey {
                    encounter: enc.into(),
                    party: "a".into(),
                    light: LightBand::Dim,
                    hp: HpBand::Full,
                    mode: ModeKey::Base,
                },
                vec![sample.clone()],
            )
            .unwrap();
            t.to_bytes().unwrap()
        };
        // Header = magic, format, two stamp strings, then the u32 count.
        let st = stamp();
        let head = 4 + 2 + (2 + st.content_id.len()) + (2 + st.policy_id.len());
        let entry = |b: &[u8]| b[head + 4..b.len() - 8].to_vec();
        let build = |b: &[u8], entries: &[Vec<u8>]| {
            let mut out = b[..head].to_vec();
            out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
            for e in entries {
                out.extend_from_slice(e);
            }
            let sum = fnv1a(&out);
            out.extend_from_slice(&sum.to_le_bytes());
            out
        };
        let (a, b) = (one("a_enc"), one("b_enc"));
        let (ea, eb) = (entry(&a), entry(&b));
        // Sanity: the in-order pair loads.
        let ok = build(&a, &[ea.clone(), eb.clone()]);
        assert_eq!(KernelTable::from_bytes(&ok, &st).unwrap().len(), 2);
        let dup = build(&a, &[ea.clone(), ea.clone()]);
        assert_eq!(
            KernelTable::from_bytes(&dup, &st),
            Err(KernelError::Corrupt("duplicate or out-of-order key"))
        );
        let swapped = build(&a, &[eb, ea]);
        assert_eq!(
            KernelTable::from_bytes(&swapped, &st),
            Err(KernelError::Corrupt("duplicate or out-of-order key"))
        );
    }
}
