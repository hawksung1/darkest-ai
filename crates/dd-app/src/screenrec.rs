//! Screen recogniser for the screens the HP-bar reader ([`crate::screen`])
//! cannot see: hamlet, building panels, roster, preparation, camp, loot,
//! curio and the menu. Read-only: it looks at a captured frame and nothing
//! else (rule 1: no input, no files of the game, no memory).
//!
//! ## What it reads
//!
//! Fixed pixel probes on the 16:9 client frame. A probe is a position in
//! normalized frame coordinates (so one table serves every 16:9 size, like
//! [`crate::screen`]) and the colour range its 5x5-pixel patch mean must lie
//! in. The table is **data**, not code: nothing from the game is committed
//! (no screenshot, no colour that a person measured). The committed default
//! table ([`ProbeTable::unmeasured`]) holds only the registry anchor
//! positions with `range: None` ("unmeasured"). Real ranges come from the
//! calibration procedure (`docs/playtest/screen-calibration.md`,
//! [`calib`]) and live in a gitignored local file that the default-off flag
//! `--screen-recog FILE` loads.
//!
//! ## Rules (CLAUDE.md rule 3: no guesses)
//!
//! * A label with any unmeasured probe, or with fewer than
//!   [`MIN_PROBES`] probes, is **not recognisable**: it never matches.
//! * A frame matches a label when at least [`MIN_MATCH_FRACTION`] of its
//!   probes match. Zero matching labels, or two or more (ambiguous), give
//!   "unknown" (`None`), never the nearest label.
//! * Frames that are not 16:9 (within 1 %) or have a short buffer are
//!   unknown.
//! * The stable reading needs [`STREAK`] identical readings in a row; any
//!   unknown frame resets the count (like the combat and actor streaks of
//!   the reader).
//! * Combat and popup from the HP-bar / popup reader win; a calibrated
//!   label may refine a popup to loot or curio, and may replace a bare
//!   `DungeonExplore` by camp (the camp view also shows hero bars and no
//!   enemies) [unverified]. Everything else the reader calls unknown comes
//!   from the probes.
//!
//! Probe labels use the snake-case spellings of the `dd-act` sub-screens
//! (`hamlet`, `abbey`, ..., `prep_party`, `camp_meal`) so a later wiring of
//! the Actuator's `ScreenProbe` can map them one to one; `loot` and `curio`
//! are the popup kinds `PopupLoot` and `PopupChoice`.

use crate::screen::{Context, Frame, PixelOrder};
use dd_core::{Observation, Phase, Screen};

pub mod calib;

/// Identical readings in a row before a reading is reported.
pub const STREAK: u32 = 3;
/// A label needs at least this many probes, all measured.
pub const MIN_PROBES: usize = 8;
/// Share of a label's probes that must match.
pub const MIN_MATCH_FRACTION: f32 = 0.9;
/// Reference frame the normalized probe positions are relative to.
pub const REF_W: f32 = 1280.0;
pub const REF_H: f32 = 720.0;

/// A screen the probes can recognise (those the HP-bar reader cannot).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ScreenLabel {
    Hamlet,
    Abbey,
    Tavern,
    Sanitarium,
    Blacksmith,
    Guild,
    NomadWagon,
    StageCoach,
    Survivalist,
    Graveyard,
    Roster,
    HeroDetail,
    PrepQuest,
    PrepParty,
    PrepProvision,
    CampMeal,
    CampSkills,
    Loot,
    Curio,
    Menu,
}

