//! Layout: turns a [`HudModel`] into a resolution-independent [`Scene`] of
//! rects and text runs in overlay pixels. Sizes scale with the client
//! height (reference 1080 px) so the panel covers the same share of the
//! screen at 720p and 4K; highlights come from normalized anchors.

use crate::anchors::{AnchorId, AnchorSet};
use crate::geom::{FrameTransform, PxRect};
use crate::i18n::{Catalog, Message};
use crate::model::{HeadlineScopes, HudModel, ScoreKind, ValueKind, WinEstimate};
use crate::text::{FontSet, Weight};

/// Straight (not premultiplied) RGBA.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

pub mod palette {
    use super::Rgba;
    pub const PANEL_BG: Rgba = Rgba(16, 13, 11, 214);
    pub const PANEL_BORDER: Rgba = Rgba(176, 138, 74, 230);
    pub const TEXT: Rgba = Rgba(236, 229, 214, 255);
    pub const DIM: Rgba = Rgba(168, 158, 142, 255);
    pub const GOLD: Rgba = Rgba(222, 178, 92, 255);
    pub const BAR_BG: Rgba = Rgba(255, 255, 255, 30);
    pub const ACTION_BAR: Rgba = Rgba(186, 52, 42, 200);
    pub const WIN_BAR: Rgba = Rgba(222, 178, 92, 230);
    pub const TOP_ROW: Rgba = Rgba(222, 178, 92, 36);
    pub const BADGE_BG: Rgba = Rgba(206, 118, 36, 235);
    pub const BADGE_TEXT: Rgba = Rgba(24, 16, 8, 255);
    pub const SECOND: Rgba = Rgba(205, 205, 215, 210);
    pub const THIRD: Rgba = Rgba(196, 128, 76, 220);
    pub const DIVIDER: Rgba = Rgba(176, 138, 74, 90);
}

/// One thing to draw, in overlay pixels.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Rect {
        rect: PxRect,
        radius: f32,
        fill: Option<Rgba>,
        /// Color and width of the outline.
        stroke: Option<(Rgba, f32)>,
    },
    Text {
        x: f32,
        baseline: f32,
        text: String,
        px: f32,
        weight: Weight,
        color: Rgba,
        /// Measured advance width (for bounds checks).
        width: f32,
    },
}

/// The laid-out HUD for one overlay size.
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    pub width: u32,
    pub height: u32,
    /// Panel rect (the ranked-action box with the readouts).
    pub panel: PxRect,
    /// Highlight rects drawn (empty when anchors are untrusted).
    pub highlights: Vec<PxRect>,
    /// Anchors whose badge was drawn in this scene (M3: what a presented
    /// frame actually showed).
    pub badge_anchors: Vec<AnchorId>,
    /// Keys of the notes this scene really draws, in order: the notes the
    /// layout kept after fitting the panel, and none when the panel is not
    /// shown (review A3 of PR #86: what a presented frame showed, not what
    /// the model asked for).
    pub note_keys: Vec<String>,
    /// The badges drawn, with the whole percent each one shows
    /// ([`ScoreKind::BestPress`] with a readable number; `None` = rank only
    /// or another score kind). A badge on a clickable is what D-070 asks for
    /// before a click; the corner box is not.
    pub badges_drawn: Vec<DrawnBadge>,
    /// The ranked rows the panel drew, in order (empty when the panel is
    /// off). This is what a presented frame really showed: the heartbeat's
    /// badge number and dwell clock come from it, never from the model.
    pub rows: Vec<DrawnRow>,
    /// The "other: x%" line drawn under the rows (0 = none).
    pub other_drawn: u32,
    /// The named reason drawn in place of the rows when nothing could be
    /// ranked (`None` when rows are shown or the panel is off).
    pub na_drawn: Option<String>,
    /// UI scale used (1.0 = 1080 px tall client).
    pub scale: f32,
    /// Painter's order.
    pub items: Vec<Item>,
}

/// One badge as drawn on a clickable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrawnBadge {
    pub anchor: AnchorId,
    /// The whole percent drawn on it (`None`: no percent shown).
    pub pct: Option<u8>,
}

/// One ranked row as drawn in the panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrawnRow {
    /// 1 = top row.
    pub rank: u8,
    /// The translated label that was drawn.
    pub label: String,
    /// Locale-independent identity of the row: the label's message key and
    /// arguments (`walk-to` with `area` = the area key for a walk row).
    pub label_key: String,
    pub label_args: Vec<(String, String)>,
    /// The whole percent drawn ([`ScoreKind::BestPress`] rows with a
    /// readable value; `None` = "n/a" or another score kind).
    pub pct: Option<u8>,
    /// The confirm marker was drawn on this row.
    pub confirm: bool,
    /// The translated short reason that was drawn under the row.
    pub reason: Option<String>,
}

impl Scene {
    /// A text snapshot of the scene for exact comparison in tests: every
    /// rect (position, radius, colors) and every text run (position, size,
    /// weight, color, measured width and the string itself), one per line,
    /// coordinates to 0.1 px. Unlike a pixel diff it catches a changed
    /// digit, a reordered row or another mode pill however few pixels move.
    pub fn snapshot(&self) -> String {
        use std::fmt::Write as _;
        let c = |c: Rgba| format!("#{:02x}{:02x}{:02x}{:02x}", c.0, c.1, c.2, c.3);
        let r = |r: &PxRect| format!("{:.1},{:.1} {:.1}x{:.1}", r.x, r.y, r.w, r.h);
        let mut out = String::new();
        let _ = writeln!(
            out,
            "scene {}x{} scale {:.4} panel {}",
            self.width,
            self.height,
            self.scale,
            r(&self.panel)
        );
        for h in &self.highlights {
            let _ = writeln!(out, "highlight {}", r(h));
        }
        for it in &self.items {
            let _ = match it {
                Item::Rect {
                    rect,
                    radius,
                    fill,
                    stroke,
                } => writeln!(
                    out,
                    "rect {} r{:.1} fill {} stroke {}",
                    r(rect),
                    radius,
                    fill.map(c).unwrap_or_else(|| "-".into()),
                    stroke
                        .map(|(col, w)| format!("{}@{w:.1}", c(col)))
                        .unwrap_or_else(|| "-".into()),
                ),
                Item::Text {
                    x,
                    baseline,
                    text,
                    px,
                    weight,
                    color,
                    width,
                } => writeln!(
                    out,
                    "text {x:.1},{baseline:.1} {px:.1}px {weight:?} {} w{width:.1} {text:?}",
                    c(*color)
                ),
            };
        }
        out
    }
}

