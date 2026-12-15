//! The advisor HUD: a platform-neutral pipeline
//! `HudModel -> layout (normalized anchors, scale by client height) -> Scene
//! -> software raster (tiny-skia + fontdue) -> premultiplied RGBA`, and on
//! Windows a click-through, non-activating, topmost layered window that
//! shows the bitmap over the game. Design: `docs/design/dd-hud.md`.
//!
//! Every user-visible string is a catalog key ([`i18n`]); English is the
//! source catalog. Nothing in this crate reads the screen or sends input,
//! with one diagnostic exception: [`bgmsg`] (core) and `win32::bgpost` (the
//! one OS call) can queue ONE hover or click as window messages for
//! `dd-advisor bg-probe` (docs/design/background-input.md; hardware-confirmed,
//! single use, never wired into the gate or dd-act).

pub mod anchors;
pub mod bgmsg;
pub mod clickables;
pub mod control;
pub mod display;
pub mod geom;
pub mod hotkeys;
pub mod i18n;
pub mod layout;
pub mod model;
pub mod render;
pub mod settings;
pub mod text;
#[cfg(any(windows, feature = "win32-typecheck"))]
pub mod win32;

pub use anchors::{AnchorId, AnchorSet};
pub use control::{
    Actuator, AssistMode, EmergencyStop, Gate, GateConfig, GateDecision, GateError, GateView,
    KindPolicy, Permit, SafetyRoot, StateVersion,
};
pub use i18n::{Catalog, Message};
pub use layout::{Corner, LayoutOptions, Scene, layout};
pub use model::{
    EstimateSource, HeadlineScopes, HudAction, HudModel, Scope, ScoreKind, ValueKind, WinEstimate,
};
pub use render::{Renderer, to_bgra_premultiplied};
pub use settings::Settings;
pub use text::FontSet;

/// Lays out and renders `model` in one call (premultiplied RGBA pixmap of
/// `width` x `height`). `None` for a zero size.
pub fn render_hud(
    renderer: &mut Renderer,
    model: &HudModel,
    cat: &Catalog,
    anchors: &AnchorSet,
    width: u32,
    height: u32,
    opts: &LayoutOptions,
) -> Option<tiny_skia::Pixmap> {
    let scene = layout(model, cat, renderer.fonts(), anchors, width, height, opts);
    renderer.render(&scene)
}

/// What one rendered frame really shows, read from the laid-out scene (the
/// same scene the bitmap was drawn from): the badges, the ranked rows with
/// their whole percents, and the named n/a reason when nothing is ranked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Presented {
    /// Anchors whose badge is drawn in the bitmap.
    pub badge_anchors: Vec<AnchorId>,
    /// The badges drawn on clickables with their drawn percent.
    pub badges: Vec<layout::DrawnBadge>,
    /// The ranked rows the panel drew (empty when the panel is off).
    pub rows: Vec<layout::DrawnRow>,
    /// The "other: x%" mass drawn under the rows.
    pub other_pct: u32,
    /// The named reason drawn instead of rows.
    pub na_reason: Option<String>,
}

impl Presented {
    /// The whole percent drawn on the top row (`None`: no row or "n/a").
    pub fn top_pct(&self) -> Option<u8> {
        self.rows.first().and_then(|r| r.pct)
    }

    /// Sum of every whole percent drawn (rows plus the "other" line). A
    /// ranked box over the whole decision shows 100.
    pub fn pct_sum(&self) -> u32 {
        self.rows
            .iter()
            .filter_map(|r| r.pct)
            .map(u32::from)
            .sum::<u32>()
            + self.other_pct
    }
}

/// Like [`render_hud`], and also what the returned bitmap shows
/// ([`Presented`]): the frame that will be handed to the overlay.
pub fn render_hud_frame(
    renderer: &mut Renderer,
    model: &HudModel,
    cat: &Catalog,
    anchors: &AnchorSet,
    width: u32,
    height: u32,
    opts: &LayoutOptions,
) -> Option<(tiny_skia::Pixmap, Presented)> {
    let scene = layout(model, cat, renderer.fonts(), anchors, width, height, opts);
    let pm = renderer.render(&scene)?;
    Some((
        pm,
        Presented {
            badge_anchors: scene.badge_anchors,
            badges: scene.badges_drawn,
            rows: scene.rows,
            other_pct: scene.other_drawn,
            na_reason: scene.na_drawn,
        },
    ))
}

/// Like [`render_hud`], and also the anchors whose badge is drawn in the
/// returned bitmap (the frame that will be presented).
pub fn render_hud_scene(
    renderer: &mut Renderer,
    model: &HudModel,
    cat: &Catalog,
    anchors: &AnchorSet,
    width: u32,
    height: u32,
    opts: &LayoutOptions,
) -> Option<(tiny_skia::Pixmap, Vec<AnchorId>)> {
    render_hud_frame(renderer, model, cat, anchors, width, height, opts)
        .map(|(pm, p)| (pm, p.badge_anchors))
}

pub use tiny_skia::Pixmap;

/// A pixmap size (re-exported so callers need no tiny-skia dependency).
pub fn tiny_skia_size(w: u32, h: u32) -> Option<tiny_skia::IntSize> {
    tiny_skia::IntSize::from_wh(w, h)
}
