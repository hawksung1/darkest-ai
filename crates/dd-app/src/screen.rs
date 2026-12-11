//! Screen reader: the fast live source of advice mode (user requirement
//! 2026-12-11, D-054 proposed). Reads a captured frame of the game's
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
    Unknown,
}

impl Context {
    pub fn name(self) -> &'static str {
        match self {
            Context::Combat => "combat",
            Context::DungeonExplore => "dungeon_explore",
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
    /// Skill slot (1-4) with the gold "selected" frame; 5 = move.
    pub selected_slot: Option<u8>,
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
            self.selected_slot.unwrap_or(0),
        )
    }
}

// Measured 1280x720 layout.
const REF_W: f32 = 1280.0;
const REF_H: f32 = 720.0;
/// HP bar rows and left edges (width 66 px).
const BAR_ROWS: [f32; 2] = [466.0, 467.0];
const BAR_W: f32 = 66.0;
const HERO_BAR_X: [f32; 4] = [486.0, 382.0, 279.0, 175.0];
const ENEMY_BAR_X: [f32; 4] = [728.0, 832.0, 936.0, 1040.0];
/// Acting-hero bracket row, from the bar's left edge -9 to +72.
const BRACKET_ROW: f32 = 461.0;
/// Selected-skill frame: rows of the top edge band, left edges, width.
const SLOT_TOP_BAND: [f32; 5] = [503.0, 504.0, 505.0, 506.0, 507.0];
const SLOT_X: [f32; 5] = [348.0, 398.5, 449.0, 499.5, 550.0];
const SLOT_W: f32 = 45.0;

fn is_red((r, g, b): (u8, u8, u8)) -> bool {
    r > 150 && g < 60 && b < 60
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

/// HP bar fill: the red run from the bar's left edge, over the bar width;
/// `None` if no red at all (no bar, or an empty bar that cannot be told
/// from the background).
fn bar(f: &Frame, s: &Scale, x0: f32) -> Option<f32> {
    let mut best: Option<f32> = None;
    for &row in &BAR_ROWS {
        let (a, b) = (s.x(x0), s.x(x0 + BAR_W));
        let y = s.y(row);
        let mut run = 0u32;
        let mut red = 0u32;
        for x in a..b {
            match f.rgb(x, y) {
                Some(px) if is_red(px) => {
                    red += 1;
                    run = x - a + 1;
                }
                _ => {}
            }
        }
        let width = (b - a).max(1);
        // At least 2 px of red, mostly contiguous (filters stray pixels).
        if red >= 2 && red * 10 >= run * 8 {
            let r = (run as f32 / width as f32).clamp(0.0, 1.0);
            best = Some(best.map_or(r, |v: f32| v.max(r)));
        }
    }
    best
}

/// Reads one frame. Only 16:9 clients (within 1 %) are read.
pub fn read(f: &Frame) -> ScreenRead {
    let mut out = ScreenRead {
        context: Context::Unknown,
        hero_hp: [None; 4],
        enemy_hp: [None; 4],
        acting_hero_rank: None,
        selected_slot: None,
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
    for (r, (&hx, &ex)) in HERO_BAR_X.iter().zip(&ENEMY_BAR_X).enumerate() {
        out.hero_hp[r] = bar(f, &s, hx);
        out.enemy_hp[r] = bar(f, &s, ex);
    }
    let heroes = out.hero_hp.iter().filter(|v| v.is_some()).count();
    let enemies = out.enemy_hp.iter().filter(|v| v.is_some()).count();
    out.context = match (heroes, enemies) {
        (h, e) if h > 0 && e > 0 => Context::Combat,
        (h, 0) if h > 0 => Context::DungeonExplore,
        _ => Context::Unknown,
    };
    // Acting hero: the rank whose bracket row is most gold (>= 40 % of
    // the bracket width).
    let mut best = (0u32, 0u8);
    for (r, &hx) in HERO_BAR_X.iter().enumerate() {
        let (hit, n) = count_row(f, &s, BRACKET_ROW, hx - 9.0, 81.0, is_gold);
        if n > 0 && hit * 10 >= n * 4 && hit > best.0 {
            best = (hit, r as u8 + 1);
        }
    }
    out.acting_hero_rank = (best.1 > 0).then_some(best.1);
    if out.context == Context::Combat {
        // The frame pulses: some frames show three gold rows at the top
        // edge, others one (play-test probes: rows 504-506 for one hero,
        // only 506 for another). The best row of the top band decides.
        let mut sel = (0u32, 0u8);
        for (k, &x0) in SLOT_X.iter().enumerate() {
            let mut best_row = 0u32;
            let mut width = 0u32;
            for row in SLOT_TOP_BAND {
                let (h, m) = count_row(f, &s, row, x0 + 4.0, SLOT_W - 8.0, is_gold);
                best_row = best_row.max(h);
                width = width.max(m);
            }
            if width > 0 && best_row * 10 >= width * 6 && best_row > sel.0 {
                sel = (best_row, k as u8 + 1);
            }
        }
        out.selected_slot = (sel.1 > 0).then_some(sel.1);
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
        pub px: Vec<u8>,
    }

    impl Painter {
        pub(crate) fn new(w: u32, h: u32) -> Self {
            let mut px = vec![0u8; (w * h * 4) as usize];
            for p in px.as_chunks_mut::<4>().0 {
                *p = [20, 18, 16, 255];
            }
            Painter { w, h, px }
        }
        fn put(&mut self, x: f32, y: f32, rgb: (u8, u8, u8)) {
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
                    let c = if (i as f32) < fill * 66.0 {
                        (200, 20, 20)
                    } else {
                        (40, 30, 30)
                    };
                    self.put(x0 + i as f32, y, c);
                }
            }
        }
        pub(crate) fn hero(&mut self, rank: usize, fill: f32) {
            self.bar(HERO_BAR_X[rank - 1], fill);
        }
        pub(crate) fn enemy(&mut self, rank: usize, fill: f32) {
            self.bar(ENEMY_BAR_X[rank - 1], fill);
        }
        pub(crate) fn acting(&mut self, rank: usize) {
            let x0 = HERO_BAR_X[rank - 1] - 9.0;
            for y in 456..=461 {
                for i in 0..81 {
                    self.put(x0 + i as f32, y as f32, (230, 180, 90));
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