/// Which corner of the client area the panel sits in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LayoutOptions {
    pub corner: Corner,
    /// Gap from the client edges, as a fraction of the client height.
    pub margin: f32,
    /// User scale on top of the automatic one (settings).
    pub user_scale: f32,
    /// Most rows in the ranked-action box (design 11.1: default 8).
    pub max_rows: usize,
    /// The panel never gets wider than this fraction of the client width.
    pub max_panel_width_frac: f32,
    /// Lower bound of the automatic scale, so text stays readable in small
    /// game windows. The Win32 layer sets it to `0.85 * dpi / 96`.
    pub min_scale: f32,
    /// How many of the top actions get highlights.
    pub highlight_ranks: usize,
    /// Draw highlights from an untrusted (uncalibrated) anchor set. Only the
    /// demo sets this; the product never does (design 11.1).
    pub draw_untrusted_anchors: bool,
    /// Which headline readouts are drawn (setting `headline_scopes`, design
    /// 8). A hidden scope takes no space.
    pub headline_scopes: HeadlineScopes,
    /// Draw the panel (default). Off while a popup covers the game: only
    /// the badges are drawn, and the panel never covers a popup button.
    pub show_panel: bool,
}

impl Default for LayoutOptions {
    fn default() -> Self {
        LayoutOptions {
            corner: Corner::TopRight,
            margin: 0.02,
            user_scale: 1.0,
            max_rows: 8,
            max_panel_width_frac: 0.42,
            min_scale: 0.85,
            highlight_ranks: 3,
            draw_untrusted_anchors: false,
            headline_scopes: HeadlineScopes::Both,
            show_panel: true,
        }
    }
}

impl LayoutOptions {
    /// The options with every number forced into a sane range; non-finite
    /// values fall back to the defaults. `layout` always uses this, so a
    /// bad settings file cannot move the panel off screen.
    pub fn sanitized(&self) -> LayoutOptions {
        let d = LayoutOptions::default();
        let fix = |v: f32, lo: f32, hi: f32, dflt: f32| {
            if v.is_finite() { v.clamp(lo, hi) } else { dflt }
        };
        LayoutOptions {
            corner: self.corner,
            margin: fix(self.margin, 0.0, 0.2, d.margin),
            user_scale: fix(self.user_scale, 0.5, 2.0, d.user_scale),
            max_rows: self.max_rows.min(32),
            max_panel_width_frac: fix(self.max_panel_width_frac, 0.1, 1.0, d.max_panel_width_frac),
            min_scale: fix(self.min_scale, 0.25, 4.0, d.min_scale),
            highlight_ranks: self.highlight_ranks.min(8),
            draw_untrusted_anchors: self.draw_untrusted_anchors,
            headline_scopes: self.headline_scopes,
            show_panel: self.show_panel,
        }
    }
}

// Base sizes at scale 1.0 (1080 px tall client).
const PANEL_W: f32 = 380.0;
const PAD: f32 = 14.0;
const TITLE_H: f32 = 30.0;
const HEADER_H: f32 = 20.0;
const WIN_ROW_H: f32 = 26.0;
const SOURCE_H: f32 = 14.0;
const ROW_H: f32 = 26.0;
/// Extra height of a row's reason line ([`HudModel::row_detail`]).
const DETAIL_H: f32 = 14.0;
const GAP: f32 = 10.0;
const STATUS_H: f32 = 18.0;
const NOTE_H: f32 = 16.0;
const TITLE_PX: f32 = 17.0;
const HEADER_PX: f32 = 12.0;
const BODY_PX: f32 = 14.0;
const PCT_PX: f32 = 15.0;
const SMALL_PX: f32 = 11.5;

/// A probability that is safe to draw: finite and in 0..=1 (a float
/// overshoot of up to 1e-4 is clamped). Anything else is `None` and shows
/// as "n/a" (CLAUDE.md rule 3): the HUD never prints "NaN%" or "170%" and
/// never draws a bar outside its track.
pub fn sane_unit(p: f32) -> Option<f32> {
    const EPS: f32 = 1e-4;
    (p.is_finite() && (-EPS..=1.0 + EPS).contains(&p)).then(|| p.clamp(0.0, 1.0))
}

/// Formats a probability as a whole percent. Never prints a bare "0%" or
/// "100%" for a value strictly between 0 and 1: "<1%" below 0.5 %, ">99%"
/// at or above 99.5 %. `p` must be in 0..=1 ([`sane_unit`]).
pub fn pct_message(p: f32) -> Message {
    if p > 0.0 && p < 0.005 {
        return Message::new("hud-pct-below").arg("value", 1);
    }
    if (0.995..1.0).contains(&p) {
        return Message::new("hud-pct-above").arg("value", 99);
    }
    Message::new("hud-pct").arg("value", format!("{:.0}", p * 100.0))
}

/// Formats an estimate from a finite sample with 95 % interval `ci`:
/// when the point estimate rounds to 0 % or 100 % but the interval does
/// not, it shows the interval bound instead ("<2%", ">98%"), so 200/200
/// wins never reads as a certain "100%".
pub fn estimate_message(p: f32, ci: Option<(f32, f32)>) -> Message {
    let ci = ci.and_then(|(lo, hi)| Some((sane_unit(lo)?, sane_unit(hi)?)));
    if let Some((lo, hi)) = ci {
        if p >= 0.995 && lo < 0.995 {
            let v = (lo * 100.0).floor().clamp(0.0, 99.0) as u32;
            return Message::new("hud-pct-above").arg("value", v);
        }
        if p < 0.005 && hi >= 0.005 {
            let v = (hi * 100.0).ceil().clamp(1.0, 100.0) as u32;
            return Message::new("hud-pct-below").arg("value", v);
        }
    }
    pct_message(p)
}

/// The interval text "95% CI lo–hi%" (bounds rounded outwards).
pub fn ci_message(lo: f32, hi: f32) -> Message {
    Message::new("source-ci")
        .arg("low", (lo * 100.0).floor().clamp(0.0, 100.0) as u32)
        .arg("high", (hi * 100.0).ceil().clamp(0.0, 100.0) as u32)
}

/// The whole percent of a [`ScoreKind::BestPress`] row or badge: `pct`
/// as given, "<1%" when it is 0 but the probability is not, `None` when
/// there is no number.
pub fn best_press_message(prob: Option<f32>, pct: Option<u8>) -> Option<Message> {
    let pct = u32::from(pct?.min(100));
    if pct == 0 && prob.and_then(sane_unit).is_some_and(|p| p > 0.0) {
        return Some(Message::new("hud-pct-below").arg("value", 1));
    }
    Some(Message::new("hud-pct").arg("value", pct))
}

/// A rule score (0..=1) as a plain two-decimal number, not a percentage.
pub fn score_message(p: f32) -> Message {
    Message::new("hud-score").arg("value", format!("{p:.2}"))
}

fn row_value(kind: ScoreKind, a: &crate::model::HudAction, p: f32) -> Message {
    match kind {
        ScoreKind::Probability => pct_message(p),
        ScoreKind::BestPress => {
            best_press_message(Some(p), a.pct).unwrap_or_else(|| "win-na".into())
        }
        ScoreKind::RuleScore | ScoreKind::RankOnly => score_message(p),
    }
}