impl ScreenLabel {
    pub const ALL: &'static [ScreenLabel] = &[
        ScreenLabel::Hamlet,
        ScreenLabel::Abbey,
        ScreenLabel::Tavern,
        ScreenLabel::Sanitarium,
        ScreenLabel::Blacksmith,
        ScreenLabel::Guild,
        ScreenLabel::NomadWagon,
        ScreenLabel::StageCoach,
        ScreenLabel::Survivalist,
        ScreenLabel::Graveyard,
        ScreenLabel::Roster,
        ScreenLabel::HeroDetail,
        ScreenLabel::PrepQuest,
        ScreenLabel::PrepParty,
        ScreenLabel::PrepProvision,
        ScreenLabel::CampMeal,
        ScreenLabel::CampSkills,
        ScreenLabel::Loot,
        ScreenLabel::Curio,
        ScreenLabel::Menu,
    ];

    /// Stable snake-case spelling (logs, probe files).
    pub fn name(self) -> &'static str {
        match self {
            ScreenLabel::Hamlet => "hamlet",
            ScreenLabel::Abbey => "abbey",
            ScreenLabel::Tavern => "tavern",
            ScreenLabel::Sanitarium => "sanitarium",
            ScreenLabel::Blacksmith => "blacksmith",
            ScreenLabel::Guild => "guild",
            ScreenLabel::NomadWagon => "nomad_wagon",
            ScreenLabel::StageCoach => "stage_coach",
            ScreenLabel::Survivalist => "survivalist",
            ScreenLabel::Graveyard => "graveyard",
            ScreenLabel::Roster => "roster",
            ScreenLabel::HeroDetail => "hero_detail",
            ScreenLabel::PrepQuest => "prep_quest",
            ScreenLabel::PrepParty => "prep_party",
            ScreenLabel::PrepProvision => "prep_provision",
            ScreenLabel::CampMeal => "camp_meal",
            ScreenLabel::CampSkills => "camp_skills",
            ScreenLabel::Loot => "loot",
            ScreenLabel::Curio => "curio",
            ScreenLabel::Menu => "menu",
        }
    }

    /// Exact canonical match only.
    pub fn parse(s: &str) -> Option<ScreenLabel> {
        ScreenLabel::ALL.iter().copied().find(|l| l.name() == s)
    }

    /// The planner's coarse screen of this label.
    pub fn coarse(self) -> Screen {
        match self {
            ScreenLabel::Hamlet
            | ScreenLabel::Abbey
            | ScreenLabel::Tavern
            | ScreenLabel::Sanitarium
            | ScreenLabel::Blacksmith
            | ScreenLabel::Guild
            | ScreenLabel::NomadWagon
            | ScreenLabel::StageCoach
            | ScreenLabel::Survivalist
            | ScreenLabel::Graveyard
            | ScreenLabel::Roster
            | ScreenLabel::HeroDetail => Screen::Town,
            ScreenLabel::PrepQuest | ScreenLabel::PrepParty | ScreenLabel::PrepProvision => {
                Screen::Prep
            }
            ScreenLabel::CampMeal | ScreenLabel::CampSkills => Screen::Camp,
            ScreenLabel::Loot | ScreenLabel::Curio => Screen::Popup,
            // Recognised as the menu = "none of the above" (dd-core).
            ScreenLabel::Menu => Screen::Other,
        }
    }
}

/// Inclusive colour range per channel (R, G, B).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColorRange {
    pub lo: [u8; 3],
    pub hi: [u8; 3],
}

impl ColorRange {
    pub fn contains(&self, c: [u8; 3]) -> bool {
        (0..3).all(|i| self.lo[i] <= c[i] && c[i] <= self.hi[i])
    }
}

/// One probe: a position and the colour range expected there.
/// `range: None` is the `unmeasured` state: the probe never matches and its
/// label is not recognisable.
#[derive(Debug, Clone, PartialEq)]
pub struct Probe {
    pub name: String,
    /// Normalized frame coordinates, 0..=1.
    pub x: f32,
    pub y: f32,
    pub range: Option<ColorRange>,
}

/// The probes of one label.
#[derive(Debug, Clone, PartialEq)]
pub struct LabelProbes {
    pub label: ScreenLabel,
    pub probes: Vec<Probe>,
}

impl LabelProbes {
    /// `true` only with enough probes, every one measured.
    pub fn recognisable(&self) -> bool {
        self.probes.len() >= MIN_PROBES && self.probes.iter().all(|p| p.range.is_some())
    }
}

/// All labels' probes. One entry per label.
#[derive(Debug, Clone, PartialEq)]
pub struct ProbeTable {
    pub labels: Vec<LabelProbes>,
}

