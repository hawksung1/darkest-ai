//! Read-only memory reader for the running Darkest Dungeon process (user
//! decision 2026-12-12, D-059; `docs/research/memory-reading.md`).
//!
//! Only reads: the Windows layer opens the process with
//! `PROCESS_VM_READ | PROCESS_QUERY_LIMITED_INFORMATION` and calls
//! `VirtualQueryEx` / `ReadProcessMemory`. No writes, no injection, no
//! remote threads, no debugger attach, no hooks, no hardcoded offsets.
//!
//! Everything that decides *where* values live is platform-neutral and
//! tested here on byte buffers:
//! * [`scan_f32`]: classic value scan (all aligned `f32` equal to a known
//!   value within a tolerance), the first step of locating a unit's HP from
//!   the value the save (or the screen) reports;
//! * [`narrow`]: keep the candidates whose value changed to the next known
//!   value (after the next save), until one address per unit is left;
//! * [`find_pattern`]: signature search with wildcards, so a located
//!   structure can be found again after a restart or a game update without
//!   stored offsets;
//! * [`UnitRecord`] + [`validate`]: invariants every reading must pass
//!   (0 <= hp <= max hp, stress 0..=400, party size 1..=4, ...) before it
//!   is used; a failed check means "locator lost", and the caller falls
//!   back to the screen, then to the saves.

#[cfg(any(windows, feature = "win32-typecheck"))]
pub mod win;

pub use dd_save::steam::{DD1_EXE_REL, is_dd1_image, normalize_path};

/// One stored signature line of `locator.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredSignature {
    pub hero_guid: i32,
    pub build: Option<u16>,
    pub pattern: Pattern,
}

/// Parses `locator.jsonl` and keeps, per hero, only the **latest** line
/// whose build equals `build` (a signature from another game build is
/// never searched). Malformed lines are skipped.
pub fn latest_signatures(text: &str, build: Option<u16>) -> Vec<StoredSignature> {
    let mut out: Vec<StoredSignature> = Vec::new();
    for line in text.lines() {
        let field = |k: &str| line.split(&format!("\"{k}\":")).nth(1);
        let Some(guid) = field("hero_guid")
            .and_then(|r| r.split([',', '}']).next())
            .and_then(|v| v.trim().parse::<i32>().ok())
        else {
            continue;
        };
        let b = field("build")
            .and_then(|r| r.split([',', '}']).next())
            .and_then(|v| v.trim().parse::<u16>().ok());
        let Some(pattern) = field("pattern")
            .and_then(|r| r.trim_start().strip_prefix('"'))
            .and_then(|r| r.split('"').next())
            .and_then(Pattern::parse)
        else {
            continue;
        };
        if b.is_none() || b != build {
            continue;
        }
        out.retain(|s| s.hero_guid != guid);
        out.push(StoredSignature {
            hero_guid: guid,
            build: b,
            pattern,
        });
    }
    out
}

/// Whether `out` lies inside one of `forbidden` folders (logs must never be
/// written into the save or game folders; review 2026-12-12 M-5).
pub fn inside_any(out: &str, forbidden: &[String]) -> bool {
    dd_save::steam::path_inside_any(out, forbidden)
}

/// A readable memory region of the target (base address and its bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Region {
    pub base: u64,
    pub bytes: Vec<u8>,
}

/// Addresses (4-byte aligned) where an `f32` within `tol` of `value` is
/// stored, across `regions`.
pub fn scan_f32(regions: &[Region], value: f32, tol: f32) -> Vec<u64> {
    let mut out = Vec::new();
    for r in regions {
        let start = (4 - (r.base % 4) as usize) % 4;
        let Some(body) = r.bytes.get(start..) else {
            continue;
        };
        for (i, w) in body.as_chunks::<4>().0.iter().enumerate() {
            let v = f32::from_le_bytes(*w);
            if v.is_finite() && (v - value).abs() <= tol {
                out.push(r.base + (start + i * 4) as u64);
            }
        }
    }
    out
}

