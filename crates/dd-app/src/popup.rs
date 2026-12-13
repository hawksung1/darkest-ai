//! D-073 (proposed): bookkeeping for the `popup-dismiss` action. Nothing
//! here sends input; it only decides what the advisor's heartbeat reports
//! (`popup_dismiss_ok` and the blocker names), which `tools/pc-helpers/
//! popup.ps1` re-checks before the one click act2.ps1 may send.
//!
//! Identity (H1): a popup is attributed to the watched slot only through an
//! unbroken chain. The chain starts at an *anchor* heartbeat (`slot_live`
//! and a fresh `agree`: a battle proven to be played in the watched slot by
//! this very Darkest process) and every later heartbeat must show a fresh
//! reading in {combat, dungeon_explore, popup} with no heartbeat gap above
//! 3 s and the same Darkest PID and start time. Any break (a `none` or
//! `unknown` reading, a gap, another process) closes the gate until a new
//! anchor; a popup counts only when its episode began right after a combat
//! or dungeon_explore reading of the chain.

/// Heartbeats (2 s apart) in a row that must show the popup screen.
pub const POPUP_MIN_STREAK: u32 = 5;
/// The newest anchor may be at most this old.
pub const POPUP_ANCHOR_WINDOW_MS: u128 = 10 * 60 * 1000;
/// A fresh `agree` may be at most this old at an anchor.
pub const POPUP_AGREE_MAX_MS: u128 = 10_000;
/// Longest gap between two heartbeats inside the chain.
pub const POPUP_MAX_GAP_MS: u128 = 3_000;
/// Same expiry as the other trial rules (2026-12-26 00:00 KST).
pub const POPUP_EXPIRES_MS: u128 = 1_798_210_800_000;
/// Advisor uptime before any popup click.
pub const POPUP_MIN_UPTIME_MS: u128 = 30_000;
/// The popup badge must have been presented this long before a click.
pub const POPUP_BADGE_MIN_MS: u128 = 1_000;

/// Consecutive popup readings and the popup episode they belong to. An
/// episode ends only when a fresh reading positively shows another screen
/// (combat, dungeon, unknown); "none" (no fresh reading) neither extends
/// nor ends it here (the chain below breaks on it separately).
#[derive(Debug, Clone, Default)]
pub struct PopupTracker {
    streak: u32,
    since_ms: Option<u128>,
}

impl PopupTracker {
    pub fn update(&mut self, screen: &str, now_ms: u128) {
        match screen {
            "popup" => {
                self.streak = self.streak.saturating_add(1);
                self.since_ms.get_or_insert(now_ms);
            }
            "none" => {}
            _ => *self = PopupTracker::default(),
        }
    }
    pub fn streak(&self) -> u32 {
        self.streak
    }
    pub fn since_ms(&self) -> Option<u128> {
        self.since_ms
    }
}

/// What the overlay shows for the current popup: the last logged button, its
/// anchor, and since when that anchor's badge has been in a presented frame.
#[derive(Debug, Clone, Default)]
pub struct PopupDisplay {
    pub logged_button: Option<Option<crate::screen::PopupButton>>,
    pub anchor: Option<dd_ui::AnchorId>,
    pub badge_since: Option<std::time::Instant>,
}

impl PopupDisplay {
    /// A popup reading arrived. Returns true when the button changed (the
    /// caller logs a line); the badge clock restarts on every change.
    pub fn on_read(&mut self, button: Option<crate::screen::PopupButton>) -> bool {
        if self.logged_button == Some(button) {
            return false;
        }
        self.logged_button = Some(button);
        self.badge_since = None;
        self.anchor = button.map(|b| match b {
            crate::screen::PopupButton::Close => dd_ui::AnchorId::PopupDismissClose,
            crate::screen::PopupButton::BottomCentre => dd_ui::AnchorId::PopupDismissContinue,
        });
        true
    }
    /// Not a popup any more.
    pub fn clear(&mut self) {
        *self = PopupDisplay::default();
    }
    /// A frame was presented with these badge anchors.
    pub fn on_presented(&mut self, badges: &[dd_ui::AnchorId]) {
        if self.anchor.is_some_and(|a| badges.contains(&a)) {
            self.badge_since.get_or_insert_with(std::time::Instant::now);
        } else {
            self.badge_since = None;
        }
    }
    /// Nothing is presented (hidden overlay, render failure).
    pub fn on_hidden(&mut self) {
        self.badge_since = None;
    }
}

/// Darkest process identity: id and creation time (unix ms).
pub type GameIdentity = (u32, u64);

/// One heartbeat's input to the chain.
#[derive(Debug, Clone, Copy)]
pub struct ChainInput<'a> {
    pub now_ms: u128,
    /// The heartbeat's screen name (`none` when no fresh reading).
    pub screen: &'a str,
    pub slot_live: bool,
    /// The screen/save party check agreed and is at most 10 s old.
    pub agree_fresh: bool,
    /// Identity of the followed game process, read within the last 3 s.
    pub identity: Option<GameIdentity>,
}