impl ProbeTable {
    /// The committed default: registry anchor positions, nothing measured.
    /// No label is recognisable.
    pub fn unmeasured() -> ProbeTable {
        use dd_ui::clickables::{self, ScreenContext};
        let anchors = |ctx: ScreenContext, only: Option<&str>| -> Vec<Probe> {
            clickables::registry(ctx)
                .into_iter()
                .filter(|k| only.is_none_or(|n| k.name == n))
                .map(|k| Probe {
                    name: format!("anchor:{}", k.name),
                    x: k.cx / REF_W,
                    y: k.cy / REF_H,
                    range: None,
                })
                .collect()
        };
        let labels = ScreenLabel::ALL
            .iter()
            .map(|&label| LabelProbes {
                label,
                probes: match label {
                    ScreenLabel::Hamlet => anchors(ScreenContext::Town, None),
                    ScreenLabel::Loot => anchors(ScreenContext::Popup, Some("loot_take_all")),
                    _ => Vec::new(),
                },
            })
            .collect();
        ProbeTable { labels }
    }

    /// The labels the table can recognise.
    pub fn recognisable(&self) -> Vec<ScreenLabel> {
        self.labels
            .iter()
            .filter(|l| l.recognisable())
            .map(|l| l.label)
            .collect()
    }
}

fn is_16x9(f: &Frame) -> bool {
    f.height > 0
        && f.width > 0
        && f.pixels.len() >= (f.width as usize) * (f.height as usize) * 4
        && (f.width as f32 / f.height as f32 / (16.0 / 9.0) - 1.0).abs() <= 0.01
}

/// Mean RGB of the odd-sided patch centred on the normalized point; `None`
/// when less than half the patch lies in the frame. The patch is 5x5 px at
/// 1280x720 and scales with the frame.
pub fn patch_mean(f: &Frame, x: f32, y: f32) -> Option<[u8; 3]> {
    let side = (((5.0 * f.width as f32 / REF_W).round() as i64).max(3)) | 1;
    let half = side / 2;
    let cx = (x * f.width as f32).round() as i64;
    let cy = (y * f.height as f32).round() as i64;
    let (mut s, mut n) = ([0u64; 3], 0u64);
    for dy in -half..=half {
        for dx in -half..=half {
            let (px, py) = (cx + dx, cy + dy);
            if px < 0 || py < 0 || px >= f.width as i64 || py >= f.height as i64 {
                continue;
            }
            let i = ((py as usize) * (f.width as usize) + px as usize) * 4;
            let p = f.pixels.get(i..i + 4)?;
            let rgb = match f.order {
                PixelOrder::Rgba => [p[0], p[1], p[2]],
                PixelOrder::Bgra => [p[2], p[1], p[0]],
            };
            for (k, v) in rgb.iter().enumerate() {
                s[k] += u64::from(*v);
            }
            n += 1;
        }
    }
    if n * 2 < (side * side) as u64 {
        return None;
    }
    Some([(s[0] / n) as u8, (s[1] / n) as u8, (s[2] / n) as u8])
}

/// Result of matching one frame against a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Match {
    /// Not 16:9 or a short buffer.
    Unreadable,
    /// No recognisable label matched (includes: nothing calibrated).
    None,
    /// Two or more labels matched: unknown, never a pick.
    Ambiguous,
    One(ScreenLabel),
}

/// Matches against the table with a caller-supplied colour source (a frame
/// patch, or the stored point of a calibration capture). Pure; no state.
pub fn match_by(table: &ProbeTable, colour: impl Fn(&Probe) -> Option<[u8; 3]>) -> Match {
    let mut hits = Vec::new();
    for l in table.labels.iter().filter(|l| l.recognisable()) {
        let ok = l
            .probes
            .iter()
            .filter(|p| p.range.zip(colour(p)).is_some_and(|(r, c)| r.contains(c)))
            .count();
        if ok as f32 >= MIN_MATCH_FRACTION * l.probes.len() as f32 {
            hits.push(l.label);
        }
    }
    match hits.as_slice() {
        [] => Match::None,
        [one] => Match::One(*one),
        _ => Match::Ambiguous,
    }
}

/// Matches a frame against the table.
pub fn match_frame(table: &ProbeTable, f: &Frame) -> Match {
    if !is_16x9(f) {
        return Match::Unreadable;
    }
    match_by(table, |p| patch_mean(f, p.x, p.y))
}

/// Where a reading came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The HP-bar / popup reader.
    Reader,
    /// The calibrated probes.
    Probes,
}