fn panel_height(
    wins: &[&WinEstimate],
    rows: usize,
    other_line: bool,
    notes: usize,
    detail: bool,
) -> f32 {
    let win: f32 = wins
        .iter()
        .map(|w| WIN_ROW_H + if w.source.is_some() { SOURCE_H } else { 0.0 })
        .sum();
    let row_h = ROW_H + if detail { DETAIL_H } else { 0.0 };
    let rows_h = if rows == 0 {
        ROW_H
    } else {
        rows as f32 * row_h
    } + if other_line { ROW_H } else { 0.0 };
    PAD * 2.0
        + TITLE_H
        + HEADER_H
        + win
        + GAP
        + HEADER_H
        + rows_h
        + GAP
        + STATUS_H
        + notes as f32 * NOTE_H
}

struct Builder<'a> {
    fonts: &'a FontSet,
    s: f32,
    items: Vec<Item>,
}

impl Builder<'_> {
    fn rect(&mut self, r: PxRect, radius: f32, fill: Option<Rgba>, stroke: Option<(Rgba, f32)>) {
        self.items.push(Item::Rect {
            rect: r,
            radius,
            fill,
            stroke,
        });
    }

    /// Text vertically centered in the band `top..top+h`, starting at `x`,
    /// cut to `max_w`. Returns the drawn width.
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        text: &str,
        x: f32,
        top: f32,
        h: f32,
        base_px: f32,
        weight: Weight,
        color: Rgba,
        max_w: f32,
    ) -> f32 {
        let px = (base_px * self.s).round().max(6.0);
        let text = self.fonts.ellipsize(text, px, weight, max_w);
        if text.is_empty() {
            return 0.0;
        }
        let (asc, desc) = self.fonts.line_metrics(px, weight);
        let baseline = (top + (h - (asc - desc)) / 2.0 + asc).round();
        let width = self.fonts.measure(&text, px, weight);
        self.items.push(Item::Text {
            x: x.round(),
            baseline,
            text,
            px,
            weight,
            color,
            width,
        });
        width
    }

    /// Right-aligned variant: text ends at `right`.
    #[allow(clippy::too_many_arguments)]
    fn text_right(
        &mut self,
        text: &str,
        right: f32,
        top: f32,
        h: f32,
        base_px: f32,
        weight: Weight,
        color: Rgba,
        max_w: f32,
    ) -> f32 {
        let px = (base_px * self.s).round().max(6.0);
        let fitted = self.fonts.ellipsize(text, px, weight, max_w);
        let w = self.fonts.measure(&fitted, px, weight);
        self.text(&fitted, right - w, top, h, base_px, weight, color, w + 1.0)
    }

    /// A pill with text, right edge at `right`; returns its width.
    fn pill_right(
        &mut self,
        text: &str,
        right: f32,
        top: f32,
        h: f32,
        fill: Rgba,
        color: Rgba,
    ) -> f32 {
        let s = self.s;
        let px = (SMALL_PX * s).round().max(6.0);
        let tw = self.fonts.measure(text, px, Weight::SemiBold);
        let pw = tw + 12.0 * s;
        let ph = (h * 0.72).round();
        let r = PxRect::new(
            (right - pw).round(),
            (top + (h - ph) / 2.0).round(),
            pw.round(),
            ph,
        );
        self.rect(r, ph / 2.0, Some(fill), None);
        self.text(
            text,
            r.x + 6.0 * s,
            r.y,
            r.h,
            SMALL_PX,
            Weight::SemiBold,
            color,
            tw + 1.0,
        );
        pw
    }
}