/// The identity chain (see the module doc).
#[derive(Debug, Clone, Default)]
pub struct PopupChain {
    anchor_ms: Option<u128>,
    identity: Option<GameIdentity>,
    last_hb_ms: Option<u128>,
    prev_screen: Option<&'static str>,
    /// The current popup episode started right after combat/dungeon_explore.
    episode_ok: bool,
}

impl PopupChain {
    fn broken(&mut self) {
        *self = PopupChain::default();
    }

    pub fn update(&mut self, i: &ChainInput) {
        let screen: Option<&'static str> = match i.screen {
            "combat" => Some("combat"),
            "dungeon_explore" => Some("dungeon_explore"),
            "popup" => Some("popup"),
            _ => None,
        };
        let gap_ok = self
            .last_hb_ms
            .is_none_or(|t| i.now_ms >= t && i.now_ms - t <= POPUP_MAX_GAP_MS);
        let same_process = match (self.identity, i.identity) {
            (Some(a), Some(b)) => a == b,
            (None, Some(_)) => true,
            _ => false,
        };
        if screen.is_none() || !gap_ok || (self.anchor_ms.is_some() && !same_process) {
            self.broken();
            self.last_hb_ms = Some(i.now_ms);
            return;
        }
        let screen = screen.unwrap_or("combat");
        self.last_hb_ms = Some(i.now_ms);
        // An anchor (or a refresh) needs the proven battle and the process.
        if i.slot_live
            && i.agree_fresh
            && screen == "combat"
            && let Some(id) = i.identity
        {
            self.anchor_ms = Some(i.now_ms);
            self.identity = Some(id);
        }
        if self.anchor_ms.is_some() {
            if screen == "popup" && self.prev_screen != Some("popup") {
                self.episode_ok = matches!(self.prev_screen, Some("combat" | "dungeon_explore"));
            }
            if screen != "popup" {
                self.episode_ok = false;
            }
            self.prev_screen = Some(screen);
        } else {
            self.prev_screen = None;
        }
    }

    pub fn anchor_ms(&self) -> Option<u128> {
        self.anchor_ms
    }
    pub fn identity(&self) -> Option<GameIdentity> {
        self.identity
    }
    pub fn episode_ok(&self) -> bool {
        self.anchor_ms.is_some() && self.episode_ok
    }
}

/// Inputs of the popup-dismiss gate.
#[derive(Debug)]
pub struct PopupGate {
    pub now_ms: u128,
    pub uptime_ms: u128,
    pub profile: Option<u8>,
    pub screen_is_popup: bool,
    /// Exactly one known button matched on the frame.
    pub button_known: bool,
    /// The registry's verified flag for that button.
    pub button_verified: bool,
    pub streak: u32,
    pub anchor_ms: Option<u128>,
    pub episode_ok: bool,
    /// The followed process still has the identity recorded at the anchor.
    pub identity_ok: bool,
    /// The watched slot's raid file exists (its modification time is known).
    pub raid_present: bool,
    pub slot_root_detected: bool,
    pub other_slots_quiet: bool,
    /// How long the dismiss button's badge has been presented (`None`: not
    /// shown). Every click must have its badge shown before it is sent.
    pub badge_shown_ms: Option<u128>,
}

