//! The advisor HUD: a platform-neutral pipeline
//! `HudModel -> layout (normalized anchors, scale by client height) -> Scene
//! -> software raster (tiny-skia + fontdue) -> premultiplied RGBA`, and on
//! Windows a click-through, non-activating, topmost layered window that
//! shows the bitmap over the game. Design: `docs/design/dd-hud.md`.
//!
//! Every user-visible string is a catalog key ([`i18n`]); English is the
//! source catalog. Nothing in this crate reads the screen or sends input.

pub mod anchors;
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
    let scene = layout(model, cat, renderer.fonts(), anchors, width, height, opts);
    let pm = renderer.render(&scene)?;
    Some((pm, scene.badge_anchors))
}

/// Like [`render_hud_scene`], plus the keys of the notes the frame really
/// draws (`Scene::note_keys`): what the Actuator's confirm text needs to know
/// before a request counts as shown (review A3 of PR #86).
pub fn render_hud_presented(
    renderer: &mut Renderer,
    model: &HudModel,
    cat: &Catalog,
    anchors: &AnchorSet,
    width: u32,
    height: u32,
    opts: &LayoutOptions,
) -> Option<(tiny_skia::Pixmap, Vec<AnchorId>, Vec<String>)> {
    let scene = layout(model, cat, renderer.fonts(), anchors, width, height, opts);
    let pm = renderer.render(&scene)?;
    Some((pm, scene.badge_anchors, scene.note_keys))
}

pub use tiny_skia::Pixmap;

/// A pixmap size (re-exported so callers need no tiny-skia dependency).
pub fn tiny_skia_size(w: u32, h: u32) -> Option<tiny_skia::IntSize> {
    tiny_skia::IntSize::from_wh(w, h)
}