/// Reads an `f32` at `addr` from `regions`, if mapped.
pub fn read_f32(regions: &[Region], addr: u64) -> Option<f32> {
    let r = regions
        .iter()
        .find(|r| addr >= r.base && addr + 4 <= r.base + r.bytes.len() as u64)?;
    let o = (addr - r.base) as usize;
    let b: [u8; 4] = r.bytes.get(o..o + 4)?.try_into().ok()?;
    Some(f32::from_le_bytes(b))
}

/// Keeps the candidates that now hold `value` (within `tol`).
pub fn narrow(regions: &[Region], candidates: &[u64], value: f32, tol: f32) -> Vec<u64> {
    candidates
        .iter()
        .copied()
        .filter(|&a| read_f32(regions, a).is_some_and(|v| (v - value).abs() <= tol))
        .collect()
}

/// Most copies of one hero's HP accepted as "the" address (play-test
/// 2026-12-12: after 16 HP changes 2-4 candidates per hero remained and
/// always changed together: copies of the same value, e.g. a model and a
/// display field).
pub const MAX_AGREEING_COPIES: usize = 4;
/// HP changes a set of copies must have followed together before it is
/// accepted (each change removes addresses that only held the old value by
/// chance).
pub const MIN_AGREEING_NARROWS: u32 = 3;

/// A hero's remaining candidates are accepted when there are at most
/// [`MAX_AGREEING_COPIES`], they have followed at least
/// [`MIN_AGREEING_NARROWS`] HP changes from the save, and every one of
/// them holds the same value now (`readings`, one per candidate; `None` =
/// unreadable). Returns that value. One candidate is the old "unique
/// address" case and needs no narrows beyond the one that made it unique.
pub fn agreed_value(readings: &[Option<f32>], narrows: u32, tol: f32) -> Option<f32> {
    agreed_after(readings, narrows, MIN_AGREEING_NARROWS, tol)
}

/// [`agreed_value`] with an explicit number of HP changes the copies must
/// have followed (`min_narrows`; one copy needs none).
pub fn agreed_after(
    readings: &[Option<f32>],
    narrows: u32,
    min_narrows: u32,
    tol: f32,
) -> Option<f32> {
    let first = (*readings.first()?)?;
    if readings.len() > MAX_AGREEING_COPIES {
        return None;
    }
    if readings.len() > 1 && narrows < min_narrows {
        return None;
    }
    readings
        .iter()
        .all(|r| r.is_some_and(|v| (v - first).abs() <= tol))
        .then_some(first)
}

/// Whether one hero's memory copies are trusted (review of PR #14).
///
/// * From a value scan: located after [`MIN_AGREEING_NARROWS`] HP changes
///   with agreeing copies (one copy: after the change that left it alone).
/// * From a signature re-find with one hit: located at once. With several
///   hits: they start at 0 changes followed and need at least one real HP
///   change from the save, all copies following it, before they count.
/// * Copies that stop agreeing (or become unreadable) are no longer
///   trusted: the hero is unlocated again and needs one more HP change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeroTrack {
    pub narrows: u32,
    pub min_narrows: u32,
    pub located: bool,
}

impl HeroTrack {
    pub fn scanned() -> HeroTrack {
        HeroTrack {
            narrows: 0,
            min_narrows: MIN_AGREEING_NARROWS,
            located: false,
        }
    }

    pub fn refound(hits: usize) -> HeroTrack {
        HeroTrack {
            narrows: 0,
            min_narrows: 1,
            located: hits == 1,
        }
    }

    /// The save reported an HP change and the candidates were narrowed to
    /// those holding the new value (`readings` of the survivors). Returns
    /// true when the hero has just become located.
    pub fn on_hp_change(&mut self, readings: &[Option<f32>], tol: f32) -> bool {
        self.narrows += 1;
        if self.located {
            return false;
        }
        self.located = agreed_after(readings, self.narrows, self.min_narrows, tol).is_some();
        self.located
    }

