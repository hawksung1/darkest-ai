//! Screen reader: the fast live source of advice mode (user requirement
//! 2026-12-11, D-056 proposed). Reads a captured frame of the game's
//! client area with fixed pixel probes (no ML, no OCR, no memory reading),
//! a few hundred pixel reads per frame:
//!
//! * screen context (combat / dungeon / other) from the HP bars,
//! * HP bar fill of every hero and enemy rank (ratio of the bar width),
//! * the acting hero (gold bracket under its HP bar),
//! * the selected skill slot (gold frame of the skill button).
//!
//! The save stays the source of everything the screen does not show
//! (classes, skills, initiative order, stress) and the ground truth that
//! the screen read is checked against when it arrives (~2.6 s later).
//!
//! Positions are the measured 1280x720 layout (probe runs in
//! `docs/research/advice-mode-playtest.md`), scaled for other 16:9 client
//! sizes; other aspect ratios are not read (`ScreenRead::context` is
//! `Unknown`). Colors: HP red R>150, G<60, B<60; UI gold R>170, G>120,
//! B<110, R-B>80.

/// Pixel channel order of a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelOrder {
    Rgba,
    Bgra,
}

/// A captured frame of the game's client area.
#[derive(Debug, Clone, Copy)]
pub struct Frame<'a> {
    pub width: u32,
    pub height: u32,
    pub order: PixelOrder,
    /// `width * height * 4` bytes, rows top to bottom, no padding.
    pub pixels: &'a [u8],
}

impl Frame<'_> {
    fn rgb(&self, x: u32, y: u32) -> Option<(u8, u8, u8)> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = ((y as usize) * (self.width as usize) + x as usize) * 4;
        let p = self.pixels.get(i..i + 4)?;
        Some(match self.order {
            PixelOrder::Rgba => (p[0], p[1], p[2]),
            PixelOrder::Bgra => (p[2], p[1], p[0]),
        })
    }
}

/// What the screen shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    Combat,
    DungeonExplore,
    /// A modal popup (dimmed surround, centred panel, a dismiss button
    /// probe passed). Takes precedence over every other context. [unverified]
    Popup,
    Unknown,
}

impl Context {
    pub fn name(self) -> &'static str {
        match self {
            Context::Combat => "combat",
            Context::DungeonExplore => "dungeon_explore",
            Context::Popup => "popup",
            Context::Unknown => "unknown",
        }
    }
}

/// One frame's reading.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenRead {
    pub context: Context,
    /// HP bar fill 0..=1 per rank 1-4 (`None` = no bar there).
    pub hero_hp: [Option<f32>; 4],
    pub enemy_hp: [Option<f32>; 4],
    /// Rank (1-4) of the hero with the gold "acting" bracket.
    pub acting_hero_rank: Option<u8>,
    /// Skill slot (1-4) read as selected; 5 = move. `None` when no slot
    /// reads as selected or when the reading is unsure (then
    /// `selection_unknown` is set).
    pub selected_slot: Option<u8>,
    /// The skill bar shows coloured frames that do not single out one slot
    /// (live run 2026-12-13: a gold frame on dazzling light next to green
    /// frames on the heals, with no skill selected), so the selection is
    /// unknown. The click flow then starts with the skill.
    pub selection_unknown: bool,
    /// Fingerprint of the portrait left of the skill bar (the hero whose
    /// skills are shown, i.e. the acting hero during a hero turn): mean
    /// colour of a 6x6 grid. Matched against portraits learned at run
    /// time ([`PortraitBook`]); nothing from the game is stored on disk.
    pub portrait: Option<Portrait>,
    /// Which known dismiss button the popup probes found (only with
    /// `Context::Popup`; `None` when none or more than one matched).
    pub popup_button: Option<PopupButton>,
}

/// 6x6 grid of mean RGB over the skill-bar portrait.
pub type Portrait = [u8; 108];

/// Portrait region at 720p (inside the frame drawn around it).
const PORTRAIT: (f32, f32, f32, f32) = (186.0, 506.0, 48.0, 46.0);

fn portrait(f: &Frame, s: &Scale) -> Option<Portrait> {
    let (x0, y0, w, h) = PORTRAIT;
    let mut out = [0u8; 108];
    let mut lit = 0u32;
    for gy in 0..6 {
        for gx in 0..6 {
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            let cx0 = x0 + w * gx as f32 / 6.0;
            let cy0 = y0 + h * gy as f32 / 6.0;
            for dy in 0..4 {
                for dx in 0..4 {
                    let px = s.x(cx0 + (dx as f32 + 0.5) * w / 24.0);
                    let py = s.y(cy0 + (dy as f32 + 0.5) * h / 24.0);
                    if let Some((pr, pg, pb)) = f.rgb(px, py) {
                        r += u32::from(pr);
                        g += u32::from(pg);
                        b += u32::from(pb);
                        n += 1;
                    }
                }
            }
            let n = n.max(1);
            let i = (gy * 6 + gx) * 3;
            out[i] = (r / n) as u8;
            out[i + 1] = (g / n) as u8;
            out[i + 2] = (b / n) as u8;
            lit += (r + g + b) / n;
        }
    }
    // An empty (black) panel is no portrait.
    (lit > 36 * 40).then_some(out)
}

/// Mean absolute channel difference of two portraits (0..=255).
pub fn portrait_distance(a: &Portrait, b: &Portrait) -> f32 {
    a.iter()
        .zip(b)
        .map(|(x, y)| f32::from(x.abs_diff(*y)))
        .sum::<f32>()
        / 108.0
}

/// Portraits learned during this run, keyed by roster guid. A portrait is
/// learned only when two independent signals (the debounced bracket and
/// the save's next actor) name the same hero, so a wrong turn never
/// teaches a wrong face.
#[derive(Debug, Default, Clone)]
pub struct PortraitBook {
    entries: Vec<(i32, Portrait)>,
}

impl PortraitBook {
    /// Largest distance accepted as the same portrait.
    pub const MATCH: f32 = 12.0;