/// Lays out `model` for an overlay of `width` x `height` pixels (the game's
/// client area in physical pixels).
pub fn layout(
    model: &HudModel,
    cat: &Catalog,
    fonts: &FontSet,
    anchors: &AnchorSet,
    width: u32,
    height: u32,
    opts: &LayoutOptions,
) -> Scene {
    let opts = &opts.sanitized();
    let (wf, hf) = (width as f32, height as f32);
    let auto = (hf / 1080.0).max(opts.min_scale).clamp(0.5, 4.0);
    let mut s = auto * opts.user_scale;
    s = s.min(opts.max_panel_width_frac * wf / PANEL_W).max(0.25);

    // Fit the panel into 94 % of the height: drop action rows down to one,
    // then notes from the end (lowest priority).
    let wins: Vec<&WinEstimate> = model
        .win
        .iter()
        .filter(|w| opts.headline_scopes.shows(w.scope))
        .collect();
    let mut rows = model.actions.len().min(opts.max_rows);
    let mut notes = model.notes.len();
    // The "other" line carries the mass of every legal action that has no
    // row (design 4 step 5): the model's own remainder plus the rows this
    // layout drops, so the visible column always sums to 100.
    let other_for = |rows: usize| -> u32 {
        if model.score_kind != ScoreKind::BestPress {
            return 0;
        }
        let dropped: u32 = model
            .actions
            .iter()
            .skip(rows)
            .filter_map(|a| a.pct)
            .map(u32::from)
            .sum();
        dropped + u32::from(model.other_pct.unwrap_or(0))
    };
    let fits = |rows: usize, notes| {
        panel_height(&wins, rows, other_for(rows) > 0, notes, model.row_detail) * s <= hf * 0.94
    };
    while rows > 1 && !fits(rows, notes) {
        rows -= 1;
    }
    while notes > 0 && !fits(rows, notes) {
        notes -= 1;
    }
    let pw = (PANEL_W * s).round();
    let other = other_for(rows);
    let ph = (panel_height(&wins, rows, other > 0, notes, model.row_detail) * s).round();
    let m = (opts.margin * hf).round();
    let px = match opts.corner {
        Corner::TopLeft | Corner::BottomLeft => m,
        Corner::TopRight | Corner::BottomRight => wf - m - pw,
    };
    let py = match opts.corner {
        Corner::TopLeft | Corner::TopRight => m,
        Corner::BottomLeft | Corner::BottomRight => hf - m - ph,
    };
    let panel = if opts.show_panel {
        PxRect::new(px.max(0.0), py.max(0.0), pw.min(wf), ph.min(hf))
    } else {
        PxRect::new(0.0, 0.0, 0.0, 0.0)
    };

    let mut b = Builder {
        fonts,
        s,
        items: Vec::new(),
    };

    // Highlights first (under the panel).
    let mut highlights = Vec::new();
    let mut badge_anchors = Vec::new();
    let mut badges_drawn: Vec<DrawnBadge> = Vec::new();
    if anchors.trusted || opts.draw_untrusted_anchors {
        let t = FrameTransform::for_client(wf, hf, anchors.aspect);
        let hl = model
            .badges
            .clone()
            .unwrap_or_else(|| model.highlights(opts.highlight_ranks));
        for h in hl {
            // Unconfirmed positions are never drawn (review M-3).
            if anchors.unverified.contains(&h.anchor) {
                continue;
            }
            let Some(nr) = anchors.get(h.anchor) else {
                continue;
            };
            let r = t.rect(nr);
            let (color, sw) = match h.rank {
                1 => (palette::GOLD, 3.0 * s),
                2 => (palette::SECOND, 2.0 * s),
                _ => (palette::THIRD, 2.0 * s),
            };
            b.rect(r, 6.0 * s, None, Some((color, sw.max(1.0))));
            if !h.badge {
                highlights.push(r);
                continue;
            }
            // "rank · score", the score in the box's own unit: a percentage
            // only for policy probabilities, a two-decimal number for rule
            // scores (the box header says "rule score"), the rank alone
            // when the Brain gives no score.
            let label = match (model.score_kind, h.prob.and_then(sane_unit)) {
                (ScoreKind::Probability, Some(p)) => {
                    format!("{} · {}", h.rank, cat.tr(&pct_message(p)))
                }
                (ScoreKind::BestPress, _) => match best_press_message(h.prob, h.pct) {
                    Some(m) => format!("{} · {}", h.rank, cat.tr(&m)),
                    None => h.rank.to_string(),
                },
                (ScoreKind::RuleScore, Some(p)) => {
                    format!("{} · {}", h.rank, cat.tr(&score_message(p)))
                }
                _ => h.rank.to_string(),
            };
            let bh = (18.0 * s).round();
            let tw = fonts.measure(&label, (SMALL_PX * s).round().max(6.0), Weight::SemiBold);
            // Above the target; below it when that would leave the screen;
            // inside the target's top when the panel would cover it there
            // (play-test: the panel hid the badges of enemy ranks 3-4).
            let mut by = (r.y - bh - 2.0 * s).round();
            if by < 0.0 {
                by = (r.bottom() + 2.0 * s).round();
            }
            let under_panel = |y: f32| {
                r.x < panel.right() && r.right() > panel.x && y < panel.bottom() && y + bh > panel.y
            };
            if under_panel(by) {
                by = (r.y + 2.0 * s).round().max(panel.bottom() + 2.0 * s);
            }
            let badge = PxRect::new(
                r.x.round().clamp(0.0, (wf - tw - 12.0 * s).max(0.0)),
                by.clamp(0.0, (hf - bh).max(0.0)),
                (tw + 12.0 * s).round(),
                bh,
            );
            badge_anchors.push(h.anchor);
            badges_drawn.push(DrawnBadge {
                anchor: h.anchor,
                pct: match (model.score_kind, h.prob.and_then(sane_unit)) {
                    (ScoreKind::BestPress, _) => h
                        .pct
                        .filter(|_| best_press_message(h.prob, h.pct).is_some())
                        .map(|v| v.min(100)),
                    _ => None,
                },
            });
            b.rect(badge, bh / 2.0, Some(color), None);
            b.text(
                &label,
                badge.x + 6.0 * s,
                badge.y,
                bh,
                SMALL_PX,
                Weight::SemiBold,
                palette::BADGE_TEXT,
                tw + 1.0,
            );
            highlights.push(r);
        }
    }

    // No panel (a caller that wants only the badges): stop here. The panel
    // rect is empty, so nothing below could be laid out in it.
    if !opts.show_panel {
        return Scene {
            width,
            height,
            panel,
            highlights,
            badge_anchors,
            note_keys: Vec::new(),
            badges_drawn,
            rows: Vec::new(),
            other_drawn: 0,
            na_drawn: None,
            scale: s,
            items: b.items,
        };
    }

    // Panel.
    b.rect(
        panel,
        8.0 * s,
        Some(palette::PANEL_BG),
        Some((palette::PANEL_BORDER, (1.5 * s).max(1.0))),
    );
    let left = panel.x + PAD * s;
    let right = panel.right() - PAD * s;
    let inner = right - left;
    let mut y = panel.y + PAD * s;

    // Title + mode pill.
    let pill = b.pill_right(
        &cat.tr(&model.mode.message()),
        right,
        y,
        TITLE_H * s,
        palette::GOLD,
        palette::BADGE_TEXT,
    );
    b.text(
        &cat.tr(&"hud-title".into()),
        left,
        y,
        TITLE_H * s,
        TITLE_PX,
        Weight::SemiBold,
        palette::TEXT,
        inner - pill - 8.0 * s,
    );
    y += TITLE_H * s;

    // Win probabilities.
    b.text(
        &cat.tr(&"hud-section-headline".into()),
        left,
        y,
        HEADER_H * s,
        HEADER_PX,
        Weight::Regular,
        palette::DIM,
        inner,
    );
    y += HEADER_H * s;
    let label_w = 112.0 * s;
    let bar_w = 88.0 * s;
    for w in &wins {
        let row_h = WIN_ROW_H * s;
        b.text(
            &cat.tr(&w.scope.message_key().into()),
            left,
            y,
            row_h,
            BODY_PX,
            Weight::Regular,
            palette::TEXT,
            label_w - 4.0 * s,
        );
        let bar = PxRect::new(
            (left + label_w).round(),
            (y + row_h / 2.0 - 4.0 * s).round(),
            bar_w.round(),
            (8.0 * s).round().max(2.0),
        );
        b.rect(bar, bar.h / 2.0, Some(palette::BAR_BG), None);
        let pct_x = bar.right() + 8.0 * s;
        let p = w.p.and_then(sane_unit);
        let pct_text = match p {
            Some(p) => {
                if p > 0.0 {
                    let fill = PxRect::new(bar.x, bar.y, (bar.w * p).max(bar.h).min(bar.w), bar.h);
                    b.rect(fill, bar.h / 2.0, Some(palette::WIN_BAR), None);
                }
                cat.tr(&estimate_message(p, w.ci95))
            }
            None => cat.tr(&"win-na".into()),
        };
        let mut badge_w = 0.0;
        // The badge stays on "n/a" readouts too (design 7).
        if !w.calibrated {
            badge_w = b.pill_right(
                &cat.tr(&"badge-uncalibrated".into()),
                right,
                y,
                row_h,
                palette::BADGE_BG,
                palette::BADGE_TEXT,
            );
        }
        b.text(
            &pct_text,
            pct_x,
            y,
            row_h,
            PCT_PX,
            Weight::SemiBold,
            palette::TEXT,
            (right - badge_w - 4.0 * s - pct_x).max(0.0),
        );
        y += row_h;
        if let Some(src) = w.source {
            let mut line = cat.tr(&src.message());
            if p.is_some()
                && let Some((lo, hi)) = w
                    .ci95
                    .and_then(|(lo, hi)| Some((sane_unit(lo)?, sane_unit(hi)?)))
            {
                line = format!("{line} · {}", cat.tr(&ci_message(lo, hi)));
            }
            b.text(
                &line,
                left + label_w,
                y - 3.0 * s,
                SOURCE_H * s,
                SMALL_PX - 1.0,
                Weight::Regular,
                palette::DIM,
                inner - label_w,
            );
            y += SOURCE_H * s;
        }
    }
    y += GAP * s / 2.0;
    b.rect(
        PxRect::new(left, y.round(), inner, s.max(1.0).round()),
        0.0,
        Some(palette::DIVIDER),
        None,
    );
    y += GAP * s / 2.0;

    // Ranked actions.
    let hint_key = match model.score_kind {
        ScoreKind::Probability => "hud-actions-hint",
        ScoreKind::RuleScore => "hud-actions-hint-rule",
        ScoreKind::BestPress => "hud-actions-hint-best",
        ScoreKind::RankOnly => "hud-actions-hint-rank",
    };
    let hint = b.text_right(
        &cat.tr(&hint_key.into()),
        right,
        y,
        HEADER_H * s,
        SMALL_PX,
        Weight::Regular,
        palette::DIM,
        inner / 2.0,
    );
    b.text(
        &cat.tr(&"hud-section-actions".into()),
        left,
        y,
        HEADER_H * s,
        HEADER_PX,
        Weight::Regular,
        palette::DIM,
        inner - hint - 8.0 * s,
    );
    y += HEADER_H * s;
    let mut drawn_rows: Vec<DrawnRow> = Vec::new();
    let mut na_drawn: Option<String> = None;
    if rows == 0 {
        // A box with nothing ranked names why (missing input, screen not
        // recognised) and shows "n/a" as the number; the generic line
        // stays for models that give no reason.
        let na_w = 48.0 * s;
        let (text, shown_na) = match &model.na_reason {
            Some(m) => (cat.tr(m), true),
            None => (cat.tr(&"hud-actions-empty".into()), false),
        };
        if shown_na {
            b.text_right(
                &cat.tr(&"win-na".into()),
                right,
                y,
                ROW_H * s,
                BODY_PX,
                Weight::SemiBold,
                palette::TEXT,
                na_w,
            );
        }
        b.text(
            &text,
            left,
            y,
            ROW_H * s,
            BODY_PX,
            Weight::Regular,
            palette::DIM,
            if shown_na {
                inner - na_w - 6.0 * s
            } else {
                inner
            },
        );
        if shown_na {
            na_drawn = Some(text);
        }
        y += ROW_H * s;
    }
    let num_w = 22.0 * s;
    let pct_w = 48.0 * s;
    let detail_h = if model.row_detail { DETAIL_H * s } else { 0.0 };
    for (i, a) in model.actions.iter().take(rows).enumerate() {
        let prob = match model.score_kind {
            ScoreKind::RankOnly => None,
            _ => a.prob.and_then(sane_unit),
        };
        let row = PxRect::new(
            left - 6.0 * s,
            y.round(),
            inner + 12.0 * s,
            ((ROW_H * s) + detail_h).round() - s.max(1.0).round(),
        );
        if i == 0 {
            b.rect(row, 4.0 * s, Some(palette::TOP_ROW), None);
        }
        if let Some(p) = prob {
            let bh = (3.0 * s).round().max(1.0);
            let track = PxRect::new(left + num_w, row.bottom() - bh - s, inner - num_w, bh);
            b.rect(track, 0.0, Some(palette::BAR_BG), None);
            if p > 0.0 {
                b.rect(
                    PxRect::new(
                        track.x,
                        track.y,
                        (track.w * p).clamp(1.0, track.w.max(1.0)),
                        bh,
                    ),
                    0.0,
                    Some(palette::ACTION_BAR),
                    None,
                );
            }
        }
        let (weight, color) = if i == 0 {
            (Weight::SemiBold, palette::GOLD)
        } else {
            (Weight::Regular, palette::TEXT)
        };
        // Text band ends above the probability bar at the row bottom.
        let band = (ROW_H - 4.0) * s;
        b.text(
            &(i + 1).to_string(),
            left,
            y,
            band,
            BODY_PX,
            Weight::SemiBold,
            palette::DIM,
            num_w,
        );
        let pct = match prob {
            Some(p) => cat.tr(&row_value(model.score_kind, a, p)),
            None => cat.tr(&"win-na".into()),
        };
        b.text_right(&pct, right, y, band, BODY_PX, weight, color, pct_w);
        let label = cat.tr(&a.label);
        // The confirm marker sits left of the number, on the label line.
        let confirm_w = if model.row_detail && a.confirm {
            b.pill_right(
                &cat.tr(&"row-confirm".into()),
                right - pct_w - 4.0 * s,
                y + 2.0 * s,
                band - 4.0 * s,
                palette::BADGE_BG,
                palette::BADGE_TEXT,
            ) + 6.0 * s
        } else {
            0.0
        };
        b.text(
            &label,
            left + num_w,
            y,
            band,
            BODY_PX,
            weight,
            color,
            inner - num_w - pct_w - 6.0 * s - confirm_w,
        );
        let mut reason_text = None;
        if model.row_detail
            && let Some(r) = &a.reason
        {
            let t = cat.tr(r);
            b.text(
                &t,
                left + num_w,
                y + band - 4.0 * s,
                DETAIL_H * s,
                SMALL_PX - 1.0,
                Weight::Regular,
                palette::DIM,
                inner - num_w - pct_w - 6.0 * s,
            );
            reason_text = Some(t);
        }
        drawn_rows.push(DrawnRow {
            rank: u8::try_from(i + 1).unwrap_or(u8::MAX),
            label,
            label_key: a.label.key.to_string(),
            label_args: a
                .label
                .args
                .iter()
                .map(|(k, v)| ((*k).to_string(), v.clone()))
                .collect(),
            pct: match (model.score_kind, prob) {
                (ScoreKind::BestPress, Some(_)) => a.pct.map(|v| v.min(100)),
                _ => None,
            },
            confirm: model.row_detail && a.confirm,
            reason: reason_text,
        });
        y += ROW_H * s + detail_h;
    }
    if other > 0 {
        let band = (ROW_H - 4.0) * s;
        b.text(
            &cat.tr(&Message::new("hud-pct-other").arg("value", other)),
            left + num_w,
            y,
            band,
            BODY_PX,
            Weight::Regular,
            palette::DIM,
            inner - num_w,
        );
        y += ROW_H * s;
    }
    y += GAP * s / 2.0;
    b.rect(
        PxRect::new(left, y.round(), inner, s.max(1.0).round()),
        0.0,
        Some(palette::DIVIDER),
        None,
    );
    y += GAP * s / 2.0;

    // Status line and notes.
    let na = cat.tr(&"status-na".into());
    let value = model
        .value
        .filter(|v| v.is_finite())
        .map(|v| format!("{v:+.2}"))
        .unwrap_or_else(|| na.clone());
    let latency = model
        .latency_ms
        .filter(|v| v.is_finite())
        .map(|v| format!("{v:.1}"))
        .unwrap_or(na);
    let value_key = match model.value_kind {
        ValueKind::ValueHead => "status-value",
        ValueKind::Heuristic => "status-heuristic",
    };
    let status = [
        cat.tr(&Message::new(value_key).arg("value", value)),
        cat.tr(&Message::new("status-latency").arg("ms", latency)),
    ]
    .join("  ·  ");
    b.text(
        &status,
        left,
        y,
        STATUS_H * s,
        SMALL_PX,
        Weight::Regular,
        palette::DIM,
        inner,
    );
    y += STATUS_H * s;
    for n in model.notes.iter().take(notes) {
        b.text(
            &cat.tr(n),
            left,
            y,
            NOTE_H * s,
            SMALL_PX - 0.5,
            Weight::Regular,
            palette::DIM,
            inner,
        );
        y += NOTE_H * s;
    }

    // The panel is shown here (a hidden panel returned early above), so every
    // kept note is drawn.
    let note_keys: Vec<String> = model
        .notes
        .iter()
        .take(notes)
        .map(|n| n.key.to_string())
        .collect();
    Scene {
        width,
        height,
        panel,
        highlights,
        badge_anchors,
        note_keys,
        badges_drawn,
        rows: drawn_rows,
        other_drawn: other,
        na_drawn,
        scale: s,
        items: b.items,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anchors::AnchorSet;

    pub(crate) const SIZES: [(u32, u32); 6] = [
        (1280, 720),
        (1920, 1080),
        (2560, 1080),
        (3840, 2160),
        (1024, 768),
        (3440, 1440),
    ];

    fn scene(w: u32, h: u32, opts: &LayoutOptions) -> Scene {
        layout(
            &HudModel::sample(),
            &Catalog::english(),
            &FontSet::embedded(),
            &AnchorSet::demo_placeholder(),
            w,
            h,
            opts,
        )
    }

    #[test]
    fn panel_and_text_stay_inside_bounds_at_every_size() {
        let fonts = FontSet::embedded();
        for corner in [
            Corner::TopLeft,
            Corner::TopRight,
            Corner::BottomLeft,
            Corner::BottomRight,
        ] {
            for (w, h) in SIZES {
                let opts = LayoutOptions {
                    corner,
                    ..Default::default()
                };
                let sc = scene(w, h, &opts);
                let screen = PxRect::new(0.0, 0.0, w as f32, h as f32);
                assert!(
                    sc.panel.inside(&screen, 0.5),
                    "{w}x{h} {corner:?} {:?}",
                    sc.panel
                );
                for it in &sc.items {
                    if let Item::Text {
                        x,
                        baseline,
                        px,
                        width,
                        text,
                        weight,
                        ..
                    } = it
                    {
                        let (asc, desc) = fonts.line_metrics(*px, *weight);
                        let r = PxRect::new(*x, baseline - asc, *width, asc - desc);
                        assert!(
                            r.inside(&sc.panel, 1.5),
                            "{w}x{h}: {text:?} {r:?} not in {:?}",
                            sc.panel
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn panel_keeps_its_share_of_the_screen_height() {
        let a = scene(1920, 1080, &LayoutOptions::default());
        let b = scene(3840, 2160, &LayoutOptions::default());
        assert!((b.panel.h / 2160.0 - a.panel.h / 1080.0).abs() < 0.01);
        // Ultrawide: same height as 1080p, same panel size, anchored right.
        let u = scene(2560, 1080, &LayoutOptions::default());
        assert_eq!(u.panel.w, a.panel.w);
        assert!((u.panel.right() - (2560.0 - 0.02 * 1080.0)).abs() < 1.0);
    }

    #[test]
    fn untrusted_anchors_draw_no_highlights_unless_asked() {
        assert!(
            scene(1920, 1080, &LayoutOptions::default())
                .highlights
                .is_empty()
        );
        let opts = LayoutOptions {
            draw_untrusted_anchors: true,
            ..Default::default()
        };
        let sc = scene(2560, 1080, &opts);
        assert_eq!(sc.highlights.len(), 4);
        // Demo anchors are relative to a 16:9 frame: pillarboxed on 21:9.
        assert!(
            sc.highlights
                .iter()
                .all(|r| r.x >= 320.0 && r.right() <= 2240.0)
        );
    }

    #[test]
    fn rows_shrink_on_tiny_clients_and_empty_model_lays_out() {
        let sc = scene(640, 240, &LayoutOptions::default());
        assert!(sc.panel.h <= 240.0);
        let empty = layout(
            &HudModel::empty(),
            &Catalog::english(),
            &FontSet::embedded(),
            &AnchorSet::none(),
            1920,
            1080,
            &LayoutOptions::default(),
        );
        assert!(
            empty
                .items
                .iter()
                .any(|i| matches!(i, Item::Text { text, .. } if text == "No legal actions"))
        );
        assert!(
            empty
                .items
                .iter()
                .filter(|i| matches!(i, Item::Text { text, .. } if text == "n/a"))
                .count()
                >= 2
        );
    }

    #[test]
    fn percent_formatting() {
        let c = Catalog::english();
        assert_eq!(c.tr(&pct_message(0.456)), "46%");
        assert_eq!(c.tr(&pct_message(0.001)), "<1%");
        assert_eq!(c.tr(&pct_message(0.0)), "0%");
        assert_eq!(c.tr(&pct_message(0.996)), ">99%");
        assert_eq!(c.tr(&pct_message(1.0)), "100%");
        assert_eq!(c.tr(&score_message(0.456)), "0.46");
    }

    /// Review M-3: 200/200 rollout wins must not read as a certain "100%".
    #[test]
    fn sample_estimates_never_print_bare_0_or_100() {
        let c = Catalog::english();
        // Wilson 95 % for 200/200 has lower bound ~0.981.
        assert_eq!(c.tr(&estimate_message(1.0, Some((0.981, 1.0)))), ">98%");
        assert_eq!(c.tr(&estimate_message(0.0, Some((0.0, 0.019)))), "<2%");
        assert_eq!(c.tr(&estimate_message(0.5, Some((0.43, 0.57)))), "50%");
        // A bad interval is ignored, not trusted.
        assert_eq!(c.tr(&estimate_message(1.0, Some((f32::NAN, 1.0)))), "100%");
        assert_eq!(c.tr(&ci_message(0.981, 1.0)), "95% CI 98–100%");
    }

    fn texts(sc: &Scene) -> Vec<String> {
        sc.items
            .iter()
            .filter_map(|i| match i {
                Item::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    fn assert_inside_panel(sc: &Scene, fonts: &FontSet) {
        let screen = PxRect::new(0.0, 0.0, sc.width as f32, sc.height as f32);
        assert!(sc.panel.inside(&screen, 0.5), "panel {:?}", sc.panel);
        for it in &sc.items {
            match it {
                Item::Text {
                    x,
                    baseline,
                    px,
                    width,
                    text,
                    weight,
                    ..
                } => {
                    let (asc, desc) = fonts.line_metrics(*px, *weight);
                    let r = PxRect::new(*x, baseline - asc, *width, asc - desc);
                    assert!(r.inside(&screen, 1.5), "{text:?} {r:?} off screen");
                }
                Item::Rect { rect, .. } => {
                    assert!(
                        rect.x.is_finite() && rect.w.is_finite() && rect.inside(&screen, 1.5),
                        "{rect:?} off screen"
                    );
                }
            }
        }
    }

    /// Review M-4: public probability fields with NaN, inf or out-of-range
    /// values show "n/a" and never draw outside their tracks.
    #[test]
    fn bad_numbers_render_as_na_and_bars_stay_in_the_panel() {
        let fonts = FontSet::embedded();
        let mut m = HudModel::sample();
        m.win[0].p = Some(f32::NAN);
        m.win[1].p = Some(f32::INFINITY);
        m.win[1].ci95 = Some((f32::NEG_INFINITY, 4.0));
        m.actions[0].prob = Some(4.0);
        m.actions[1].prob = Some(f32::NAN);
        m.actions[2].prob = Some(-0.3);
        m.value = Some(f32::NAN);
        m.latency_ms = Some(f32::INFINITY);
        for (w, h) in SIZES {
            let opts = LayoutOptions {
                draw_untrusted_anchors: true,
                ..Default::default()
            };
            let sc = layout(
                &m,
                &Catalog::english(),
                &fonts,
                &AnchorSet::demo_placeholder(),
                w,
                h,
                &opts,
            );
            let t = texts(&sc);
            for bad in ["NaN", "inf", "170", "400", "-30", "-0.30", "4.00"] {
                assert!(t.iter().all(|s| !s.contains(bad)), "{bad} in {t:?}");
            }
            assert!(t.iter().filter(|s| *s == "n/a").count() >= 5, "{t:?}");
            // The "uncalibrated" badge stays on both headline readouts even
            // when they show "n/a" (design 7).
            assert_eq!(t.iter().filter(|s| *s == "uncalibrated").count(), 2);
            for it in &sc.items {
                if let Item::Rect { rect, .. } = it
                    && !sc.highlights.iter().any(|h| h == rect)
                    && rect.y >= sc.panel.y
                    && rect.x >= sc.panel.x - 0.5
                {
                    assert!(rect.inside(&sc.panel, 1.0), "{w}x{h}: {rect:?}");
                }
            }
        }
    }

    /// Review A3 of PR #86: `Scene::note_keys` lists the notes the scene
    /// really draws: a note the fitting dropped is absent, and a hidden panel
    /// draws none, whatever the model holds.
    #[test]
    fn note_keys_are_what_the_scene_draws() {
        let fonts = FontSet::embedded();
        let cat = Catalog::english();
        let mut m = HudModel::sample();
        m.notes = (0..60).map(|_| "note-demo".into()).collect();
        m.notes.push("act-confirm".into());
        let sc = layout(
            &m,
            &cat,
            &fonts,
            &AnchorSet::none(),
            1280,
            720,
            &LayoutOptions::default(),
        );
        // 61 notes cannot fit at 720p: the last one (the confirm text) is dropped.
        assert!(
            !sc.note_keys.is_empty() && sc.note_keys.len() < 61,
            "{}",
            sc.note_keys.len()
        );
        assert!(
            !sc.note_keys.iter().any(|k| k == "act-confirm"),
            "dropped note listed"
        );
        // With room it is listed, in order.
        let mut few = HudModel::sample();
        few.notes = vec!["note-demo".into(), "act-confirm".into()];
        let sc = layout(
            &few,
            &cat,
            &fonts,
            &AnchorSet::none(),
            1920,
            1080,
            &LayoutOptions::default(),
        );
        assert_eq!(
            sc.note_keys,
            vec!["note-demo".to_string(), "act-confirm".to_string()]
        );
        // A hidden panel draws no note at all.
        let opts = LayoutOptions {
            show_panel: false,
            ..Default::default()
        };
        let sc = layout(&few, &cat, &fonts, &AnchorSet::none(), 1920, 1080, &opts);
        assert!(sc.note_keys.is_empty());
    }

    /// Review m-7: bad options and too many notes keep everything on screen.
    #[test]
    fn bad_options_and_note_floods_stay_on_screen() {
        let fonts = FontSet::embedded();
        let mut m = HudModel::sample();
        m.notes = (0..60).map(|_| "note-demo".into()).collect();
        let bad = [
            LayoutOptions {
                user_scale: f32::INFINITY,
                ..Default::default()
            },
            LayoutOptions {
                margin: -1.0,
                max_panel_width_frac: -0.5,
                ..Default::default()
            },
            LayoutOptions {
                min_scale: f32::NAN,
                margin: f32::NAN,
                corner: Corner::BottomLeft,
                ..Default::default()
            },
            LayoutOptions {
                max_panel_width_frac: 50.0,
                user_scale: 0.0,
                ..Default::default()
            },
        ];
        for opts in &bad {
            for (w, h) in [(1280, 720), (1920, 1080), (100, 30), (64, 64)] {
                let sc = layout(
                    &m,
                    &Catalog::english(),
                    &fonts,
                    &AnchorSet::none(),
                    w,
                    h,
                    opts,
                );
                if w >= 1280 {
                    assert_inside_panel(&sc, &fonts);
                } else {
                    assert!(sc.panel.x.is_finite() && sc.panel.y.is_finite());
                }
            }
        }
        // At 720p some notes are dropped, the rest fit in the panel.
        let sc = layout(
            &m,
            &Catalog::english(),
            &fonts,
            &AnchorSet::none(),
            1280,
            720,
            &LayoutOptions::default(),
        );
        let notes = texts(&sc).iter().filter(|s| s.starts_with("Demo")).count();
        assert!(notes > 0 && notes < 60, "{notes}");
    }

    /// Review M-2: a rule Brain's softmax is a "rule score", not "policy %",
    /// and a heuristic is not a "value".
    #[test]
    fn rule_scores_and_heuristics_are_labeled_honestly() {
        let mut m = HudModel::sample();
        m.score_kind = ScoreKind::RuleScore;
        m.value_kind = ValueKind::Heuristic;
        let opts = LayoutOptions {
            draw_untrusted_anchors: true,
            ..Default::default()
        };
        let sc = layout(
            &m,
            &Catalog::english(),
            &FontSet::embedded(),
            &AnchorSet::demo_placeholder(),
            1920,
            1080,
            &opts,
        );
        let t = texts(&sc);
        assert!(t.contains(&"rule score".to_owned()), "{t:?}");
        assert!(!t.contains(&"policy %".to_owned()));
        assert!(t.contains(&"0.46".to_owned()));
        assert!(!t.contains(&"46%".to_owned()));
        assert!(t.iter().any(|s| s.starts_with("heuristic +0.42")), "{t:?}");
        assert!(t.iter().all(|s| !s.starts_with("value ")));
        // Badges carry the rule score as a plain number, never as a
        // percentage (user requirement 2026-12-11: every highlighted
        // clickable shows its number; review M-2: no "%" for rule scores).
        assert!(t.contains(&"1 · 0.46".to_owned()), "{t:?}");
        assert!(t.iter().all(|s| !s.contains(" · 46")));
        // The headline is separate: "n/a" and uncalibrated.
        assert!(t.contains(&"n/a".to_owned()));
        assert!(t.contains(&"uncalibrated".to_owned()));
    }

    /// Review m-10: badges of anchors at the top edge stay on screen.
    #[test]
    fn badges_near_the_top_edge_stay_on_screen() {
        use crate::anchors::AnchorId;
        use crate::geom::{AspectPolicy, NRect};
        let mut anchors = AnchorSet::demo_placeholder();
        anchors.aspect = AspectPolicy::Stretch;
        anchors.entries = vec![(AnchorId::SkillSlot(1), NRect::new(0.0, 0.0, 0.05, 0.05))];
        let opts = LayoutOptions {
            draw_untrusted_anchors: true,
            corner: Corner::BottomRight,
            ..Default::default()
        };
        let fonts = FontSet::embedded();
        let sc = layout(
            &HudModel::sample(),
            &Catalog::english(),
            &fonts,
            &anchors,
            1920,
            1080,
            &opts,
        );
        assert_eq!(sc.highlights.len(), 1);
        assert_inside_panel(&sc, &fonts);
    }

    #[test]
    fn snapshot_lists_every_item_and_changes_with_one_digit() {
        let a = scene(1920, 1080, &LayoutOptions::default());
        let snap = a.snapshot();
        assert_eq!(snap.lines().count(), 1 + a.items.len());
        assert!(snap.contains("\"46%\""));
        let mut m = HudModel::sample();
        m.actions[0].prob = Some(0.47);
        let b = layout(
            &m,
            &Catalog::english(),
            &FontSet::embedded(),
            &AnchorSet::demo_placeholder(),
            1920,
            1080,
            &LayoutOptions::default(),
        );
        assert_ne!(snap, b.snapshot());
    }

    fn scene_with(m: &HudModel, opts: &LayoutOptions) -> Vec<String> {
        texts(&layout(
            m,
            &Catalog::english(),
            &FontSet::embedded(),
            &AnchorSet::none(),
            1920,
            1080,
            opts,
        ))
    }

    /// D-068: best-press rows show the whole percents, the header says what
    /// they are, the headline is "n/a" with the badge, and nothing is
    /// negative or says "fight".
    #[test]
    fn best_press_rows_and_headline_text() {
        let t = scene_with(&HudModel::sample(), &LayoutOptions::default());
        assert!(
            t.contains(&"chance this is the best press".to_owned()),
            "{t:?}"
        );
        for p in ["46%", "27%", "11%", "8%", "5%", "2%", "1%"] {
            assert!(t.contains(&p.to_owned()), "{p}: {t:?}");
        }
        assert!(t.contains(&"Clear chance".to_owned()));
        assert!(t.contains(&"This dungeon".to_owned()));
        assert!(t.contains(&"Whole game".to_owned()));
        assert_eq!(t.iter().filter(|s| *s == "n/a").count(), 2);
        assert_eq!(t.iter().filter(|s| *s == "uncalibrated").count(), 2);
        assert!(t.iter().all(|s| !s.to_lowercase().contains("fight")));
        assert!(t.iter().all(|s| !s.starts_with('-')), "{t:?}");
    }

    /// Setting `headline_scopes`: a hidden scope is not drawn and takes no
    /// space; the default shows both.
    #[test]
    fn headline_scopes_setting_hides_a_scope_and_its_space() {
        let m = HudModel::sample();
        let height = |h: HeadlineScopes| {
            let sc = layout(
                &m,
                &Catalog::english(),
                &FontSet::embedded(),
                &AnchorSet::none(),
                1920,
                1080,
                &LayoutOptions {
                    headline_scopes: h,
                    ..Default::default()
                },
            );
            (texts(&sc), sc.panel.h)
        };
        let (both, hb) = height(HeadlineScopes::Both);
        let (exp, he) = height(HeadlineScopes::Expedition);
        let (camp, hc) = height(HeadlineScopes::Campaign);
        assert!(
            both.contains(&"This dungeon".to_owned()) && both.contains(&"Whole game".to_owned())
        );
        assert!(
            exp.contains(&"This dungeon".to_owned()) && !exp.contains(&"Whole game".to_owned())
        );
        assert!(
            camp.contains(&"Whole game".to_owned()) && !camp.contains(&"This dungeon".to_owned())
        );
        assert!(he < hb && hc < hb, "{he} {hc} {hb}");
        assert_eq!(exp.iter().filter(|s| *s == "uncalibrated").count(), 1);
        assert_eq!(HeadlineScopes::default(), HeadlineScopes::Both);
        assert_eq!(
            LayoutOptions::default().headline_scopes,
            HeadlineScopes::Both
        );
    }

    /// Rows beyond the layout's budget (and the model's own remainder) are
    /// summed into the "other" line, so the visible column sums to 100; a
    /// nonzero share that rounds to 0 shows "<1%".
    #[test]
    fn other_line_carries_the_hidden_mass_and_tiny_shares_show_below_1() {
        let m = HudModel::sample();
        let t = scene_with(
            &m,
            &LayoutOptions {
                max_rows: 4,
                ..Default::default()
            },
        );
        // Rows 5-7 (5 + 2 + 1) are not shown.
        assert!(t.contains(&"other: 8%".to_owned()), "{t:?}");
        let shown: u32 = ["46%", "27%", "11%", "8%"]
            .iter()
            .filter(|p| t.contains(&(**p).to_owned()))
            .map(|p| p.trim_end_matches('%').parse::<u32>().unwrap())
            .sum();
        assert_eq!(shown + 8, 100);
        let mut m = HudModel::sample();
        m.other_pct = Some(3);
        let t = scene_with(&m, &LayoutOptions::default());
        assert!(t.contains(&"other: 3%".to_owned()), "{t:?}");
        let mut m = HudModel::sample();
        m.actions[6].pct = Some(0);
        m.actions[6].prob = Some(0.003);
        let t = scene_with(&m, &LayoutOptions::default());
        assert!(t.contains(&"<1%".to_owned()), "{t:?}");
        // No hidden mass: no "other" line.
        let t = scene_with(&HudModel::sample(), &LayoutOptions::default());
        assert!(t.iter().all(|s| !s.starts_with("other")));
    }

    /// What a presented frame reports as drawn percent: only BestPress rows
    /// and badges carry one; other score kinds draw other numbers and report
    /// none, and a row with no readable number reports none.
    #[test]
    fn presented_percents_exist_only_for_best_press() {
        let anchors = AnchorSet::dd1_16x9();
        let draw = |m: &HudModel| {
            layout(
                m,
                &Catalog::english(),
                &FontSet::embedded(),
                &anchors,
                1280,
                720,
                &LayoutOptions::default(),
            )
        };
        let mut m = HudModel::sample();
        m.badges = Some(vec![crate::model::Highlight {
            anchor: AnchorId::EnemyRank(1),
            rank: 1,
            prob: Some(0.46),
            pct: Some(46),
            badge: true,
        }]);
        let sc = draw(&m);
        assert_eq!(sc.rows.first().and_then(|r| r.pct), Some(46));
        assert_eq!(sc.badges_drawn.first().and_then(|b| b.pct), Some(46));
        assert_eq!(sc.rows[0].label_key, "action-skill-enemy");
        for kind in [
            ScoreKind::Probability,
            ScoreKind::RuleScore,
            ScoreKind::RankOnly,
        ] {
            m.score_kind = kind;
            let sc = draw(&m);
            assert!(!sc.rows.is_empty() && !sc.badges_drawn.is_empty());
            assert!(sc.rows.iter().all(|r| r.pct.is_none()), "{kind:?}");
            assert!(sc.badges_drawn.iter().all(|b| b.pct.is_none()), "{kind:?}");
        }
        // BestPress with an unreadable probability: no number drawn.
        m.score_kind = ScoreKind::BestPress;
        m.actions[0].prob = Some(f32::NAN);
        assert_eq!(draw(&m).rows[0].pct, None);
    }
}