/// Every failed condition by name (empty = open). Reporting only.
pub fn popup_dismiss_blockers(g: &PopupGate) -> Vec<&'static str> {
    let mut out = Vec::new();
    let mut need = |ok: bool, name: &'static str| {
        if !ok {
            out.push(name);
        }
    };
    need(g.now_ms < POPUP_EXPIRES_MS, "expired");
    need(g.profile == Some(1), "not_profile_1");
    need(g.uptime_ms >= POPUP_MIN_UPTIME_MS, "uptime");
    need(g.screen_is_popup, "not_popup_screen");
    need(g.button_known, "button_unknown");
    need(g.button_verified, "button_unverified");
    need(g.streak >= POPUP_MIN_STREAK, "popup_streak");
    need(g.anchor_ms.is_some(), "no_anchor_chain");
    need(
        g.anchor_ms
            .is_none_or(|t| t <= g.now_ms && g.now_ms - t <= POPUP_ANCHOR_WINDOW_MS),
        "anchor_too_old",
    );
    need(g.episode_ok, "episode_not_after_play");
    need(g.identity_ok, "game_process_changed");
    need(g.raid_present, "raid_file_missing");
    need(g.slot_root_detected, "save_folder_not_detected");
    need(g.other_slots_quiet, "other_slots_not_quiet");
    need(
        g.badge_shown_ms.is_some_and(|m| m >= POPUP_BADGE_MIN_MS),
        "badge_not_shown",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open() -> PopupGate {
        PopupGate {
            now_ms: 1_000_000_000_000,
            uptime_ms: 60_000,
            profile: Some(1),
            screen_is_popup: true,
            button_known: true,
            button_verified: true,
            streak: 5,
            anchor_ms: Some(1_000_000_000_000 - 60_000),
            episode_ok: true,
            identity_ok: true,
            raid_present: true,
            slot_root_detected: true,
            other_slots_quiet: true,
            badge_shown_ms: Some(1_000),
        }
    }

    #[test]
    fn the_gate_needs_every_condition() {
        assert!(popup_dismiss_blockers(&open()).is_empty());
        type Mutation = (&'static str, Box<dyn Fn(&mut PopupGate)>);
        let cases: Vec<Mutation> = vec![
            (
                "expired",
                Box::new(|g| {
                    g.now_ms = POPUP_EXPIRES_MS;
                    g.anchor_ms = Some(g.now_ms - 1);
                }),
            ),
            ("not_profile_1", Box::new(|g| g.profile = Some(0))),
            ("not_profile_1", Box::new(|g| g.profile = None)),
            ("uptime", Box::new(|g| g.uptime_ms = 29_999)),
            ("not_popup_screen", Box::new(|g| g.screen_is_popup = false)),
            ("button_unknown", Box::new(|g| g.button_known = false)),
            ("button_unverified", Box::new(|g| g.button_verified = false)),
            ("popup_streak", Box::new(|g| g.streak = 4)),
            (
                "anchor_too_old",
                Box::new(|g| g.anchor_ms = Some(g.now_ms - POPUP_ANCHOR_WINDOW_MS - 1)),
            ),
            (
                "anchor_too_old",
                Box::new(|g| g.anchor_ms = Some(g.now_ms + 1)),
            ),
            ("episode_not_after_play", Box::new(|g| g.episode_ok = false)),
            ("game_process_changed", Box::new(|g| g.identity_ok = false)),
            ("raid_file_missing", Box::new(|g| g.raid_present = false)),
            (
                "save_folder_not_detected",
                Box::new(|g| g.slot_root_detected = false),
            ),
            (
                "other_slots_not_quiet",
                Box::new(|g| g.other_slots_quiet = false),
            ),
            ("badge_not_shown", Box::new(|g| g.badge_shown_ms = None)),
            (
                "badge_not_shown",
                Box::new(|g| g.badge_shown_ms = Some(999)),
            ),
        ];
        for (want, f) in cases {
            let mut g = open();
            f(&mut g);
            assert_eq!(popup_dismiss_blockers(&g), vec![want], "{want}");
        }
        let mut g = open();
        g.anchor_ms = None;
        g.episode_ok = false;
        assert_eq!(
            popup_dismiss_blockers(&g),
            vec!["no_anchor_chain", "episode_not_after_play"]
        );
    }

    #[test]
    fn tracker_counts_popup_readings_and_ends_only_on_a_positive_other_screen() {
        let mut t = PopupTracker::default();
        t.update("popup", 100);
        t.update("none", 200);
        t.update("popup", 300);
        assert_eq!((t.streak(), t.since_ms()), (2, Some(100)));
        t.update("combat", 400);
        assert_eq!((t.streak(), t.since_ms()), (0, None));
        t.update("popup", 500);
        assert_eq!(t.since_ms(), Some(500));
        t.update("unknown", 600);
        assert_eq!(t.streak(), 0);
    }

    #[test]
    fn a_changed_popup_button_restarts_the_badge_clock() {
        use crate::screen::PopupButton::{BottomCentre, Close};
        use dd_ui::AnchorId::PopupDismissClose;
        let mut d = PopupDisplay::default();
        assert!(d.on_read(Some(Close)));
        assert!(!d.on_read(Some(Close)));
        d.on_presented(&[PopupDismissClose]);
        assert!(d.badge_since.is_some());
        // Close -> None: logged again, clock reset, nothing to badge.
        assert!(d.on_read(None));
        assert!(d.badge_since.is_none() && d.anchor.is_none());
        d.on_presented(&[PopupDismissClose]);
        assert!(d.badge_since.is_none());
        // Close -> BottomCentre: new anchor, clock reset; the old badge
        // does not count for the new button.
        assert!(d.on_read(Some(Close)));
        d.on_presented(&[PopupDismissClose]);
        assert!(d.on_read(Some(BottomCentre)));
        assert!(d.badge_since.is_none());
        d.on_presented(&[PopupDismissClose]);
        assert!(d.badge_since.is_none());
        // Hidden overlay resets it too.
        assert!(d.on_read(Some(Close)));
        d.on_presented(&[PopupDismissClose]);
        d.on_hidden();
        assert!(d.badge_since.is_none());
        d.clear();
        assert!(d.logged_button.is_none());
    }

    const ID: GameIdentity = (4242, 1_000);

    fn hb(
        now: u128,
        screen: &str,
        live: bool,
        agree: bool,
        id: Option<GameIdentity>,
    ) -> ChainInput<'_> {
        ChainInput {
            now_ms: now,
            screen,
            slot_live: live,
            agree_fresh: agree,
            identity: id,
        }
    }

    #[test]
    fn a_popup_after_a_proven_battle_is_in_the_chain() {
        let mut c = PopupChain::default();
        c.update(&hb(0, "combat", true, true, Some(ID)));
        assert_eq!(c.anchor_ms(), Some(0));
        c.update(&hb(2_000, "dungeon_explore", false, false, Some(ID)));
        c.update(&hb(4_000, "popup", false, false, Some(ID)));
        assert!(c.episode_ok());
        c.update(&hb(6_000, "popup", false, false, Some(ID)));
        assert!(c.episode_ok());
        assert_eq!(c.identity(), Some(ID));
    }

    #[test]
    fn every_break_closes_the_chain_until_a_new_anchor() {
        type Break = (&'static str, Box<dyn Fn(&mut PopupChain)>);
        let breaks: Vec<Break> = vec![
            (
                "none reading",
                Box::new(|c| c.update(&hb(2_000, "none", false, false, Some(ID)))),
            ),
            (
                "unknown reading",
                Box::new(|c| c.update(&hb(2_000, "unknown", false, false, Some(ID)))),
            ),
            (
                "gap above 3 s",
                Box::new(|c| c.update(&hb(3_001, "dungeon_explore", false, false, Some(ID)))),
            ),
            (
                "other pid",
                Box::new(|c| {
                    c.update(&hb(
                        2_000,
                        "dungeon_explore",
                        false,
                        false,
                        Some((1, 1_000)),
                    ))
                }),
            ),
            (
                "other start time",
                Box::new(|c| {
                    c.update(&hb(
                        2_000,
                        "dungeon_explore",
                        false,
                        false,
                        Some((4242, 2_000)),
                    ))
                }),
            ),
            (
                "identity unreadable",
                Box::new(|c| c.update(&hb(2_000, "dungeon_explore", false, false, None))),
            ),
        ];
        for (why, f) in breaks {
            let mut c = PopupChain::default();
            c.update(&hb(0, "combat", true, true, Some(ID)));
            f(&mut c);
            assert_eq!(c.anchor_ms(), None, "{why}");
            // A popup right after the break is not attributed to the slot.
            c.update(&hb(4_000, "popup", false, false, Some(ID)));
            assert!(!c.episode_ok(), "{why}");
            c.update(&hb(6_000, "popup", false, false, Some(ID)));
            assert!(!c.episode_ok(), "{why}");
            // A new anchor re-opens it, for the next episode only.
            c.update(&hb(8_000, "combat", true, true, Some(ID)));
            assert_eq!(c.anchor_ms(), Some(8_000), "{why}");
            assert!(!c.episode_ok(), "{why}");
        }
    }

    #[test]
    fn an_anchor_needs_slot_live_a_fresh_agree_and_the_process() {
        for (live, agree, id) in [
            (false, true, Some(ID)),
            (true, false, Some(ID)),
            (true, true, None),
        ] {
            let mut c = PopupChain::default();
            c.update(&hb(0, "combat", live, agree, id));
            assert_eq!(c.anchor_ms(), None, "{live} {agree} {id:?}");
        }
    }

    #[test]
    fn a_popup_without_play_right_before_it_is_not_ok() {
        // Anchor, then a popup appears with no combat/dungeon reading
        // between the anchor and the popup (episode starts at the anchor
        // heartbeat's successor, which is the popup itself): prev screen
        // is combat here, so it IS ok; but a popup that was already up when
        // the anchor was taken cannot anchor (anchors need combat).
        let mut c = PopupChain::default();
        c.update(&hb(0, "popup", true, true, Some(ID)));
        assert_eq!(c.anchor_ms(), None);
        c.update(&hb(2_000, "popup", true, true, Some(ID)));
        assert!(!c.episode_ok());
    }

    #[test]
    fn the_episode_ends_with_a_non_popup_reading_and_a_second_one_needs_play_first() {
        let mut c = PopupChain::default();
        c.update(&hb(0, "combat", true, true, Some(ID)));
        c.update(&hb(2_000, "popup", false, false, Some(ID)));
        assert!(c.episode_ok());
        c.update(&hb(4_000, "dungeon_explore", false, false, Some(ID)));
        assert!(!c.episode_ok());
        c.update(&hb(6_000, "popup", false, false, Some(ID)));
        assert!(c.episode_ok());
    }
}
