//! D-069 (proposed): bookkeeping for the `popup-dismiss` action. Nothing
//! here sends input; it only decides what the advisor's heartbeat reports
//! (`popup_dismiss_ok` and the blocker names), which `tools/pc-helpers/
//! popup.ps1` re-checks before the one click act2.ps1 may send.

/// Heartbeats (2 s apart) in a row that must show the popup screen.
pub const POPUP_MIN_STREAK: u32 = 5;
/// The battle proof (`slot_live` seen true) may be at most this old.
pub const POPUP_IDENTITY_WINDOW_MS: u128 = 10 * 60 * 1000;
/// Same expiry as the other trial rules (2026-12-26 00:00 KST).
pub const POPUP_EXPIRES_MS: u128 = 1_798_210_800_000;
/// Advisor uptime before any popup click.
pub const POPUP_MIN_UPTIME_MS: u128 = 30_000;
/// The popup badge must have been on screen this long before a click.
pub const POPUP_BADGE_MIN_MS: u128 = 1_000;

/// Consecutive popup readings and the popup episode they belong to. An
/// episode ends only when a fresh reading positively shows another screen
/// (combat, dungeon, unknown); "none" (no fresh reading) neither extends
/// nor ends it, so a flicker cannot start a second episode.
#[derive(Debug, Clone, Default)]
pub struct PopupTracker {
    streak: u32,
    since_ms: Option<u128>,
}

impl PopupTracker {
    /// `screen` is the heartbeat's screen name (`Context::name()` or "none").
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
    /// When `slot_live` was last true (a battle proven to be played in the
    /// watched slot during this advisor run).
    pub last_slot_live_ms: Option<u128>,
    pub slot_root_detected: bool,
    pub other_slots_quiet: bool,
    /// How long the dismiss button's badge has been drawn (`None`: not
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
    need(
        g.last_slot_live_ms
            .is_some_and(|t| t <= g.now_ms && g.now_ms - t <= POPUP_IDENTITY_WINDOW_MS),
        "no_recent_battle_proof",
    );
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
            last_slot_live_ms: Some(1_000_000_000_000 - 60_000),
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
                    g.last_slot_live_ms = Some(g.now_ms - 1);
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
                "no_recent_battle_proof",
                Box::new(|g| g.last_slot_live_ms = None),
            ),
            (
                "no_recent_battle_proof",
                Box::new(|g| g.last_slot_live_ms = Some(g.now_ms - POPUP_IDENTITY_WINDOW_MS - 1)),
            ),
            (
                "no_recent_battle_proof",
                Box::new(|g| g.last_slot_live_ms = Some(g.now_ms + 1)),
            ),
            (
                "save_folder_not_detected",
                Box::new(|g| g.slot_root_detected = false),
            ),
            (
                "other_slots_not_quiet",
                Box::new(|g| g.other_slots_quiet = false),
            ),
        ];
        for (want, f) in cases {
            let mut g = open();
            f(&mut g);
            assert_eq!(popup_dismiss_blockers(&g), vec![want], "{want}");
        }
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
}
