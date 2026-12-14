//! The ranked-action box on every recognised screen, and the record of what
//! the overlay really drew (D-068/D-070/D-071: every click shows its
//! percentage before the click).
//!
//! Two things live here so that the shipped session and the tests use the
//! same code:
//! - [`layout_for`]: how each [`View`] is laid out. The session's frame
//!   function calls it, and so do the render tests.
//! - [`BoxClock`]: how long the same ranked number has been on a presented
//!   frame. It is fed only by [`dd_ui::Presented`], i.e. by the scene the
//!   bitmap handed to the overlay was drawn from, never by the model. A
//!   model that asked for a box the renderer did not draw (panel off, hidden
//!   overlay, render failure, unreadable number) leaves the clock empty.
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

/// The layout options of a view: the user's `base` options, with the panel
/// always on (the box is the point of the HUD) and the corner moved off the
/// popup's close button, which sits top-right.
pub fn layout_for(view: View, base: &LayoutOptions, dpi: u32) -> LayoutOptions {
    let mut o = base.clone();
    o.show_panel = true;
    o.min_scale = dd_ui::display::min_scale_for_dpi(dpi);
    if matches!(view, View::Popup | View::NotRecognised) && o.corner == Corner::TopRight {
        o.corner = Corner::TopLeft;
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

/// How long the same ranked number has been on presented frames.
#[derive(Debug, Clone, Default)]
pub struct BoxClock {
    since: Option<Instant>,
    /// Top-row number and row count of the frames the clock runs over.
    shown: Option<(u8, usize)>,
    /// Sum of every percent of the last presented box (rows + other).
    sum: Option<u32>,
}

impl BoxClock {
    /// A frame was presented. The clock keeps running while the top number
    /// and the row count stay the same; a different number or no readable
    /// number restarts or clears it.
    pub fn on_presented(&mut self, p: &Presented) {
        let Some(top) = p.top_pct() else {
            self.on_hidden();
            return;
        };
        let now = (top, p.rows.len());
        if self.shown != Some(now) {
            self.since = Some(Instant::now());
            self.shown = Some(now);
        }
        self.sum = Some(p.pct_sum());
    }

    /// Nothing was drawn (hidden overlay, panel off, render failure,
    /// another view).
    pub fn on_hidden(&mut self) {
        *self = BoxClock::default();
    }

    /// How long the current number has been drawn.
    pub fn ms(&self) -> Option<u128> {
        self.since.map(|t| t.elapsed().as_millis())
    }

    /// The number drawn on the top row.
    pub fn pct(&self) -> Option<u32> {
        self.shown.map(|(p, _)| u32::from(p))
    }

    /// Sum of the percents drawn in the box (100 for a full decision).
    pub fn sum(&self) -> Option<u32> {
        self.sum
    }

    /// Test hook for the dwell: pretend the number has been up for `ms`.
    #[cfg(test)]
    pub fn backdate(&mut self, ms: u64) {
        self.since = Instant::now().checked_sub(std::time::Duration::from_millis(ms));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dd_ui::layout::DrawnRow;

    fn presented(pcts: &[Option<u8>], other: u32) -> Presented {
        Presented {
            badge_anchors: Vec::new(),
            rows: pcts
                .iter()
                .enumerate()
                .map(|(i, p)| DrawnRow {
                    rank: i as u8 + 1,
                    label: String::new(),
                    pct: *p,
                    confirm: false,
                    reason: None,
                })
                .collect(),
            other_pct: other,
            na_reason: None,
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

    #[test]
    fn popups_and_unrecognised_screens_keep_the_close_button_clear() {
        let base = LayoutOptions::default();
        assert_eq!(base.corner, Corner::TopRight);
        assert_eq!(layout_for(View::Popup, &base, 96).corner, Corner::TopLeft);
        assert_eq!(layout_for(View::Walk, &base, 96).corner, Corner::TopRight);
        for v in [View::Combat, View::Popup, View::Walk, View::NotRecognised] {
            assert!(layout_for(v, &base, 96).show_panel, "{v:?}");
        }
    }
}