    pub fn learn(&mut self, guid: i32, p: Portrait) {
        match self.entries.iter_mut().find(|(g, _)| *g == guid) {
            Some(e) => e.1 = p,
            None => self.entries.push((guid, p)),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The guid whose learned portrait is within [`Self::MATCH`] and clearly
    /// nearer than any other (second nearest at least 1.5x further);
    /// `None` when unknown or ambiguous.
    pub fn identify(&self, p: &Portrait) -> Option<i32> {
        let mut d: Vec<(f32, i32)> = self
            .entries
            .iter()
            .map(|(g, q)| (portrait_distance(p, q), *g))
            .collect();
        d.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (best, g) = *d.first()?;
        if best > Self::MATCH {
            return None;
        }
        match d.get(1) {
            Some((second, _)) if *second < best * 1.5 + 2.0 => None,
            _ => Some(g),
        }
    }
}

/// A reading in coarse steps (context, hero HP, enemy HP, actor, slot).
pub type ScreenKey = (u8, [u8; 4], [u8; 4], u8, u8);

impl ScreenRead {
    /// The reading in coarse steps, so tiny bar flicker does not count as
    /// a new state (HP in 5 % steps).
    pub fn key(&self) -> ScreenKey {
        let q = |v: Option<f32>| v.map_or(255, |r| (r * 20.0).round() as u8);
        (
            self.context as u8,
            self.hero_hp.map(q),
            self.enemy_hp.map(q),
            self.acting_hero_rank.unwrap_or(0),
            if self.context == Context::Popup {
                // A popup's button is part of the state: Close -> None or
                // Close -> BottomCentre on otherwise equal reads is a new
                // reading (the heartbeat and the badge must follow).
                match self.popup_button {
                    None => 100,
                    Some(PopupButton::Close) => 101,
                    Some(PopupButton::BottomCentre) => 102,
                }
            } else if self.selection_unknown {
                255
            } else {
                self.selected_slot.unwrap_or(0)
            },
        )
    }
}

// Measured 1280x720 layout.
const REF_W: f32 = 1280.0;
const REF_H: f32 = 720.0;
/// HP bar row and width (66 px at 720p). Bar positions are **not** fixed:
/// the battle camera places the units differently per fight (play-test
/// 2026-12-12: hero bars at x 486/382/279/175 in one fight, 548/433/318/204
/// in another), so bars are found on the row, not looked up.
const BAR_ROW: f32 = 466.0;
const BAR_W: f32 = 66.0;
/// Default layout of the first measured fight (test painter only).
#[cfg(test)]
const HERO_BAR_X: [f32; 4] = [486.0, 382.0, 279.0, 175.0];
#[cfg(test)]
const ENEMY_BAR_X: [f32; 4] = [728.0, 832.0, 936.0, 1040.0];
/// Rows searched for the acting hero's gold bracket (its top edge was seen
/// on rows 448-461 depending on the fight).
const BRACKET_ROWS: std::ops::RangeInclusive<u32> = 440..=476;
/// Selected-skill frame: rows of the top edge band, left edges, width.
const SLOT_TOP_BAND: [f32; 5] = [503.0, 504.0, 505.0, 506.0, 507.0];
const SLOT_X: [f32; 5] = [348.0, 398.5, 449.0, 499.5, 550.0];
const SLOT_W: f32 = 45.0;

fn is_red((r, g, b): (u8, u8, u8)) -> bool {
    r > 150 && g < 60 && b < 60
}

/// The empty part of an HP bar: neutral dark gray (23,23,23 observed).
fn is_bar_empty((r, g, b): (u8, u8, u8)) -> bool {
    (17..=34).contains(&r) && r.abs_diff(g) <= 3 && r.abs_diff(b) <= 3
}

/// Green skill frame (heal skills; 67,171,64 measured).
fn is_frame_green((r, g, b): (u8, u8, u8)) -> bool {
    g > 120 && g > r.saturating_add(50) && g > b.saturating_add(50)
}

/// Cyan skill frame (142,204,198 measured).
fn is_frame_cyan((r, g, b): (u8, u8, u8)) -> bool {
    g > 170 && b > 160 && g > r.saturating_add(40) && b > r.saturating_add(40)
}

fn is_gold((r, g, b): (u8, u8, u8)) -> bool {
    r > 170 && g > 120 && b < 110 && r.saturating_sub(b) > 80
}

struct Scale {
    sx: f32,
    sy: f32,
}

impl Scale {
    fn x(&self, v: f32) -> u32 {
        (v * self.sx).round().max(0.0) as u32
    }
    fn y(&self, v: f32) -> u32 {
        (v * self.sy).round().max(0.0) as u32
    }
}

/// Counts pixels matching `pred` on row `y` (reference coordinates) from
/// `x0` over `w` reference pixels; returns (matches, samples).
fn count_row(
    f: &Frame,
    s: &Scale,
    y: f32,
    x0: f32,
    w: f32,
    pred: fn((u8, u8, u8)) -> bool,
) -> (u32, u32) {
    let (a, b) = (s.x(x0), s.x(x0 + w));
    let yy = s.y(y);
    let mut hit = 0;
    let mut n = 0;
    for x in a..b {
        if let Some(px) = f.rgb(x, yy) {
            n += 1;
            hit += u32::from(pred(px));
        }
    }
    (hit, n)
}

/// An HP bar found on the bar row: left edge, length, red pixels (pixels).
#[derive(Debug, Clone, Copy)]
struct BarRun {
    x0: u32,
    len: u32,
    red: u32,
}

impl BarRun {
    fn center(&self) -> f32 {
        self.x0 as f32 + self.len as f32 / 2.0
    }
    fn fill(&self) -> f32 {
        (self.red as f32 / self.len.max(1) as f32).clamp(0.0, 1.0)
    }
}

/// The uniform gray of a bar's empty part (23,23,23 measured; the dark
/// floor around the bars spreads over 17-34, play-test 2026-12-12).
fn is_bar_gray_tight((r, g, b): (u8, u8, u8)) -> bool {
    (22..=24).contains(&r) && r.abs_diff(g) <= 2 && r.abs_diff(b) <= 2
}

/// The pixel the game blends between the red and the gray part.
fn is_bar_blend((r, g, b): (u8, u8, u8)) -> bool {
    (40..=150).contains(&r) && g < 60 && b < 60
}

/// The empty part of a living hero's bar while a skill that targets allies
/// is selected: the game tints it green (28,38,25 measured, play-test
/// 2026-12-12). Only used inside a bar anchored at its red part.
fn is_bar_empty_tinted((r, g, b): (u8, u8, u8)) -> bool {
    let bounds = |v: u8| (15..=50).contains(&v);
    bounds(r) && bounds(g) && bounds(b) && g >= r + 5 && g >= b + 8
}

/// Every HP bar on the bar row.
///
/// * A living unit's bar starts with red at its left edge (HP fills from
///   the left), so it is anchored at the first red pixel and has the
///   fixed bar length; the gray part is not followed to its end, because
///   the dark floor next to a bar has the same gray and used to make the
///   bar too long to count (play-test 2026-12-12, ambush layout: the
///   vestal's bar read 104-113 px and was dropped).
/// * A bar with no red (a corpse, or a unit at 0 HP) is a run of bar gray
///   about one bar long that is almost all the exact bar gray; a stretch
///   of floor is mixed grays and is refused (the same play-test read a
///   55-60 px floor patch as an empty bar in front of the heroes, which
///   shifted every hero rank by one).
fn find_bars(f: &Frame, s: &Scale) -> Vec<BarRun> {
    let y = s.y(BAR_ROW);
    let want_f = BAR_W * s.sx;
    let want = want_f.round() as u32;
    let (lo, hi) = (
        (want_f * 0.85).floor() as u32,
        (want_f * 1.15).ceil() as u32,
    );
    let max_gap = (3.0 * s.sx).ceil() as u32;
    let px = |x: u32| f.rgb(x, y);
    let mut out = Vec::new();
    let mut x = 0u32;
    while x < f.width {
        let Some(p) = px(x) else { break };
        if is_red(p) {
            let x0 = x;
            // Red extent from the left edge (small gaps tolerated).
            let mut last_red = x0;
            let mut gap = 0u32;
            let mut xx = x0 + 1;
            while xx < f.width {
                match px(xx) {
                    Some(q) if is_red(q) => {
                        last_red = xx;
                        gap = 0;
                    }
                    _ => {
                        gap += 1;
                        if gap > max_gap {
                            break;
                        }
                    }
                }
                xx += 1;
            }
            let red_len = last_red + 1 - x0;
            let end = (x0 + want).min(f.width);
            if red_len > hi {
                // A long red thing (decoration, text), not a bar.
                x = last_red + 1;
                continue;
            }
            let (mut red, mut barlike) = (0u32, 0u32);
            for k in x0..end {
                if let Some(q) = px(k) {
                    if is_red(q) {
                        red += 1;
                        barlike += 1;
                    } else if is_bar_empty(q) || is_bar_blend(q) || is_bar_empty_tinted(q) {
                        barlike += 1;
                    }
                }
            }
            if end - x0 == want && barlike * 100 >= want * 85 {
                out.push(BarRun { x0, len: want, red });
                x = end;
            } else {
                x = last_red + 1;
            }
            continue;
        }
        if !is_bar_empty(p) {
            x += 1;
            continue;
        }
        // Gray run: stops at red (a gray stretch before a living bar is
        // floor) and at more than `max_gap` other pixels.
        let x0 = x;
        let mut last_bar = x;
        let mut tight = 0u32;
        let mut gap = 0u32;
        while x < f.width {
            let Some(q) = px(x) else { break };
            if is_red(q) {
                break;
            }
            if is_bar_empty(q) {
                last_bar = x;
                gap = 0;
                tight += u32::from(is_bar_gray_tight(q));
            } else {
                gap += 1;
                if gap > max_gap {
                    break;
                }
            }
            x += 1;
        }
        let len = last_bar + 1 - x0;
        if (lo..=hi).contains(&len) && tight * 100 >= len * 85 {
            out.push(BarRun { x0, len, red: 0 });
        }
        x = last_bar + 1;
    }
    out
}

/// Known dismiss buttons of modal popups (positions: `dd_ui::clickables::
/// popup_dismiss_targets`, all `verified: false` until a live click test).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopupButton {
    /// Close "X" at the panel's top right (tutorial / item explanation).
    Close,
    /// Bottom-centre button (continue / next / return after loot or results).
    /// Never measured: the one measured popup has no such button.
    BottomCentre,
}

/// Raw popup probe numbers (also printed by `read-png` for calibration).
///
/// First measurement (2026-12-13, tutorial popup "Blood", 1280x720 client,
/// numbers only, no image stored): panel border = 1-2 px gray lines (luma
/// ~30-47) at x 269-270 and 1008-1009 (right) and y 110 / 448-449, bbox
/// x269..1009 y110..449 centred at x ~639, interior pure black, title band
/// of light parchment from y ~114; dim margins mean luma ~5 (max ~100) at
/// x 0-260 and 1020-1280, y 120-440; the bottom HUD (y >= 480) and the round
/// counter at the top stay undimmed; NO continue button, only a close X at
/// (1007,115): a gray ring (luma 38-42, ~31 px across) around a dark-red
/// glyph (131,0,0, ~49 px, bbox x1001-1014 y107-122) that is barely brighter
/// than the ring, so a brightness probe cannot see it. Other popups
/// (loot, results, other tutorials) are [unverified].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PopupMeasures {
    /// Mean luma (0-255) of the dim margins (left x 0-250, right x 1030-1280,
    /// y 120-440).
    pub surround_luma: f32,
    /// Share of margin samples brighter than `POPUP_BRIGHT`.
    pub surround_bright: f32,
    /// Sample rows (of 9) with a thin bright border line near x 255-285 and
    /// another near x 995-1025, mirrored about the screen centre.
    pub edge_rows: u32,
    /// Share of 35 columns (x 300-980) with a bottom border line near y 448.
    pub bottom_border: f32,
    /// Mean luma of the panel interior (x 560-990, y 300-440; measured:
    /// pure black, mean 0, max 34). Bright interiors (estate, provisioning,
    /// inventory-like screens) are not this popup.
    pub interior_luma: f32,
    /// Dark-red glyph pixels (r >= 100, g and b <= 70) around the close site.
    pub close_red: u32,
    /// Share of 32 ring samples (radius 15) that are neutral gray 25-70.
    pub close_ring: f32,
    /// Local contrast of the bottom-centre site (p90 luma of its box minus
    /// the ring median; the box must hold pixels > 110). [unverified]
    pub bottom_contrast: f32,
}