    /// The hero's HP from memory now, if located and the copies agree;
    /// disagreeing copies unlocate the hero.
    pub fn read(&mut self, readings: &[Option<f32>], tol: f32) -> Option<f32> {
        if !self.located {
            return None;
        }
        let v = agreed_after(readings, u32::MAX, 0, tol);
        if v.is_none() {
            *self = HeroTrack {
                narrows: 0,
                min_narrows: 1,
                located: false,
            };
        }
        v
    }
}

/// A byte pattern with wildcards (`None`), e.g. from "48 8B ?? 10".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern(pub Vec<Option<u8>>);

impl Pattern {
    /// Parses space-separated hex bytes; `??` or `?` is a wildcard.
    pub fn parse(s: &str) -> Option<Pattern> {
        let v: Option<Vec<Option<u8>>> = s
            .split_whitespace()
            .map(|t| match t {
                "?" | "??" => Some(None),
                h => u8::from_str_radix(h, 16).ok().map(Some),
            })
            .collect();
        v.filter(|v| !v.is_empty() && v.iter().any(Option::is_some))
            .map(Pattern)
    }

    /// A pattern of the bytes around `addr` (`before` and `after` bytes),
    /// with the `f32` at `addr` wildcarded (it changes), for re-finding a
    /// located structure later.
    pub fn around(regions: &[Region], addr: u64, before: usize, after: usize) -> Option<Pattern> {
        let r = regions
            .iter()
            .find(|r| addr >= r.base && addr < r.base + r.bytes.len() as u64)?;
        let o = (addr - r.base) as usize;
        let lo = o.checked_sub(before)?;
        let hi = o.checked_add(4 + after).filter(|&h| h <= r.bytes.len())?;
        let mut v: Vec<Option<u8>> = r.bytes[lo..hi].iter().map(|b| Some(*b)).collect();
        for x in &mut v[before..before + 4] {
            *x = None;
        }
        Some(Pattern(v))
    }
}

/// Every address where `p` matches.
pub fn find_pattern(regions: &[Region], p: &Pattern) -> Vec<u64> {
    let n = p.0.len();
    let mut out = Vec::new();
    for r in regions {
        if r.bytes.len() < n {
            continue;
        }
        for i in 0..=r.bytes.len() - n {
            if p.0
                .iter()
                .zip(&r.bytes[i..i + n])
                .all(|(want, got)| want.is_none_or(|w| w == *got))
            {
                out.push(r.base + i as u64);
            }
        }
    }
    out
}

/// One unit as read from memory.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnitRecord {
    pub hp: f32,
    pub max_hp: f32,
    /// Heroes only.
    pub stress: Option<f32>,
}

/// Why a reading was rejected.
#[derive(Debug, Clone, PartialEq)]
pub enum Invalid {
    PartySize(usize),
    EnemyCount(usize),
    Hp {
        index: usize,
        hp: f32,
        max: f32,
    },
    Stress {
        index: usize,
        stress: f32,
    },
    /// Differs from the reference (save or screen) beyond its tolerance.
    Disagrees {
        index: usize,
        read: f32,
        reference: f32,
    },
}

/// Invariants of a battle reading; `reference_hp` (from the last save, or
/// the screen's fill x max) is compared where given, with `tol` absolute.
pub fn validate(
    heroes: &[UnitRecord],
    enemies: &[UnitRecord],
    reference_hp: &[Option<f32>],
    tol: f32,
) -> Result<(), Invalid> {
    if !(1..=4).contains(&heroes.len()) {
        return Err(Invalid::PartySize(heroes.len()));
    }
    if enemies.len() > 4 {
        return Err(Invalid::EnemyCount(enemies.len()));
    }
    for (index, u) in heroes.iter().chain(enemies).enumerate() {
        let ok = u.hp.is_finite()
            && u.max_hp.is_finite()
            && u.max_hp > 0.0
            && u.max_hp <= 1000.0
            && u.hp >= 0.0
            && u.hp <= u.max_hp + 1e-3;
        if !ok {
            return Err(Invalid::Hp {
                index,
                hp: u.hp,
                max: u.max_hp,
            });
        }
        if let Some(s) = u.stress
            && !(s.is_finite() && (0.0..=400.0).contains(&s))
        {
            return Err(Invalid::Stress { index, stress: s });
        }
        if let Some(Some(r)) = reference_hp.get(index)
            && (u.hp - r).abs() > tol
        {
            return Err(Invalid::Disagrees {
                index,
                read: u.hp,
                reference: *r,
            });
        }
    }
    Ok(())
}

