//! The ranked-action box on every recognised screen, and the record of what
//! the overlay really drew (D-068/D-070/D-071: every click shows its
//! percentage before the click).
//!
//! Two things live here so that the shipped session and the tests use the
//! same code:
//! - [`layout_for`]: how each [`View`] is laid out. The session's frame
//!   function calls it, and so do the render tests.
//! - [`BoxClock`] and [`TargetBadgeClock`]: how long the same ranked box, and
//!   the badge on a click target's own anchor, have been on a presented
//!   frame. Both are fed only by [`dd_ui::Presented`], i.e. by the scene the
//!   bitmap handed to the overlay was drawn from, never by the model. A
//!   model that asked for something the renderer did not draw (panel off,
//!   hidden overlay, render failure, unreadable number, unverified anchor)
//!   leaves the clock empty. Only the target badge counts for D-070.
//!
//! Nothing here sends input.

use std::time::Instant;

use dd_ui::i18n::Message;
use dd_ui::layout::Corner;
use dd_ui::model::HudAction;
use dd_ui::{HudModel, LayoutOptions, Presented, ScoreKind};

/// Which model the overlay currently shows (one per recognised screen).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// The combat panel (rows, headline, badges on combat clickables).
    Combat,
    /// A modal popup: its one dismiss button as a ranked row.
    Popup,
    /// The dungeon map: the walk candidates as ranked rows.
    Walk,
    /// A screen the reader does not recognise (town, prep, camp, menus,
    /// loading ...): no click is ranked, the box says so.
    NotRecognised,
}

impl View {
    /// Stable name for the heartbeat.
    pub fn name(self) -> &'static str {
        match self {
            View::Combat => "combat",
            View::Popup => "popup",
            View::Walk => "walk",
            View::NotRecognised => "not_recognised",
        }
    }
}

/// The layout options of a view: the user's `base` options with the panel
/// always on (the box is the point of the HUD). Popup and not-recognised
/// boxes are always bottom-left, whatever corner the user cycled to: the
/// popup reader's probes (screen-copy fallback frames contain our overlay)
/// cover both side margins (x 0-250 and 1030-1280, y 120-440 at 720p), the
/// side border lines, the close button at top-right and the bottom border
/// at y 445-452; the area under y 456 at x < 340 is the only free part of
/// the popup screen, and `popup_box_avoids_the_reader_probes` keeps the box
/// inside it.
pub fn layout_for(view: View, base: &LayoutOptions, dpi: u32) -> LayoutOptions {
    let mut o = base.clone();
    o.show_panel = true;
    o.min_scale = dd_ui::display::min_scale_for_dpi(dpi);
    if matches!(view, View::Popup | View::NotRecognised) {
        o.corner = Corner::BottomLeft;
    }
    o
}

/// The box of a screen the reader does not recognise: no row, the named
/// reason, "n/a" as the number.
pub fn not_recognised_model() -> HudModel {
    let mut m = HudModel::empty();
    m.score_kind = ScoreKind::BestPress;
    m.row_detail = true;
    m.na_reason = Some(Message::new("screen-na-unrecognised"));
    m
}

/// The popup row: the one dismiss button, 100 %, no confirmation (closing a
/// tutorial popup is reversible and is the only choice).
pub fn popup_row(close: bool) -> HudAction {
    HudAction {
        label: Message::new(if close {
            "popup-dismiss-close"
        } else {
            "popup-dismiss-continue"
        }),
        prob: Some(1.0),
        reason: Some(Message::new("popup-reason-only")),
        highlights: Vec::new(),
        pct: Some(100),
        confirm: false,
    }
}

/// A JSON string literal (quotes included) for catalog text in the log.
pub fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The area key of a walk row (`walk-to` with its `area` argument): the
/// locale-independent identity of the click the row stands for.
pub fn walk_area(row: &dd_ui::layout::DrawnRow) -> Option<&str> {
    if row.label_key != "walk-to" {
        return None;
    }
    row.label_args
        .iter()
        .find(|(k, _)| k == "area")
        .map(|(_, v)| v.as_str())
}