const POPUP_DIM_MEAN: f32 = 60.0;
const POPUP_BRIGHT: i32 = 110;
const POPUP_BRIGHT_MAX: f32 = 0.03;
const POPUP_INTERIOR_MAX: f32 = 15.0;
/// Border line: luma at least this much above the mean of the pixels 5 px
/// to each side (measured peaks 25-45 over a ~5 surround).
const POPUP_LINE_PEAK: i32 = 18;
const POPUP_EDGE_ROWS: u32 = 6;
const POPUP_BOTTOM_FRAC: f32 = 0.6;
const POPUP_CLOSE_RED_MIN: u32 = 20;
const POPUP_CLOSE_RING_MIN: f32 = 0.5;
const POPUP_BUTTON_CONTRAST: f32 = 40.0;
const POPUP_BUTTON_LUMA: i32 = 110;
/// Close button centre (measured, within 2 px of the earlier 1007,113) and
/// bottom-centre button centre (720p).
pub const POPUP_CLOSE_AT: (f32, f32) = (1007.0, 115.0);
const POPUP_BOTTOM_AT: (f32, f32) = (640.0, 672.0);

impl PopupMeasures {
    fn close_ok(&self) -> bool {
        self.close_red >= POPUP_CLOSE_RED_MIN && self.close_ring >= POPUP_CLOSE_RING_MIN
    }
    fn bottom_ok(&self) -> bool {
        self.bottom_contrast >= POPUP_BUTTON_CONTRAST
    }
    pub fn is_popup(&self) -> bool {
        self.surround_luma <= POPUP_DIM_MEAN
            && self.surround_bright <= POPUP_BRIGHT_MAX
            && self.edge_rows >= POPUP_EDGE_ROWS
            && self.bottom_border >= POPUP_BOTTOM_FRAC
            && self.interior_luma <= POPUP_INTERIOR_MAX
            && (self.close_ok() || self.bottom_ok())
    }
    /// The button when exactly one site passed.
    pub fn single_button(&self) -> Option<PopupButton> {
        match (self.close_ok(), self.bottom_ok()) {
            (true, false) => Some(PopupButton::Close),
            (false, true) => Some(PopupButton::BottomCentre),
            _ => None,
        }
    }
}

fn luma((r, g, b): (u8, u8, u8)) -> i32 {
    (r as i32 * 3 + g as i32 * 6 + b as i32) / 10
}

/// Local contrast at a button site: p90 luma of the 29x29 box minus the
/// median luma of the ring around it (bottom-centre site only).
fn button_contrast(f: &Frame, s: &Scale, (cx, cy): (f32, f32)) -> f32 {
    let (mut inner, mut ring) = (Vec::new(), Vec::new());
    let mut dy = -30i32;
    while dy <= 30 {
        let mut dx = -30i32;
        while dx <= 30 {
            let (x, y) = (s.x(cx + dx as f32), s.y(cy + dy as f32));
            if let Some(px) = f.rgb(x, y) {
                if dx.abs() <= 14 && dy.abs() <= 14 {
                    inner.push(luma(px));
                } else if dx.abs() >= 18 || dy.abs() >= 18 {
                    ring.push(luma(px));
                }
            }
            dx += 2;
        }
        dy += 2;
    }
    if inner.len() < 100 || ring.len() < 100 {
        return 0.0;
    }
    inner.sort_unstable();
    ring.sort_unstable();
    let top = inner[inner.len() * 9 / 10];
    if top < POPUP_BUTTON_LUMA {
        return 0.0;
    }
    (top - ring[ring.len() / 2]) as f32
}

/// Luma at reference coordinates (0 outside the frame).
fn luma_at(f: &Frame, s: &Scale, x: f32, y: f32) -> i32 {
    f.rgb(s.x(x), s.y(y)).map_or(0, luma)
}