/// Where the live state comes from, fastest first; the HUD shows the active
/// one and its measured latency. A source is used only while its readings
/// pass [`validate`]; otherwise the next one takes over automatically.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Memory,
    Screen,
    Save,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Source::Memory => "memory",
            Source::Screen => "screen",
            Source::Save => "save",
        }
    }
}

/// Picks the fastest source whose last reading was valid.
pub fn pick_source(memory_ok: bool, screen_ok: bool) -> Source {
    if memory_ok {
        Source::Memory
    } else if screen_ok {
        Source::Screen
    } else {
        Source::Save
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake heap: noise with a few "unit" structs holding hp at +8.
    fn heap(hp: &[f32]) -> Vec<Region> {
        let mut bytes = Vec::new();
        for i in 0..4096u32 {
            bytes.extend_from_slice(&(i.wrapping_mul(2_654_435_761)).to_le_bytes());
        }
        for (k, v) in hp.iter().enumerate() {
            let at = 1024 + k * 64;
            bytes[at..at + 4].copy_from_slice(&[0xDD, 0xAA, 0x11, k as u8]);
            bytes[at + 8..at + 12].copy_from_slice(&v.to_le_bytes());
            bytes[at + 12..at + 16].copy_from_slice(&33.0f32.to_le_bytes());
        }
        vec![Region {
            base: 0x1000_0000,
            bytes,
        }]
    }

    fn set(r: &mut [Region], addr: u64, v: f32) {
        let o = (addr - r[0].base) as usize;
        r[0].bytes[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }

    #[test]
    fn copies_that_follow_the_save_together_are_accepted() {
        let tol = 0.001;
        // One address: accepted at once.
        assert_eq!(agreed_value(&[Some(14.0)], 1, tol), Some(14.0));
        // Two copies, both 14, after three HP changes: accepted.
        assert_eq!(agreed_value(&[Some(14.0), Some(14.0)], 3, tol), Some(14.0));
        // Not enough changes followed yet.
        assert_eq!(agreed_value(&[Some(14.0), Some(14.0)], 2, tol), None);
        // The copies disagree (one is stale or unrelated): refused.
        assert_eq!(agreed_value(&[Some(14.0), Some(20.0)], 5, tol), None);
        // One unreadable (freed): refused.
        assert_eq!(agreed_value(&[Some(14.0), None], 5, tol), None);
        // Too many copies: not narrowed enough.
        assert_eq!(agreed_value(&[Some(1.0); 5], 9, tol), None);
        assert_eq!(agreed_value(&[], 9, tol), None);
    }

    #[test]
    fn refound_copies_need_a_real_hp_change_and_disagreement_unlocates() {
        let tol = 0.001;
        // One re-found hit: trusted at once.
        let mut one = HeroTrack::refound(1);
        assert!(one.located);
        assert_eq!(one.read(&[Some(20.0)], tol), Some(20.0));
        // Two re-found hits holding the save's hp: not yet trusted.
        let mut two = HeroTrack::refound(2);
        assert!(!two.located);
        assert_eq!(two.read(&[Some(20.0), Some(20.0)], tol), None);
        // After one HP change both copies followed: trusted.
        assert!(two.on_hp_change(&[Some(14.0), Some(14.0)], tol));
        assert_eq!(two.read(&[Some(14.0), Some(14.0)], tol), Some(14.0));
        // The copies disagree: unlocated, and one more change is needed.
        assert_eq!(two.read(&[Some(14.0), Some(9.0)], tol), None);
        assert!(!two.located);
        assert_eq!(two.narrows, 0);
        assert!(two.on_hp_change(&[Some(9.0), Some(9.0)], tol));
        // From a scan: three changes before copies count.
        let mut s = HeroTrack::scanned();
        assert!(!s.on_hp_change(&[Some(3.0), Some(3.0)], tol));
        assert!(!s.on_hp_change(&[Some(2.0), Some(2.0)], tol));
        assert!(s.on_hp_change(&[Some(1.0), Some(1.0)], tol));
        // A scan narrowed to one address after one change: trusted.
        let mut u = HeroTrack::scanned();
        assert!(u.on_hp_change(&[Some(5.0)], tol));
        // Nothing left: not located.
        let mut e = HeroTrack::scanned();
        assert!(!e.on_hp_change(&[], tol));
    }

    /// The same value in two places that move together (scan, narrowing,
    /// then acceptance), and an address that held it by chance dropping
    /// out on the first change.
    #[test]
    fn two_copies_of_one_hp_are_found_and_tracked() {
        let mut r = heap(&[20.0, 20.0, 12.0]);
        let c = scan_f32(&r, 20.0, 0.01);
        assert_eq!(c.len(), 2);
        let mut cands = c.clone();
        let mut narrows = 0;
        for hp in [17.0, 15.0, 9.0] {
            set(&mut r, c[0], hp);
            set(&mut r, c[1], hp);
            cands = narrow(&r, &cands, hp, 0.01);
            narrows += 1;
        }
        let readings: Vec<Option<f32>> = cands.iter().map(|&a| read_f32(&r, a)).collect();
        assert_eq!(agreed_value(&readings, narrows, 0.001), Some(9.0));
        set(&mut r, c[1], 3.0);
        let readings: Vec<Option<f32>> = cands.iter().map(|&a| read_f32(&r, a)).collect();
        assert_eq!(agreed_value(&readings, narrows, 0.001), None);
    }

    #[test]
    fn value_scan_then_narrowing_finds_one_address() {
        let mut r = heap(&[20.0, 20.0, 12.0]);
        // Two heroes at 20 hp: two candidates (plus none from noise).
        let c = scan_f32(&r, 20.0, 0.01);
        assert_eq!(c.len(), 2, "{c:x?}");
        // The next save says hero 0 has 14 now.
        set(&mut r, c[0], 14.0);
        let n = narrow(&r, &c, 14.0, 0.01);
        assert_eq!(n, vec![c[0]]);
        assert_eq!(read_f32(&r, n[0]), Some(14.0));
        assert_eq!(read_f32(&r, 0x0), None);
    }

    #[test]
    fn signature_refinds_a_structure_after_it_moved() {
        let r = heap(&[20.0, 17.0]);
        let addr = scan_f32(&r, 17.0, 0.01)[0];
        let p = Pattern::around(&r, addr, 8, 8).unwrap();
        // "Restart": the same layout at another base address.
        let mut moved = r.clone();
        moved[0].base = 0x7700_0000;
        let hits = find_pattern(&moved, &p);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0] + 8 - moved[0].base, addr - r[0].base);
        assert_eq!(
            Pattern::parse("DD AA ?? 01").unwrap().0,
            vec![Some(0xDD), Some(0xAA), None, Some(1)]
        );
        assert!(Pattern::parse("?? ??").is_none());
        assert!(Pattern::parse("ZZ").is_none());
        assert_eq!(
            find_pattern(&r, &Pattern::parse("DD AA 11 ??").unwrap()).len(),
            2
        );
    }

    #[test]
    fn invariants_reject_implausible_readings() {
        let h = |hp, max| UnitRecord {
            hp,
            max_hp: max,
            stress: Some(10.0),
        };
        let e = |hp, max| UnitRecord {
            hp,
            max_hp: max,
            stress: None,
        };
        assert!(validate(&[h(20.0, 33.0)], &[e(5.0, 10.0)], &[], 0.5).is_ok());
        assert!(matches!(
            validate(&[], &[], &[], 0.5),
            Err(Invalid::PartySize(0))
        ));
        assert!(matches!(
            validate(&[h(40.0, 33.0)], &[], &[], 0.5),
            Err(Invalid::Hp { .. })
        ));
        assert!(matches!(
            validate(&[h(f32::NAN, 33.0)], &[], &[], 0.5),
            Err(Invalid::Hp { .. })
        ));
        let mut bad = h(20.0, 33.0);
        bad.stress = Some(900.0);
        assert!(matches!(
            validate(&[bad], &[], &[], 0.5),
            Err(Invalid::Stress { .. })
        ));
        assert!(matches!(
            validate(&[h(20.0, 33.0)], &[], &[Some(25.0)], 0.5),
            Err(Invalid::Disagrees { .. })
        ));
        assert!(matches!(
            validate(&[h(1.0, 2.0)], &[e(1.0, 2.0); 5], &[], 0.5),
            Err(Invalid::EnemyCount(5))
        ));
    }

    #[test]
    fn only_dd1_inside_the_detected_install_is_accepted() {
        let game = r"X:\Steam\steamapps\common\DarkestDungeon";
        assert!(is_dd1_image(
            r"X:\Steam\steamapps\common\DarkestDungeon\_windows\win64\Darkest.exe",
            game
        ));
        assert!(is_dd1_image(
            r"\\?\x:\STEAM\steamapps\common\darkestdungeon\_windows\win64\DARKEST.EXE",
            r"X:/Steam/steamapps/common/DarkestDungeon/"
        ));
        for other in [
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            r"C:\Temp\Darkest.exe",
            r"X:\Steam\steamapps\common\DarkestDungeon\Darkest.exe",
            r"X:\Steam\steamapps\common\DarkestDungeon2\_windows\win64\Darkest.exe",
            "",
        ] {
            assert!(!is_dd1_image(other, game), "{other}");
        }
    }

    #[test]
    fn outputs_inside_save_or_game_folders_are_refused() {
        let forbidden = vec![
            r"X:\Steam\userdata\4242\262060\remote".to_owned(),
            r"X:\Steam\steamapps\common\DarkestDungeon".to_owned(),
        ];
        assert!(inside_any(
            r"X:\Steam\userdata\4242\262060\remote\profile_1",
            &forbidden
        ));
        assert!(inside_any(
            r"x:/STEAM/steamapps/common/DarkestDungeon/logs",
            &forbidden
        ));
        assert!(inside_any(
            r"X:\Steam\steamapps\common\DarkestDungeon",
            &forbidden
        ));
        assert!(!inside_any(
            r"X:\Steam\steamapps\common\DarkestDungeonLogs",
            &forbidden
        ));
        assert!(!inside_any(r"C:\Users\u\dd-watch\mem", &forbidden));
        assert!(!inside_any(r"C:\x", &[String::new()]));
    }

    #[test]
    fn only_the_latest_signature_of_the_running_build_is_kept() {
        let text = r#"{"hero_guid":1,"build":28385,"pattern":"AA ?? BB"}
{"hero_guid":2,"build":28000,"pattern":"CC DD"}
{"hero_guid":1,"build":28385,"pattern":"EE ?? FF"}
garbage
{"hero_guid":3,"build":null,"pattern":"11 22"}
{"hero_guid":4,"build":28385,"pattern":"ZZ"}"#;
        let s = latest_signatures(text, Some(28385));
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].hero_guid, 1);
        assert_eq!(s[0].pattern, Pattern::parse("EE ?? FF").unwrap());
        assert!(latest_signatures(text, None).is_empty());
        assert_eq!(latest_signatures(text, Some(28000)).len(), 1);
    }

    #[test]
    fn fallback_order_is_memory_screen_save() {
        assert_eq!(pick_source(true, true), Source::Memory);
        assert_eq!(pick_source(false, true), Source::Screen);
        assert_eq!(pick_source(false, false), Source::Save);
        assert!(Source::Memory < Source::Screen && Source::Screen < Source::Save);
    }
}