/// How long one observed key has stayed the same. A different key restarts
/// the clock, `None` clears it.
#[derive(Debug, Clone)]
struct Dwell<K: PartialEq + Clone> {
    key: Option<K>,
    since: Option<Instant>,
}

impl<K: PartialEq + Clone> Default for Dwell<K> {
    fn default() -> Self {
        Dwell {
            key: None,
            since: None,
        }
    }
}

impl<K: PartialEq + Clone> Dwell<K> {
    fn observe(&mut self, key: Option<K>) {
        match key {
            None => *self = Dwell::default(),
            Some(k) => {
                if self.key.as_ref() != Some(&k) {
                    self.key = Some(k);
                    self.since = Some(Instant::now());
                }
            }
        }
    }

    fn ms(&self) -> Option<u128> {
        self.since.map(|t| t.elapsed().as_millis())
    }

    #[cfg(any(test, feature = "test-support"))]
    fn backdate(&mut self, ms: u64) {
        self.since = Instant::now().checked_sub(std::time::Duration::from_millis(ms));
    }
}

/// What identifies the corner box for dwell purposes: the top row's number,
/// the row count and which row is on top (its message key and arguments), so
/// a changed best candidate restarts the dwell even at the same percent.
type BoxKey = (u8, usize, String, Vec<(String, String)>);

/// How long the same ranked box (same top row, same number) has been on
/// presented frames. Informational for the player's box; it is NOT the
/// D-070 badge of a click (see [`TargetBadgeClock`]).
#[derive(Debug, Clone, Default)]
pub struct BoxClock {
    dwell: Dwell<BoxKey>,
    pct: Option<u8>,
    area: Option<String>,
    /// Sum of every percent of the last presented box (rows + other).
    sum: Option<u32>,
}

impl BoxClock {
    /// A frame was presented. The clock keeps running while the top number,
    /// the row count and the top row stay the same; anything else restarts
    /// it, and no readable number clears it.
    pub fn on_presented(&mut self, p: &Presented) {
        let (Some(top), Some(first)) = (p.top_pct(), p.rows.first()) else {
            self.on_hidden();
            return;
        };
        self.dwell.observe(Some((
            top,
            p.rows.len(),
            first.label_key.clone(),
            first.label_args.clone(),
        )));
        self.pct = Some(top);
        self.area = walk_area(first).map(str::to_owned);
        self.sum = Some(p.pct_sum());
    }

    /// Nothing was drawn (hidden overlay, panel off, render failure,
    /// another view).
    pub fn on_hidden(&mut self) {
        *self = BoxClock::default();
    }

    /// How long the current box has been drawn.
    pub fn ms(&self) -> Option<u128> {
        self.dwell.ms()
    }

    /// The number drawn on the top row.
    pub fn pct(&self) -> Option<u32> {
        self.pct.map(u32::from)
    }

    /// The walk area of the top row, when it is a walk row.
    pub fn area(&self) -> Option<&str> {
        self.area.as_deref()
    }

    /// Sum of the percents drawn in the box (100 for a full decision).
    pub fn sum(&self) -> Option<u32> {
        self.sum
    }

    /// Tests only: pretend the box has been up for `ms`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn backdate(&mut self, ms: u64) {
        self.dwell.backdate(ms);
    }
}

/// How long the badge on the walk click target's own anchor has been
/// presented with the same number and the same top row (D-070: the number
/// must be on the clickable before the click; the corner box does not
/// count). Fed from `Presented::badges`, i.e. only badges the renderer drew.
#[derive(Debug, Clone, Default)]
pub struct TargetBadgeClock {
    dwell: Dwell<(dd_ui::AnchorId, u8, Option<String>)>,
    pct: Option<u32>,
    area: Option<String>,
}