/// Whether a thin bright line crosses `(x, y)` horizontally: the pixel (or
/// its neighbour) is at least `POPUP_LINE_PEAK` above the mean of the pixels
/// 5 px away on both sides (reference pixels, along `dx`/`dy`).
fn line_peak(f: &Frame, s: &Scale, x: f32, y: f32, dx: f32, dy: f32) -> bool {
    let side =
        (luma_at(f, s, x - 5.0 * dx, y - 5.0 * dy) + luma_at(f, s, x + 5.0 * dx, y + 5.0 * dy)) / 2;
    [-1.0f32, 0.0, 1.0]
        .iter()
        .any(|k| luma_at(f, s, x + k * dx, y + k * dy) - side >= POPUP_LINE_PEAK)
}

/// Popup probes on a 16:9 frame; `None` for other aspects or short buffers.
pub fn popup_measures(f: &Frame) -> Option<PopupMeasures> {
    if f.height == 0 || f.pixels.len() < (f.width as usize) * (f.height as usize) * 4 {
        return None;
    }
    if (f.width as f32 / f.height as f32 / (16.0 / 9.0) - 1.0).abs() > 0.01 {
        return None;
    }
    let s = Scale {
        sx: f.width as f32 / REF_W,
        sy: f.height as f32 / REF_H,
    };
    // Dim margins (the bottom HUD and the top counter stay bright, so only
    // y 120-440 is sampled), every 10 px.
    let (mut sum, mut n, mut bright) = (0i64, 0u32, 0u32);
    for yi in 0..32 {
        for xi in (0..25).chain(103..128) {
            if let Some(px) = f.rgb(s.x(xi as f32 * 10.0 + 5.0), s.y(120.0 + yi as f32 * 10.0)) {
                let l = luma(px);
                sum += l as i64;
                n += 1;
                bright += u32::from(l > POPUP_BRIGHT);
            }
        }
    }
    if n == 0 {
        return None;
    }
    // Side borders: on 9 rows (y 140-420) the strongest thin line near the
    // left and near the right border; mirrored about the centre (639.5).
    let mut edge_rows = 0;
    for r in 0..9 {
        let y = 140.0 + r as f32 * 35.0;
        let find = |lo: f32, hi: f32| -> Option<f32> {
            let mut best: Option<(i32, f32)> = None;
            let mut x = lo;
            while x <= hi {
                let side = (luma_at(f, &s, x - 5.0, y) + luma_at(f, &s, x + 5.0, y)) / 2;
                let peak = [-1.0f32, 0.0, 1.0]
                    .iter()
                    .map(|k| luma_at(f, &s, x + k, y) - side)
                    .max()
                    .unwrap_or(0);
                if peak >= POPUP_LINE_PEAK && best.is_none_or(|(p, _)| peak > p) {
                    best = Some((peak, x));
                }
                x += 1.0;
            }
            best.map(|(_, x)| x)
        };
        if let (Some(lx), Some(rx)) = (find(255.0, 285.0), find(995.0, 1025.0))
            && ((lx + rx) / 2.0 - 639.5).abs() <= 12.0
        {
            edge_rows += 1;
        }
    }
    // Bottom border near y 448 over x 300-980.
    let mut cols = 0u32;
    let mut hit = 0u32;
    let mut x = 300.0;
    while x < 980.0 {
        cols += 1;
        let mut found = false;
        for y in 445..=452 {
            found |= line_peak(f, &s, x, y as f32, 0.0, 1.0);
        }
        hit += u32::from(found);
        x += 20.0;
    }
    // Close site: dark-red glyph pixels in the 21x21 box, gray ring pixels.
    let (cx, cy) = POPUP_CLOSE_AT;
    let mut red = 0u32;
    for dy in -10..=10 {
        for dx in -10..=10 {
            if let Some((r, g, b)) = f.rgb(s.x(cx + dx as f32), s.y(cy + dy as f32))
                && r >= 100
                && g <= 70
                && b <= 70
            {
                red += 1;
            }
        }
    }
    let mut ring_hit = 0u32;
    for k in 0..32 {
        let a = k as f32 * std::f32::consts::TAU / 32.0;
        let (px, py) = (cx + 15.0 * a.cos(), cy + 15.0 * a.sin());
        if let Some((r, g, b)) = f.rgb(s.x(px), s.y(py)) {
            let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
            ring_hit += u32::from((25..=70).contains(&mx) && mx - mn <= 12);
        }
    }
    let (mut isum, mut icnt) = (0i64, 0u32);
    for yi in 0..15 {
        for xi in 0..44 {
            let px = f.rgb(s.x(560.0 + xi as f32 * 10.0), s.y(300.0 + yi as f32 * 10.0));
            if let Some(px) = px {
                isum += luma(px) as i64;
                icnt += 1;
            }
        }
    }
    Some(PopupMeasures {
        interior_luma: isum as f32 / icnt.max(1) as f32,
        surround_luma: sum as f32 / n as f32,
        surround_bright: bright as f32 / n as f32,
        edge_rows,
        bottom_border: hit as f32 / cols.max(1) as f32,
        close_red: red,
        close_ring: ring_hit as f32 / 32.0,
        bottom_contrast: button_contrast(f, &s, POPUP_BOTTOM_AT),
    })
}