/// One frame's (or a stable) recognition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading {
    pub screen: Screen,
    /// The probe label, when the probes decided or refined it.
    pub label: Option<ScreenLabel>,
    pub source: Source,
}

/// Combines the reader's context with the probe match of the same frame.
/// `None` = unknown.
pub fn combine(ctx: Context, m: Match) -> Option<Reading> {
    let probe = match m {
        Match::One(l) => Some(l),
        _ => None,
    };
    let reader = |screen| {
        Some(Reading {
            screen,
            label: None,
            source: Source::Reader,
        })
    };
    let from_probe = |l: ScreenLabel| {
        Some(Reading {
            screen: l.coarse(),
            label: Some(l),
            source: Source::Probes,
        })
    };
    match ctx {
        Context::Combat => reader(Screen::Combat),
        Context::Popup => match probe {
            Some(l @ (ScreenLabel::Loot | ScreenLabel::Curio)) => from_probe(l),
            _ => reader(Screen::Popup),
        },
        Context::DungeonExplore => match probe {
            Some(l @ (ScreenLabel::CampMeal | ScreenLabel::CampSkills)) => from_probe(l),
            _ => reader(Screen::DungeonExplore),
        },
        Context::Unknown => probe.and_then(from_probe),
    }
}

/// Debounces [`Reading`]s: reported only after [`STREAK`] identical readings
/// in a row.
#[derive(Debug, Default, Clone)]
pub struct Streak {
    last: Option<Reading>,
    count: u32,
}

impl Streak {
    pub fn push(&mut self, r: Option<Reading>) -> Option<Reading> {
        match r {
            None => {
                self.last = None;
                self.count = 0;
                None
            }
            Some(r) => {
                if self.last == Some(r) {
                    self.count = self.count.saturating_add(1);
                } else {
                    self.last = Some(r);
                    self.count = 1;
                }
                (self.count >= STREAK).then_some(r)
            }
        }
    }
}

/// The recogniser the app holds when `--screen-recog` is given.
#[derive(Debug, Clone)]
pub struct ScreenRecogniser {
    table: ProbeTable,
    streak: Streak,
}

impl ScreenRecogniser {
    pub fn new(table: ProbeTable) -> Self {
        ScreenRecogniser {
            table,
            streak: Streak::default(),
        }
    }

    pub fn table(&self) -> &ProbeTable {
        &self.table
    }

    /// One frame plus the context the reader gave it; returns the stable
    /// reading, `None` while unknown or not yet stable.
    pub fn push(&mut self, f: &Frame, ctx: Context) -> Option<Reading> {
        let m = match_frame(&self.table, f);
        self.streak.push(combine(ctx, m))
    }
}

/// The `dd-core` observation of a recognised screen: the screen is set,
/// everything else is left unread. The phase is filled only where the
/// screen implies it (town, prep: town; dungeon, camp: dungeon; combat); a
/// popup or menu does not say what is under it, so no observation is made
/// (rule 3: no guessed phase).
pub fn observation_for(r: &Reading) -> Option<Observation> {
    let phase = match r.screen {
        Screen::Town | Screen::Prep => Phase::Town,
        Screen::DungeonExplore | Screen::Camp => Phase::Dungeon,
        Screen::Combat => Phase::Combat,
        _ => return None,
    };
    let mut o = Observation::empty(phase);
    o.screen = Some(r.screen);
    Some(o)
}

/// One `advice.jsonl` line for a change of the stable recognition
/// (`kind: screen_recog`). `None` = unknown / not stable. Written only when
/// `--screen-recog` is on.
pub fn log_line(unix_ms: u128, r: Option<&Reading>) -> String {
    let obs = r.and_then(observation_for);
    serde_json::json!({
        "kind": "screen_recog",
        "unix_ms": unix_ms.to_string(),
        "screen": r.map(|r| r.screen.name()),
        "label": r.and_then(|r| r.label).map(ScreenLabel::name),
        "source": r.map(|r| match r.source {
            Source::Reader => "reader",
            Source::Probes => "probes",
        }),
        "observation_phase": obs.map(|o| match o.phase {
            Phase::Town => "town",
            Phase::Dungeon => "dungeon",
            Phase::Combat => "combat",
        }),
    })
    .to_string()
}

#[cfg(test)]
mod tests;