impl TargetBadgeClock {
    /// `anchor`: the click target's anchor (`WalkMapTarget(rank of the best
    /// candidate)`). Runs only when that anchor's badge was drawn with a
    /// readable number; its area is the top row of the same frame.
    pub fn on_presented(&mut self, p: &Presented, anchor: Option<dd_ui::AnchorId>) {
        let drawn = anchor.and_then(|a| {
            p.badges
                .iter()
                .find(|b| b.anchor == a)
                .and_then(|b| b.pct.map(|v| (a, v)))
        });
        let Some((a, v)) = drawn else {
            self.on_hidden();
            return;
        };
        let area = p.rows.first().and_then(walk_area).map(str::to_owned);
        self.dwell.observe(Some((a, v, area.clone())));
        self.pct = Some(u32::from(v));
        self.area = area;
    }

    pub fn on_hidden(&mut self) {
        *self = TargetBadgeClock::default();
    }

    pub fn ms(&self) -> Option<u128> {
        self.dwell.ms()
    }

    pub fn pct(&self) -> Option<u32> {
        self.pct
    }

    /// The walk area the frame's top row names (must equal the plan's best).
    pub fn area(&self) -> Option<&str> {
        self.area.as_deref()
    }

    /// Tests only: pretend the box has been up for `ms`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn backdate(&mut self, ms: u64) {
        self.dwell.backdate(ms);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dd_ui::layout::DrawnRow;

    fn presented(pcts: &[Option<u8>], other: u32) -> Presented {
        Presented {
            badge_anchors: Vec::new(),
            badges: Vec::new(),
            rows: pcts
                .iter()
                .enumerate()
                .map(|(i, p)| DrawnRow {
                    rank: i as u8 + 1,
                    label: String::new(),
                    label_key: "walk-to".into(),
                    label_args: vec![("area".into(), format!("a{i}"))],
                    pct: *p,
                    confirm: false,
                    reason: None,
                })
                .collect(),
            other_pct: other,
            na_reason: None,
            note_keys: Vec::new(),
        }
    }

    #[test]
    fn the_clock_runs_on_one_number_and_restarts_on_a_new_one() {
        let mut c = BoxClock::default();
        assert_eq!(c.ms(), None);
        c.on_presented(&presented(&[Some(60), Some(40)], 0));
        assert_eq!((c.pct(), c.sum()), (Some(60), Some(100)));
        c.backdate(2_000);
        c.on_presented(&presented(&[Some(60), Some(40)], 0));
        assert!(c.ms().unwrap() >= 2_000);
        c.on_presented(&presented(&[Some(50), Some(50)], 0));
        assert!(c.ms().unwrap() < 1_000);
        // An unreadable number is not a drawn number.
        c.on_presented(&presented(&[None], 0));
        assert_eq!((c.ms(), c.pct(), c.sum()), (None, None, None));
    }

    /// The popup reader's probe regions at 1280x720 (`screen::popup_measures`):
    /// dim margins, side border lines, interior, bottom border, the close
    /// site and the bottom-centre site. `(x0, y0, x1, y1)`.
    const POPUP_PROBES_720: [(f32, f32, f32, f32); 7] = [
        (0.0, 120.0, 250.0, 440.0),
        (1030.0, 120.0, 1280.0, 440.0),
        (255.0, 140.0, 285.0, 420.0),
        (995.0, 140.0, 1025.0, 420.0),
        (300.0, 445.0, 980.0, 452.0),
        (990.0, 100.0, 1025.0, 130.0),
        (560.0, 300.0, 990.0, 440.0),
    ];