/// Reads one frame. Only 16:9 clients (within 1 %) are read.
pub fn read(f: &Frame) -> ScreenRead {
    let mut out = ScreenRead {
        context: Context::Unknown,
        hero_hp: [None; 4],
        enemy_hp: [None; 4],
        acting_hero_rank: None,
        selected_slot: None,
        selection_unknown: false,
        portrait: None,
        popup_button: None,
    };
    if f.height == 0 || f.pixels.len() < (f.width as usize) * (f.height as usize) * 4 {
        return out;
    }
    let aspect = f.width as f32 / f.height as f32;
    if (aspect / (16.0 / 9.0) - 1.0).abs() > 0.01 {
        return out;
    }
    let s = Scale {
        sx: f.width as f32 / REF_W,
        sy: f.height as f32 / REF_H,
    };
    // A modal popup wins over everything below it: bars under the dim
    // overlay may still read (live run 2026-12-13: `dungeon_explore`).
    if let Some(m) = popup_measures(f)
        && m.is_popup()
    {
        out.context = Context::Popup;
        out.popup_button = m.single_button();
        return out;
    }
    let mid = f.width as f32 / 2.0;
    let bars = find_bars(f, &s);
    // Heroes: left half, rank 1 is the rightmost. Enemies: right half, rank
    // 1 is the leftmost.
    let mut heroes: Vec<BarRun> = bars.iter().copied().filter(|b| b.center() < mid).collect();
    heroes.sort_by(|a, b| b.center().total_cmp(&a.center()));
    let mut enemies: Vec<BarRun> = bars.iter().copied().filter(|b| b.center() >= mid).collect();
    enemies.sort_by(|a, b| a.center().total_cmp(&b.center()));
    for (r, b) in heroes.iter().take(4).enumerate() {
        out.hero_hp[r] = Some(b.fill());
    }
    for (r, b) in enemies.iter().take(4).enumerate() {
        out.enemy_hp[r] = Some(b.fill());
    }
    out.context = match (heroes.len(), enemies.len()) {
        (h, e) if h > 0 && e > 0 => Context::Combat,
        (h, 0) if h > 0 => Context::DungeonExplore,
        _ => Context::Unknown,
    };
    // Acting hero: the longest gold run in the bracket band on the heroes'
    // side, at least 60 % of a bar long, assigned to the hero bar whose
    // center is nearest (within 60 % of a bar width).
    let min_run = (BAR_W * s.sx * 0.6) as u32;
    let mut best: Option<(u32, f32)> = None;
    for yr in BRACKET_ROWS {
        let y = s.y(yr as f32);
        let mut x = 0u32;
        while (x as f32) < mid {
            let start = x;
            while (x as f32) < mid && f.rgb(x, y).is_some_and(is_gold) {
                x += 1;
            }
            let len = x - start;
            if len >= min_run && best.is_none_or(|(l, _)| len > l) {
                best = Some((len, start as f32 + len as f32 / 2.0));
            }
            x += 1;
        }
    }
    out.acting_hero_rank = best.and_then(|(_, cx)| {
        heroes
            .iter()
            .take(4)
            .enumerate()
            .map(|(r, b)| (r, (b.center() - cx).abs()))
            .filter(|(_, d)| *d <= BAR_W * s.sx * 0.6)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(r, _)| r as u8 + 1)
    });
    if out.context == Context::Combat {
        out.portrait = portrait(f, &s);
        // Each skill button has a frame whose top edge lies in a short
        // band (it pulses: one to three rows). A gold frame was taken as
        // "selected", but the live run of 2026-12-13 showed gold, green
        // (heals) and cyan frames on several buttons at once with no skill
        // selected. So a slot is read as selected only when it is the ONLY
        // button with a coloured (non-gray) frame and that frame is gold;
        // two or more coloured frames, or a lone non-gold one, make the
        // selection unknown [unverified: no frame with a known selection
        // and several coloured frames has been measured].
        let mut coloured: Vec<(u8, bool)> = Vec::new();
        for (k, &x0) in SLOT_X.iter().enumerate() {
            let mut frame = None;
            for (pred, gold) in [
                (is_gold as fn(_) -> bool, true),
                (is_frame_green, false),
                (is_frame_cyan, false),
            ] {
                let mut best_row = 0u32;
                let mut width = 0u32;
                for row in SLOT_TOP_BAND {
                    let (h, m) = count_row(f, &s, row, x0 + 4.0, SLOT_W - 8.0, pred);
                    best_row = best_row.max(h);
                    width = width.max(m);
                }
                if width > 0 && best_row * 10 >= width * 6 {
                    frame = Some(gold);
                    break;
                }
            }
            if let Some(gold) = frame {
                coloured.push((k as u8 + 1, gold));
            }
        }
        match coloured.as_slice() {
            [] => {}
            [(k, true)] => out.selected_slot = Some(*k),
            _ => out.selection_unknown = true,
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A synthetic 16:9 frame painted with the measured elements.
    pub(crate) struct Painter {
        pub w: u32,
        pub h: u32,
        /// Moves the hero layout (the battle camera does), in 720p pixels.
        pub shift: f32,
        /// Row of the bracket's gold line.
        pub bracket_y: f32,
        pub px: Vec<u8>,
    }

    impl Painter {
        pub(crate) fn new(w: u32, h: u32) -> Self {
            let mut px = vec![0u8; (w * h * 4) as usize];
            for p in px.as_chunks_mut::<4>().0 {
                *p = [20, 8, 6, 255];
            }
            Painter {
                w,
                h,
                shift: 0.0,
                bracket_y: 461.0,
                px,
            }
        }
        pub(crate) fn put(&mut self, x: f32, y: f32, rgb: (u8, u8, u8)) {
            let (sx, sy) = (self.w as f32 / REF_W, self.h as f32 / REF_H);
            let (x0, x1) = ((x * sx).round() as u32, ((x + 1.0) * sx).round() as u32);
            let (y0, y1) = ((y * sy).round() as u32, ((y + 1.0) * sy).round() as u32);
            for yy in y0..y1.max(y0 + 1) {
                for xx in x0..x1.max(x0 + 1) {
                    if xx < self.w && yy < self.h {
                        let i = ((yy * self.w + xx) * 4) as usize;
                        self.px[i..i + 4].copy_from_slice(&[rgb.0, rgb.1, rgb.2, 255]);
                    }
                }
            }
        }
        pub(crate) fn bar(&mut self, x0: f32, fill: f32) {
            for y in [465.0, 466.0, 467.0] {
                for i in 0..66 {
                    let edge = (fill * 66.0).floor() as i32;
                    let c = if (i as f32) < fill * 66.0 {
                        (200, 20, 20)
                    } else if i == edge && i < 65 {
                        // The blended pixel the game draws at the edge.
                        (90, 20, 20)
                    } else {
                        (23, 23, 23)
                    };
                    self.put(x0 + i as f32, y, c);
                }
            }
        }
        /// Dark floor next to the bars: mixed neutral grays as measured in
        /// the ambush frames (19-28 on the bar row).
        pub(crate) fn floor(&mut self, x0: f32, len: usize) {
            const GRAYS: [u8; 9] = [21, 22, 25, 19, 23, 24, 28, 20, 22];
            for y in [465.0, 466.0, 467.0] {
                for i in 0..len {
                    let g = GRAYS[i % GRAYS.len()];
                    self.put(x0 + i as f32, y, (g, g, g));
                }
            }
        }
        pub(crate) fn hero(&mut self, rank: usize, fill: f32) {
            self.bar(HERO_BAR_X[rank - 1] + self.shift, fill);
        }
        pub(crate) fn enemy(&mut self, rank: usize, fill: f32) {
            self.bar(ENEMY_BAR_X[rank - 1], fill);
        }
        pub(crate) fn acting(&mut self, rank: usize) {
            let x0 = HERO_BAR_X[rank - 1] + self.shift - 9.0;
            for y in [self.bracket_y] {
                for i in 0..81 {
                    self.put(x0 + i as f32, y, (230, 180, 90));
                }
            }
        }
        pub(crate) fn selected(&mut self, slot: usize) {
            let x0 = SLOT_X[slot - 1];
            for y in [506.0, 548.0] {
                for i in 0..45 {
                    self.put(x0 + i as f32, y, (230, 180, 90));
                }
            }
        }
        /// The top edge of a skill button's frame in `colour` (row 506,
        /// the row measured on the live-run frames), with `art` rows of
        /// the same colour below it inside the button (bright icon art).
        pub(crate) fn slot_frame(&mut self, slot: usize, colour: (u8, u8, u8), art: u32) {
            let x0 = SLOT_X[slot - 1];
            for i in 0..45 {
                self.put(x0 + i as f32, 506.0, colour);
            }
            for row in 0..art {
                for i in 8..30 {
                    self.put(x0 + i as f32, 507.0 + row as f32, colour);
                }
            }
        }
        pub(crate) fn frame(&self) -> Frame<'_> {
            Frame {
                width: self.w,
                height: self.h,
                order: PixelOrder::Rgba,
                pixels: &self.px,
            }
        }
    }

    #[test]
    fn reads_bars_actor_and_selected_slot_at_720p_and_1080p() {
        for (w, h) in [(1280, 720), (1920, 1080)] {
            let mut p = Painter::new(w, h);
            p.hero(1, 1.0);
            p.hero(2, 0.5);
            p.hero(3, 0.25);
            p.hero(4, 1.0);
            p.enemy(1, 0.8);
            p.enemy(2, 0.3);
            p.acting(3);
            p.selected(2);
            let r = read(&p.frame());
            assert_eq!(r.context, Context::Combat, "{w}x{h}");
            let close = |a: Option<f32>, b: f32| a.is_some_and(|a| (a - b).abs() < 0.04);
            assert!(close(r.hero_hp[0], 1.0), "{:?}", r.hero_hp);
            assert!(close(r.hero_hp[1], 0.5), "{:?}", r.hero_hp);
            assert!(close(r.hero_hp[2], 0.25), "{:?}", r.hero_hp);
            assert!(close(r.enemy_hp[0], 0.8), "{:?}", r.enemy_hp);
            assert!(close(r.enemy_hp[1], 0.3), "{:?}", r.enemy_hp);
            assert_eq!(r.enemy_hp[2], None);
            assert_eq!(r.acting_hero_rank, Some(3));
            assert_eq!(r.selected_slot, Some(2));
        }
    }

    /// Play-test 2026-12-12: another fight placed the heroes 62-114 px
    /// further right and the bracket line on row 456; the reader finds the
    /// bars and the actor anyway.
    #[test]
    fn finds_bars_and_actor_when_the_camera_moves_the_units() {
        for (shift, by) in [(62.0, 456.0), (30.0, 448.0), (-10.0, 470.0)] {
            let mut p = Painter::new(1280, 720);
            p.shift = shift;
            p.bracket_y = by;
            for r in 1..=4 {
                p.hero(r, 0.25 * r as f32);
            }
            p.enemy(1, 0.5);
            p.acting(2);
            let r = read(&p.frame());
            assert_eq!(r.context, Context::Combat);
            assert_eq!(r.acting_hero_rank, Some(2), "shift {shift} row {by}");
            for k in 0..4 {
                let want = 0.25 * (k + 1) as f32;
                assert!(
                    r.hero_hp[k].is_some_and(|v| (v - want).abs() < 0.04),
                    "{:?}",
                    r.hero_hp
                );
            }
        }
    }

    /// Play-test 2026-12-12: with a skill that targets allies selected, the
    /// empty part of the hero bars is tinted green (28,38,25); the bars
    /// must still be read (else the screen falls back to "unknown").
    #[test]
    fn ally_target_tint_on_the_empty_part_still_reads_the_bars() {
        for (w, h) in [(1280, 720), (1920, 1080)] {
            let mut p = Painter::new(w, h);
            for r in 1..=4 {
                p.hero(r, 0.3);
                let x0 = HERO_BAR_X[r - 1];
                for y in [465.0, 466.0, 467.0] {
                    for i in 21..66 {
                        p.put(x0 + i as f32, y, (28, 38, 25));
                    }
                }
            }
            p.enemy(1, 1.0);
            let r = read(&p.frame());
            assert_eq!(r.context, Context::Combat, "{w}x{h}");
            for k in 0..4 {
                assert!(
                    r.hero_hp[k].is_some_and(|v| (v - 0.3).abs() < 0.04),
                    "{w}x{h} {:?}",
                    r.hero_hp
                );
            }
        }
    }

    #[test]
    fn tint_classifier_matches_only_the_measured_green() {
        assert!(is_bar_empty_tinted((28, 38, 25)));
        // Neutral grays (floor, empty bars) and brighter greys never count.
        for g in [23u8, 35, 45, 50, 60] {
            assert!(!is_bar_empty_tinted((g, g, g)), "{g}");
        }
        assert!(!is_bar_empty_tinted((40, 44, 40)));
        assert!(!is_bar_empty_tinted((60, 70, 55)));
        assert!(!is_bar_empty_tinted((10, 20, 10)));
    }

    /// The tint alone (no red part) is not a bar: heroes at 0 HP keep their
    /// gray-only corpse rule, a green patch never anchors a bar.
    #[test]
    fn tint_without_a_red_anchor_is_no_bar() {
        for (w, h) in [(1280, 720), (1920, 1080)] {
            let mut p = Painter::new(w, h);
            for y in [465.0, 466.0, 467.0] {
                for i in 0..66 {
                    p.put(HERO_BAR_X[0] + i as f32, y, (28, 38, 25));
                }
            }
            p.enemy(1, 1.0);
            let r = read(&p.frame());
            assert_eq!(r.hero_hp, [None; 4], "{w}x{h}");
        }
    }

    /// A dark gray or greenish floor patch (35-60) next to the bars neither
    /// becomes a bar nor shifts the ranks.
    #[test]
    fn dark_floor_patches_do_not_shift_ranks() {
        for (w, h) in [(1280, 720), (1920, 1080)] {
            for c in [
                (35u8, 35u8, 35u8),
                (50, 50, 50),
                (60, 60, 60),
                (40, 48, 42),
                (45, 55, 47),
            ] {
                let mut p = Painter::new(w, h);
                for y in [465.0, 466.0, 467.0] {
                    for i in 0..70 {
                        p.put(HERO_BAR_X[0] + 70.0 + i as f32, y, c);
                    }
                }
                for r in 1..=4 {
                    p.hero(r, [0.68, 0.92, 1.0, 0.83][r - 1]);
                }
                p.enemy(1, 1.0);
                p.acting(1);
                let r = read(&p.frame());
                assert_eq!(r.acting_hero_rank, Some(1), "{w}x{h} {c:?}");
                for (k, want) in [0.68, 0.92, 1.0, 0.83].into_iter().enumerate() {
                    assert!(
                        r.hero_hp[k].is_some_and(|v| (v - want).abs() < 0.04),
                        "{w}x{h} {c:?} {:?}",
                        r.hero_hp
                    );
                }
            }
        }
    }

    /// Non-battle screens (no bars, title/town-like dark scene with the
    /// tint colour somewhere) stay Unknown.
    #[test]
    fn non_battle_frames_stay_unknown() {
        for (w, h) in [(1280, 720), (1920, 1080)] {
            let mut p = Painter::new(w, h);
            for y in 300..400 {
                for x in (100..1100).step_by(3) {
                    p.put(x as f32, y as f32, (28, 38, 25));
                }
            }
            assert_eq!(read(&p.frame()).context, Context::Unknown, "{w}x{h}");
        }
    }

    /// Play-test 2026-12-12 (ambush layout): the dark floor around the
    /// hero bars has the bars' gray. A 60 px floor patch in front of the
    /// heroes was read as an empty bar (every rank shifted by one: the
    /// acting plague doctor showed as rank 2 and at 0 HP), and floor
    /// running into a bar's gray part made that bar too long to count.
    #[test]
    fn floor_gray_next_to_the_bars_is_not_a_bar() {
        for (w, h) in [(1280, 720), (1920, 1080)] {
            let mut p = Painter::new(w, h);
            // Floor everywhere on the heroes' side first, bars on top.
            p.floor(100.0, 530);
            for r in 1..=4 {
                p.hero(r, [0.68, 0.92, 1.0, 0.83][r - 1]);
            }
            p.enemy(1, 1.0);
            p.acting(1);
            let r = read(&p.frame());
            assert_eq!(r.context, Context::Combat, "{w}x{h}");
            assert_eq!(r.acting_hero_rank, Some(1), "{w}x{h} {:?}", r.hero_hp);
            for (k, want) in [0.68, 0.92, 1.0, 0.83].into_iter().enumerate() {
                assert!(
                    r.hero_hp[k].is_some_and(|v| (v - want).abs() < 0.04),
                    "{w}x{h} rank {} {:?}",
                    k + 1,
                    r.hero_hp
                );
            }
        }
    }

    /// Play-test 2026-12-12: a corpse's bar is all gray; it still counts,
    /// so the enemies behind it keep their ranks.
    #[test]
    fn a_gray_corpse_bar_keeps_the_enemy_ranks() {
        let mut p = Painter::new(1280, 720);
        for r in 1..=4 {
            p.hero(r, 1.0);
        }
        p.enemy(1, 0.0);
        p.enemy(2, 1.0);
        let r = read(&p.frame());
        assert_eq!(r.context, Context::Combat);
        assert!(r.enemy_hp[0].is_some_and(|v| v < 0.05), "{:?}", r.enemy_hp);
        assert!(r.enemy_hp[1].is_some_and(|v| v > 0.95), "{:?}", r.enemy_hp);
    }

    #[test]
    fn portrait_book_identifies_learned_faces_and_refuses_ambiguity() {
        let mut a = [10u8; 108];
        a[0] = 200;
        let mut b = [10u8; 108];
        b[50] = 250;
        b[51] = 250;
        let mut book = PortraitBook::default();
        assert_eq!(book.identify(&a), None);
        book.learn(1, a);
        book.learn(2, b);
        assert_eq!(book.identify(&a), Some(1));
        assert_eq!(book.identify(&b), Some(2));
        let mut near_a = a;
        near_a[3] = 30;
        assert_eq!(book.identify(&near_a), Some(1));
        assert_eq!(book.identify(&[120u8; 108]), None);
        // Two identical learned faces: ambiguous.
        book.learn(3, a);
        assert_eq!(book.identify(&a), None);
    }

    /// Skill-bar frames measured on the live run of 2026-12-13 (colours
    /// only; no game image is stored): no skill was selected in either.
    const GRAY_DIM: (u8, u8, u8) = (49, 49, 49);
    const GRAY: (u8, u8, u8) = (123, 120, 107);
    const GOLD: (u8, u8, u8) = (214, 182, 75);
    const GREEN: (u8, u8, u8) = (67, 171, 64);
    const CYAN: (u8, u8, u8) = (142, 204, 198);
    const TEAL: (u8, u8, u8) = (42, 72, 70);

    fn combat_painter() -> Painter {
        let mut p = Painter::new(1280, 720);
        for r in 1..=4 {
            p.hero(r, 0.5);
        }
        p.enemy(1, 0.3);
        p.acting(3);
        p
    }

    #[test]
    fn several_coloured_skill_frames_make_the_selection_unknown() {
        // Vestal's turn: unusable skill 1 dim, dazzling light gold with
        // bright icon art below, two heals green, move teal.
        let mut p = combat_painter();
        for (slot, c, art) in [
            (1, GRAY_DIM, 0),
            (2, GOLD, 11),
            (3, GREEN, 0),
            (4, GREEN, 0),
            (5, TEAL, 0),
        ] {
            p.slot_frame(slot, c, art);
        }
        let r = read(&p.frame());
        assert_eq!(r.context, Context::Combat);
        assert_eq!(r.selected_slot, None);
        assert!(r.selection_unknown);
        // Crusader's turn: two gray frames, one gold, one cyan.
        let mut p = combat_painter();
        for (slot, c) in [(1, GRAY), (2, GRAY), (3, GOLD), (4, CYAN), (5, TEAL)] {
            p.slot_frame(slot, c, 0);
        }
        let r = read(&p.frame());
        assert_eq!(r.selected_slot, None);
        assert!(r.selection_unknown);
        assert_ne!(r.key().4, 0, "unknown is its own cache key");
    }

    #[test]
    fn gray_frames_only_read_as_nothing_selected_and_a_lone_gold_frame_as_selected() {
        let mut p = combat_painter();
        for (slot, c) in [(1, GRAY), (2, GRAY), (3, GRAY_DIM), (4, GRAY), (5, TEAL)] {
            p.slot_frame(slot, c, 0);
        }
        let r = read(&p.frame());
        assert_eq!(r.selected_slot, None);
        assert!(!r.selection_unknown);
        p.slot_frame(4, GOLD, 0);
        let r = read(&p.frame());
        assert_eq!(r.selected_slot, Some(4));
        assert!(!r.selection_unknown);
        // A lone green frame is not taken as a selection.
        p.slot_frame(4, GREEN, 0);
        let r = read(&p.frame());
        assert_eq!(r.selected_slot, None);
        assert!(r.selection_unknown);
    }

    #[test]
    fn explore_unknown_and_other_aspects() {
        let mut p = Painter::new(1280, 720);
        p.hero(1, 1.0);
        p.acting(1);
        let r = read(&p.frame());
        assert_eq!(r.context, Context::DungeonExplore);
        assert_eq!(r.selected_slot, None);
        let blank = Painter::new(1280, 720);
        assert_eq!(read(&blank.frame()).context, Context::Unknown);
        let wide = Painter::new(2560, 1080);
        assert_eq!(read(&wide.frame()).context, Context::Unknown);
        // Truncated buffer: nothing read, no panic.
        let f = Frame {
            width: 1280,
            height: 720,
            order: PixelOrder::Bgra,
            pixels: &[0u8; 16],
        };
        assert_eq!(read(&f).context, Context::Unknown);
    }

    // ---- popup: synthetic frames that reproduce the first measurement
    // (numbers only; no game image is stored). Other popups [unverified]. ----

    fn fill(p: &mut Painter, x0: u32, x1: u32, y0: u32, y1: u32, c: (u8, u8, u8)) {
        for y in y0..y1 {
            for x in x0..x1 {
                p.put(x as f32, y as f32, c);
            }
        }
    }

    struct PopupOpts {
        glyph: bool,
        ring: bool,
        bottom_button: bool,
        /// Left border x (270 measured); the right one mirrors it.
        left: u32,
        bottom_border: bool,
        dim: bool,
        interior: (u8, u8, u8),
        /// Row of the bottom border (448 measured).
        bottom_y: u32,
    }

    const MEASURED: PopupOpts = PopupOpts {
        glyph: true,
        ring: true,
        bottom_button: false,
        left: 269,
        bottom_border: true,
        dim: true,
        interior: (0, 0, 0),
        bottom_y: 448,
    };

    /// Tutorial popup as measured: dim reddish margins (mean ~5 luma),
    /// undimmed bottom HUD, a bright round counter at the top, a black panel
    /// x269..1009 y110..449 with 1-2 px gray borders, a parchment title
    /// band, and the close X (gray ring, dark-red glyph) at (1007,115).
    fn popup_frame(o: &PopupOpts) -> Painter {
        let mut p = Painter::new(1280, 720);
        let margin = if o.dim { (15, 0, 0) } else { (150, 140, 120) };
        fill(&mut p, 0, 1280, 0, 720, margin);
        fill(&mut p, 0, 1280, 480, 720, (70, 60, 50));
        fill(&mut p, 620, 660, 8, 40, (216, 200, 160));
        let right = 1278 - o.left; // 1009 for left 269
        let by = o.bottom_y;
        fill(&mut p, o.left + 2, right - 1, 111, by, o.interior);
        fill(&mut p, o.left, o.left + 2, 110, by + 2, (35, 35, 35));
        fill(&mut p, right - 1, right + 1, 110, by + 2, (30, 30, 30));
        fill(&mut p, o.left, right + 1, 110, 111, (30, 30, 30));
        if o.bottom_border {
            fill(&mut p, o.left, right + 1, by, by + 2, (47, 47, 47));
        }
        fill(&mut p, 300, 980, 114, 130, (209, 203, 155));
        if o.ring {
            for k in 0..720 {
                let a = k as f32 * std::f32::consts::TAU / 720.0;
                for r in [14.0f32, 15.0, 16.0] {
                    p.put(1007.0 + r * a.cos(), 115.0 + r * a.sin(), (40, 40, 40));
                }
            }
        }
        if o.glyph {
            for t in 0..14 {
                for dx in [0.0f32, 1.0] {
                    p.put(1001.0 + t as f32 + dx, 107.0 + t as f32, (131, 0, 0));
                    p.put(1014.0 - t as f32 - dx, 107.0 + t as f32, (131, 0, 0));
                }
            }
        }
        if o.bottom_button {
            fill(&mut p, 620, 660, 660, 684, (200, 190, 160));
        }
        p
    }

    fn scaled(base: &Painter, w: u32, h: u32) -> Painter {
        let mut q = Painter::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let (sx, sy) = (x * 1280 / w, y * 720 / h);
                let i = ((sy * 1280 + sx) * 4) as usize;
                let o = ((y * w + x) * 4) as usize;
                q.px[o..o + 4].copy_from_slice(&base.px[i..i + 4]);
            }
        }
        q
    }

    #[test]
    fn the_measured_tutorial_popup_reads_as_popup_with_its_close_button() {
        let base = popup_frame(&MEASURED);
        for (w, h) in [(1280, 720), (1920, 1080)] {
            let p = if w == 1280 {
                popup_frame(&MEASURED)
            } else {
                scaled(&base, w, h)
            };
            let m = popup_measures(&p.frame()).unwrap();
            let r = read(&p.frame());
            assert_eq!(r.context, Context::Popup, "{w}x{h} {m:?}");
            assert_eq!(r.popup_button, Some(PopupButton::Close), "{w}x{h} {m:?}");
            assert_eq!(r.hero_hp, [None; 4]);
        }
        let m = popup_measures(&base.frame()).unwrap();
        assert!(
            m.surround_luma < 20.0 && m.edge_rows == 9 && m.bottom_border > 0.9,
            "{m:?}"
        );
        assert!(m.close_red >= 40 && m.close_ring > 0.8, "{m:?}");
    }

    #[test]
    fn a_popup_over_readable_hero_bars_still_wins() {
        // The HUD below the panel is not dimmed: bars read 62/39/29/53 %.
        let mut p = popup_frame(&MEASURED);
        for (r, fill) in [(1, 0.62), (2, 0.39), (3, 0.29), (4, 0.53)] {
            p.hero(r, fill);
        }
        p.acting(1);
        let r = read(&p.frame());
        assert_eq!(r.context, Context::Popup);
        assert_eq!(r.hero_hp, [None; 4]);
    }

    #[test]
    fn a_continue_button_site_alone_is_the_other_known_button() {
        // Unverified synthetic: a bottom-centre button, no close glyph.
        let r = read(
            &popup_frame(&PopupOpts {
                glyph: false,
                ring: false,
                bottom_button: true,
                ..MEASURED
            })
            .frame(),
        );
        assert_eq!(r.context, Context::Popup);
        assert_eq!(r.popup_button, Some(PopupButton::BottomCentre));
        // Both sites match: a popup, but no single button to click.
        let r = read(
            &popup_frame(&PopupOpts {
                bottom_button: true,
                ..MEASURED
            })
            .frame(),
        );
        assert_eq!(r.context, Context::Popup);
        assert_eq!(r.popup_button, None);
    }

    #[test]
    fn popup_negatives_stay_dungeon_battle_or_unknown() {
        let not_popup = |o: PopupOpts, why: &str| {
            let p = popup_frame(&o);
            assert_ne!(
                read(&p.frame()).context,
                Context::Popup,
                "{why} {:?}",
                popup_measures(&p.frame())
            );
        };
        not_popup(
            PopupOpts {
                glyph: false,
                ..MEASURED
            },
            "ring without the red glyph",
        );
        not_popup(
            PopupOpts {
                ring: false,
                ..MEASURED
            },
            "glyph without the ring",
        );
        not_popup(
            PopupOpts {
                glyph: false,
                ring: false,
                ..MEASURED
            },
            "no button",
        );
        not_popup(
            PopupOpts {
                dim: false,
                ..MEASURED
            },
            "panel on a bright surround",
        );
        not_popup(
            PopupOpts {
                left: 200,
                ..MEASURED
            },
            "borders outside the panel search range",
        );
        not_popup(
            PopupOpts {
                bottom_border: false,
                ..MEASURED
            },
            "no bottom border",
        );
        // Frames that look like other screens (adversarial, synthetic).
        // Estate / town: bright warm scene with the same crest and ring.
        not_popup(
            PopupOpts {
                dim: false,
                interior: (150, 120, 90),
                ..MEASURED
            },
            "estate-like",
        );
        // Provisioning / embark: dim margins, a taller bright panel.
        not_popup(
            PopupOpts {
                interior: (60, 50, 40),
                bottom_y: 600,
                ..MEASURED
            },
            "provisioning-like",
        );
        // Same panel height but a bright interior (inventory grid).
        not_popup(
            PopupOpts {
                interior: (60, 50, 40),
                ..MEASURED
            },
            "bright interior",
        );
        // Pause menu / confirmation: a narrow centred panel.
        not_popup(
            PopupOpts {
                left: 430,
                ..MEASURED
            },
            "narrow panel",
        );
        // Dim dungeon with one hero bar and no panel.
        let mut d = Painter::new(1280, 720);
        fill(&mut d, 0, 1280, 0, 720, (15, 0, 0));
        d.hero(1, 1.0);
        d.acting(1);
        assert_eq!(read(&d.frame()).context, Context::DungeonExplore);
        // Battle with the same dim colours.
        let mut b = Painter::new(1280, 720);
        fill(&mut b, 0, 1280, 0, 720, (15, 0, 0));
        for r in 1..=4 {
            b.hero(r, 0.5);
        }
        b.enemy(1, 0.3);
        assert_eq!(read(&b.frame()).context, Context::Combat);
        // Bright town-like screen, blank screen, other aspect, short buffer.
        let mut t = Painter::new(1280, 720);
        fill(&mut t, 0, 1280, 0, 720, (160, 150, 130));
        assert_eq!(read(&t.frame()).context, Context::Unknown);
        assert_eq!(
            read(&Painter::new(1280, 720).frame()).context,
            Context::Unknown
        );
        let wide = popup_frame(&MEASURED);
        let f = Frame {
            width: 2560,
            height: 1080,
            order: PixelOrder::Rgba,
            pixels: &wide.px,
        };
        assert_eq!(read(&f).context, Context::Unknown);
        assert!(popup_measures(&f).is_none());
        let f = Frame {
            width: 1280,
            height: 720,
            order: PixelOrder::Bgra,
            pixels: &[0u8; 16],
        };
        assert!(popup_measures(&f).is_none());
    }

    #[test]
    fn the_popup_button_is_part_of_the_screen_key() {
        let base = popup_frame(&MEASURED);
        let close = read(&base.frame());
        let none = {
            let mut r = close;
            r.popup_button = None;
            r
        };
        let bottom = {
            let mut r = close;
            r.popup_button = Some(PopupButton::BottomCentre);
            r
        };
        assert_eq!(close.context, Context::Popup);
        assert_ne!(close.key(), none.key());
        assert_ne!(close.key(), bottom.key());
        assert_ne!(none.key(), bottom.key());
        assert_eq!(close.key(), read(&base.frame()).key());
    }

    /// The probe site is the registry's close button centre (one source of
    /// truth for where the X is).
    #[test]
    fn the_close_probe_site_is_the_registry_close_centre() {
        let k = dd_ui::clickables::popup_dismiss_targets()
            .into_iter()
            .find(|k| k.id == dd_ui::AnchorId::PopupDismissClose)
            .unwrap();
        assert_eq!((k.cx, k.cy), POPUP_CLOSE_AT);
    }

    #[test]
    fn key_ignores_small_flicker() {
        let mut a = Painter::new(1280, 720);
        a.hero(1, 0.50);
        a.enemy(1, 1.0);
        let mut b = Painter::new(1280, 720);
        b.hero(1, 0.51);
        b.enemy(1, 1.0);
        assert_eq!(read(&a.frame()).key(), read(&b.frame()).key());
    }
}
