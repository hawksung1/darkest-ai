//! Layout: turns a [`HudModel`] into a resolution-independent [`Scene`] of
//! rects and text runs in overlay pixels. Sizes scale with the client
//! height (reference 1080 px) so the panel covers the same share of the
//! screen at 720p and 4K; highlights come from normalized anchors.

use crate::anchors::AnchorSet;
use crate::geom::{FrameTransform, PxRect};
use crate::i18n::{Catalog, Message};
use crate::model::{HudModel, ScoreKind};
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
    /// UI scale used (1.0 = 1080 px tall client).
    pub scale: f32,
    /// Painter's order.
    pub items: Vec<Item>,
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
            highlight_ranks: 2,
            draw_untrusted_anchors: false,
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
const GAP: f32 = 10.0;
const STATUS_H: f32 = 18.0;
const NOTE_H: f32 = 16.0;
const TITLE_PX: f32 = 17.0;
const HEADER_PX: f32 = 12.0;
const BODY_PX: f32 = 14.0;
const PCT_PX: f32 = 15.0;
const SMALL_PX: f32 = 11.5;

/// Formats a probability as a whole percent ("<1%" for tiny non-zero).
pub fn pct_message(p: f32) -> Message {
    let v = if p > 0.0 && p < 0.005 {
        "<1".to_owned()
    } else {
        format!("{:.0}", p * 100.0)
    };
    Message::new("hud-pct").arg("value", v)
}

fn panel_height(model: &HudModel, rows: usize) -> f32 {
    let win: f32 = model
        .win
        .iter()
        .map(|w| WIN_ROW_H + if w.source.is_some() { SOURCE_H } else { 0.0 })
        .sum();
    let rows_h = if rows == 0 {
        ROW_H
    } else {
        rows as f32 * ROW_H
    };
    PAD * 2.0
        + TITLE_H
        + HEADER_H
        + win
        + GAP
        + HEADER_H
        + rows_h
        + GAP
        + STATUS_H
        + model.notes.len() as f32 * NOTE_H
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
    let (wf, hf) = (width as f32, height as f32);
    let auto = (hf / 1080.0).max(opts.min_scale).clamp(0.5, 4.0);
    let mut s = auto * opts.user_scale.clamp(0.5, 2.0);
    s = s.min(opts.max_panel_width_frac * wf / PANEL_W).max(0.25);

    let mut rows = model.actions.len().min(opts.max_rows);
    while rows > 1 && panel_height(model, rows) * s > hf * 0.94 {
        rows -= 1;
    }
    let pw = (PANEL_W * s).round();
    let ph = (panel_height(model, rows) * s).round();
    let m = (opts.margin * hf).round();
    let px = match opts.corner {
        Corner::TopLeft | Corner::BottomLeft => m,
        Corner::TopRight | Corner::BottomRight => wf - m - pw,
    };
    let py = match opts.corner {
        Corner::TopLeft | Corner::TopRight => m,
        Corner::BottomLeft | Corner::BottomRight => hf - m - ph,
    };
    let panel = PxRect::new(px.max(0.0), py.max(0.0), pw.min(wf), ph.min(hf));

    let mut b = Builder {
        fonts,
        s,
        items: Vec::new(),
    };

    // Highlights first (under the panel).
    let mut highlights = Vec::new();
    if anchors.trusted || opts.draw_untrusted_anchors {
        let t = FrameTransform::for_client(wf, hf, anchors.aspect);
        for h in model.highlights(opts.highlight_ranks) {
            let Some(nr) = anchors.get(h.anchor) else {
                continue;
            };
            let r = t.rect(nr);
            let (color, sw) = if h.rank == 1 {
                (palette::GOLD, 3.0 * s)
            } else {
                (palette::SECOND, 2.0 * s)
            };
            b.rect(r, 6.0 * s, None, Some((color, sw.max(1.0))));
            let label = match h.prob {
                Some(p) => format!("{} · {}", h.rank, cat.tr(&pct_message(p))),
                None => h.rank.to_string(),
            };
            let bh = (18.0 * s).round();
            let tw = fonts.measure(&label, (SMALL_PX * s).round().max(6.0), Weight::SemiBold);
            let badge = PxRect::new(
                r.x.round(),
                (r.y - bh - 2.0 * s).round(),
                (tw + 12.0 * s).round(),
                bh,
            );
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
        &cat.tr(&"hud-section-win".into()),
        left,
        y,
        HEADER_H * s,
        HEADER_PX,
        Weight::Regular,
        palette::DIM,
        inner,
    );
    y += HEADER_H * s;
    let label_w = 92.0 * s;
    let bar_w = 104.0 * s;
    for w in &model.win {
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
        let pct_text = match w.p {
            Some(p) => {
                if p > 0.0 {
                    let fill = PxRect::new(bar.x, bar.y, (bar.w * p).max(bar.h), bar.h);
                    b.rect(fill, bar.h / 2.0, Some(palette::WIN_BAR), None);
                }
                cat.tr(&pct_message(p))
            }
            None => cat.tr(&"win-na".into()),
        };
        let mut badge_w = 0.0;
        if !w.calibrated && w.p.is_some() {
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
            b.text(
                &cat.tr(&src.message()),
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
    if rows == 0 {
        b.text(
            &cat.tr(&"hud-actions-empty".into()),
            left,
            y,
            ROW_H * s,
            BODY_PX,
            Weight::Regular,
            palette::DIM,
            inner,
        );
        y += ROW_H * s;
    }
    let num_w = 22.0 * s;
    let pct_w = 48.0 * s;
    for (i, a) in model.actions.iter().take(rows).enumerate() {
        let row = PxRect::new(
            left - 6.0 * s,
            y.round(),
            inner + 12.0 * s,
            (ROW_H * s).round() - s.max(1.0).round(),
        );
        if i == 0 {
            b.rect(row, 4.0 * s, Some(palette::TOP_ROW), None);
        }
        if let Some(p) = a.prob {
            let bh = (3.0 * s).round().max(1.0);
            let track = PxRect::new(left + num_w, row.bottom() - bh - s, inner - num_w, bh);
            b.rect(track, 0.0, Some(palette::BAR_BG), None);
            if p > 0.0 {
                b.rect(
                    PxRect::new(track.x, track.y, (track.w * p).max(1.0), bh),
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
        let pct = match a.prob {
            Some(p) => cat.tr(&pct_message(p)),
            None => cat.tr(&"win-na".into()),
        };
        b.text_right(&pct, right, y, band, BODY_PX, weight, color, pct_w);
        b.text(
            &cat.tr(&a.label),
            left + num_w,
            y,
            band,
            BODY_PX,
            weight,
            color,
            inner - num_w - pct_w - 6.0 * s,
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
    let status = [
        cat.tr(&Message::new("status-value").arg("value", value)),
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
    for n in &model.notes {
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

    Scene {
        width,
        height,
        panel,
        highlights,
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
                >= 3
        );
    }

    #[test]
    fn percent_formatting() {
        let c = Catalog::english();
        assert_eq!(c.tr(&pct_message(0.456)), "46%");
        assert_eq!(c.tr(&pct_message(0.001)), "<1%");
        assert_eq!(c.tr(&pct_message(0.0)), "0%");
    }
}