    #[test]
    fn popup_box_avoids_the_reader_probes() {
        use dd_ui::{AnchorSet, Catalog, FontSet};
        let base = LayoutOptions::default();
        for view in [View::Popup, View::NotRecognised] {
            let model = match view {
                View::Popup => crate::advice::popup_model(Some(crate::screen::PopupButton::Close)),
                _ => not_recognised_model(),
            };
            // User corners do not matter.
            for corner in [Corner::TopLeft, Corner::TopRight, Corner::BottomRight] {
                let opts = LayoutOptions {
                    corner,
                    ..base.clone()
                };
                for (w, h, dpi) in [
                    (1280u32, 720u32, 96u32),
                    (1920, 1080, 96),
                    (2560, 1440, 144),
                ] {
                    let o = layout_for(view, &opts, dpi);
                    assert_eq!(o.corner, Corner::BottomLeft);
                    let sc = dd_ui::layout(
                        &model,
                        &Catalog::english(),
                        &FontSet::embedded(),
                        &AnchorSet::none(),
                        w,
                        h,
                        &o,
                    );
                    let (sx, sy) = (w as f32 / 1280.0, h as f32 / 720.0);
                    for (x0, y0, x1, y1) in POPUP_PROBES_720 {
                        let (x0, y0, x1, y1) = (x0 * sx, y0 * sy, x1 * sx, y1 * sy);
                        let overlap = sc.panel.x < x1
                            && sc.panel.x + sc.panel.w > x0
                            && sc.panel.y < y1
                            && sc.panel.y + sc.panel.h > y0;
                        assert!(
                            !overlap,
                            "{view:?} {w}x{h} {corner:?}: panel {:?} overlaps probe {:?}",
                            sc.panel,
                            (x0, y0, x1, y1)
                        );
                    }
                }
            }
        }
        // The walk and combat boxes keep the user's corner.
        assert_eq!(layout_for(View::Walk, &base, 96).corner, Corner::TopRight);
        for v in [View::Combat, View::Popup, View::Walk, View::NotRecognised] {
            assert!(layout_for(v, &base, 96).show_panel, "{v:?}");
        }
    }

    #[test]
    fn the_box_key_includes_which_row_is_on_top() {
        let rows = |first: &str, second: &str| {
            let mut p = presented(&[Some(50), Some(50)], 0);
            p.rows[0].label_args = vec![("area".into(), first.into())];
            p.rows[1].label_args = vec![("area".into(), second.into())];
            p
        };
        let mut c = BoxClock::default();
        c.on_presented(&rows("corE", "rooB"));
        c.backdate(5_000);
        c.on_presented(&rows("corE", "rooB"));
        assert!(c.ms().unwrap() >= 5_000);
        assert_eq!(c.area(), Some("corE"));
        // Same percent, same row count, another best candidate: restarts.
        c.on_presented(&rows("rooB", "corE"));
        assert!(c.ms().unwrap() < 1_000, "{:?}", c.ms());
        assert_eq!(c.area(), Some("rooB"));
    }

    #[test]
    fn the_target_badge_clock_needs_the_target_anchor_with_a_number() {
        use dd_ui::AnchorId::{MapPanel, WalkMapTarget};
        use dd_ui::layout::DrawnBadge;
        let with = |badges: Vec<DrawnBadge>| {
            let mut p = presented(&[Some(50), Some(50)], 0);
            p.badges = badges;
            p
        };
        let b = |a, pct| DrawnBadge { anchor: a, pct };
        let mut c = TargetBadgeClock::default();
        // No badge, another anchor, or no number: nothing runs.
        for p in [
            with(vec![]),
            with(vec![b(MapPanel, Some(50))]),
            with(vec![b(WalkMapTarget(2), Some(50))]),
            with(vec![b(WalkMapTarget(1), None)]),
        ] {
            c.on_presented(&p, Some(WalkMapTarget(1)));
            assert_eq!((c.ms(), c.pct(), c.area()), (None, None, None));
        }
        let p = with(vec![b(WalkMapTarget(1), Some(50))]);
        // No click target at all: nothing runs.
        c.on_presented(&p, None);
        assert_eq!(c.ms(), None);
        c.on_presented(&p, Some(WalkMapTarget(1)));
        c.backdate(2_000);
        c.on_presented(&p, Some(WalkMapTarget(1)));
        assert!(c.ms().unwrap() >= 2_000);
        assert_eq!((c.pct(), c.area()), (Some(50), Some("a0")));
        // Another number or another top row restarts it.
        c.on_presented(
            &with(vec![b(WalkMapTarget(1), Some(51))]),
            Some(WalkMapTarget(1)),
        );
        assert!(c.ms().unwrap() < 1_000);
    }
}
