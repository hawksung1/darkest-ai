//! D-073 (accepted): bookkeeping for the `popup-dismiss` action. Nothing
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
/// D-076: heartbeats (2 s apart) in a row the popup must be stable before a
/// `process_save` anchor exists (N = 15, 30 s).
pub const POPUP_FIRST_START_STREAK: u32 = 15;
/// D-076 (review item R2): the watched slot's raid file must have been
/// written at most this long ago.
pub const POPUP_FIRST_START_RAID_MAX_AGE_MS: u128 = 30 * 60 * 1000;

/// D-076 security review F4: the compiled-in latch of the `process_save`
/// path. It stays `false` in every build until experiment E7 (R1, profile
/// switch inside one game process; `docs/phase0-recon.md`) is recorded and
/// reviewed; while it is `false` the `--popup-first-start` flag does nothing
/// (the heartbeat reports `popup_first_start_enabled: false`). Flipping it is
/// a reviewed code change, never a launch option.
pub const POPUP_FIRST_START_LATCH: bool = false;

/// Whether the extra other-slot listing of the `process_save` path may run
/// now: the path is effectively on (flag AND latch), a popup is on screen,
/// no battle anchor owns it, and the trial rules have not expired (F6: the
/// D-064 listing exception expires with the other trial rules).
pub fn first_start_listing_allowed(
    effective: bool,
    screen_is_popup: bool,
    battle_anchor: bool,
    now_ms: u128,
) -> bool {
    effective && screen_is_popup && !battle_anchor && now_ms < POPUP_EXPIRES_MS
}

/// What proved that a popup belongs to the watched slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorKind {
    /// A battle proven in the watched slot by this process (D-073).
    Battle,
    /// D-076: this process has been writing the watched slot and no other.
    ProcessSave,
    /// D-081: the user's hardware F10 press on a stable popup (the grant of
    /// `crate::start`; the F10 grant carries the other evidence).
    F10Start,
}

impl AnchorKind {
    /// The name used in the heartbeat (`popup_anchor_kind`) and in
    /// `POPUP_INTENT anchor=`.
    pub fn name(self) -> &'static str {
        match self {
            AnchorKind::Battle => "battle",
            AnchorKind::ProcessSave => "process_save",
            AnchorKind::F10Start => "f10",
        }
    }
    /// Popup heartbeats in a row the gate needs for this anchor kind.
    pub fn min_streak(self) -> u32 {
        match self {
            AnchorKind::Battle => POPUP_MIN_STREAK,
            AnchorKind::ProcessSave => POPUP_FIRST_START_STREAK,
            AnchorKind::F10Start => crate::start::F10_STABLE_HEARTBEATS,
        }
    }
}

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

/// One heartbeat's input to the `process_save` anchor.
#[derive(Debug, Clone, Copy)]
pub struct FirstStartInput<'a> {
    /// `--popup-first-start` was given. Off: nothing is ever anchored.
    pub enabled: bool,
    pub now_ms: u128,
    /// The heartbeat's screen name (`none` when no fresh reading).
    pub screen: &'a str,
    /// The popup's single known button (`None`: not exactly one known).
    pub button: Option<crate::screen::PopupButton>,
    /// The screen/save state signature of the fresh reading.
    pub sig: Option<u64>,
    /// Identity of the followed Darkest process, read within the last 3 s.
    pub identity: Option<GameIdentity>,
    /// The battle chain has an anchor: that path owns the popup.
    pub battle_anchor: bool,
    pub profile: Option<u8>,
    /// Modification time of the watched slot's raid file (`None`: none).
    pub raid_mtime_ms: Option<u128>,
    pub slot_root_detected: bool,
    /// Every other slot is quiet since the GAME PROCESS start (names and
    /// times only; `slot_quiet::other_slots_quiet` with `since` = the
    /// creation time of `identity`). Computed only when the rest holds.
    pub others_quiet_since_game_start: bool,
}

/// D-076: the `process_save` anchor, for a popup already on screen when
/// there is no battle anchor. All of these must hold on every heartbeat:
///  * the flag, profile_1, exactly the one followed Darkest process (PID and
///    creation time recorded here; act2.ps1 re-counts the processes and
///    compares both at the click);
///  * the profile_1 raid file exists, was written AFTER the game process
///    started and at most 30 min ago;
///  * all other slots are quiet since the game process start (no write, no
///    raid file);
///  * the popup reading is stable for [`POPUP_FIRST_START_STREAK`]
///    heartbeats in a row: the same single known button, the same state
///    signature, the same process, no `none` / `unknown` / other screen, no
///    heartbeat gap above [`POPUP_MAX_GAP_MS`].
///
/// An anchor that was established and is then lost for any reason is SPENT:
/// the path stays closed for the rest of the advisor run (at most one
/// episode per run). The path is also spent as soon as a battle anchor has
/// been seen in the run (F5: it serves only a popup that was already up
/// before any play). Per GAME process, act2.ps1/popup.ps1 count
/// `POPUP_INTENT anchor=process_save` lines since the game process started
/// (F2) and refuse after any `POPUP_DONE` since then.
#[derive(Debug, Clone, Default)]
pub struct FirstStartAnchor {
    identity: Option<GameIdentity>,
    button: Option<crate::screen::PopupButton>,
    sig: Option<u64>,
    last_hb_ms: Option<u128>,
    stable: u32,
    anchor_ms: Option<u128>,
    spent: bool,
    blockers: Vec<&'static str>,
}

impl FirstStartAnchor {
    fn reset_run(&mut self) {
        self.identity = None;
        self.button = None;
        self.sig = None;
        self.stable = 0;
        if self.anchor_ms.take().is_some() {
            self.spent = true;
        }
    }

    pub fn update(&mut self, i: &FirstStartInput) {
        if !i.enabled {
            // The default: nothing is tracked, nothing can anchor.
            self.reset_run();
            self.last_hb_ms = Some(i.now_ms);
            self.blockers = vec!["flag_off"];
            return;
        }
        // F5: a battle anchor, once seen, closes this path for the run.
        if i.battle_anchor {
            self.spent = true;
        }
        let mut b: Vec<&'static str> = Vec::new();
        // Hard conditions: any failure drops the run (and spends an
        // established anchor).
        if i.now_ms >= POPUP_EXPIRES_MS {
            b.push("expired");
        }
        if self.spent {
            b.push("run_spent");
        }
        if i.battle_anchor {
            b.push("battle_anchor_owns_the_popup");
        }
        if i.profile != Some(1) {
            b.push("not_profile_1");
        }
        if !i.slot_root_detected {
            b.push("save_folder_not_detected");
        }
        match (i.raid_mtime_ms, i.identity) {
            (None, _) => b.push("raid_file_missing"),
            (Some(m), Some((_, created))) => {
                if m <= u128::from(created) {
                    b.push("raid_not_written_after_game_start");
                }
                if m > i.now_ms || i.now_ms - m > POPUP_FIRST_START_RAID_MAX_AGE_MS {
                    b.push("raid_not_within_30_min");
                }
            }
            (Some(_), None) => {}
        }
        if i.identity.is_none() {
            b.push("no_game_identity");
        }
        if !i.others_quiet_since_game_start {
            b.push("other_slots_not_quiet_since_game_start");
        }
        // The popup reading itself.
        let popup_ok = i.screen == "popup" && i.button.is_some() && i.sig.is_some();
        if i.screen != "popup" {
            b.push("not_popup_screen");
        } else if !popup_ok {
            b.push("popup_button_or_state_unknown");
        }
        if !b.is_empty() {
            self.reset_run();
            self.last_hb_ms = Some(i.now_ms);
            self.blockers = b;
            return;
        }
        // Stability: continuity with the previous heartbeat.
        let gap_ok = self
            .last_hb_ms
            .is_some_and(|t| i.now_ms >= t && i.now_ms - t <= POPUP_MAX_GAP_MS);
        let same = self.stable > 0
            && gap_ok
            && self.identity == i.identity
            && self.button == i.button
            && self.sig == i.sig;
        self.last_hb_ms = Some(i.now_ms);
        if same {
            self.stable = self.stable.saturating_add(1);
        } else {
            // A run that was anchored and broke is spent; a run that never
            // got there simply starts again.
            if self.anchor_ms.take().is_some() {
                self.spent = true;
                self.reset_run();
                self.blockers = vec!["run_spent"];
                return;
            }
            self.identity = i.identity;
            self.button = i.button;
            self.sig = i.sig;
            self.stable = 1;
        }
        if self.stable >= POPUP_FIRST_START_STREAK {
            self.anchor_ms.get_or_insert(i.now_ms);
            self.blockers.clear();
        } else {
            self.blockers = vec!["popup_not_stable_long_enough"];
        }
    }

    /// When the anchor was established; `Some` only while every condition
    /// still holds.
    pub fn anchor_ms(&self) -> Option<u128> {
        self.anchor_ms
    }
    /// The process the anchor was taken for.
    pub fn identity(&self) -> Option<GameIdentity> {
        self.anchor_ms.and(self.identity)
    }
    /// Consecutive stable popup heartbeats.
    pub fn stable(&self) -> u32 {
        self.stable
    }
    /// Why there is no anchor now (reporting only; empty with an anchor).
    pub fn blockers(&self) -> &[&'static str] {
        &self.blockers
    }
    /// The anchor was established and lost: no further `process_save`
    /// anchor in this advisor run.
    pub fn spent(&self) -> bool {
        self.spent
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
    /// Which anchor carries the popup (`anchor_ms` belongs to it).
    pub anchor_kind: Option<AnchorKind>,
    pub anchor_ms: Option<u128>,
    /// Battle anchor: the episode began right after play. `process_save`:
    /// true (the anchor itself covers the popup; see [`FirstStartAnchor`]).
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
    need(
        g.streak
            >= g.anchor_kind
                .map_or(POPUP_MIN_STREAK, AnchorKind::min_streak),
        "popup_streak",
    );
    need(g.anchor_ms.is_some(), "no_anchor_chain");
    need(
        g.anchor_ms
            .is_none_or(|t| t <= g.now_ms && g.now_ms - t <= POPUP_ANCHOR_WINDOW_MS),
        "anchor_too_old",
    );
    need(g.episode_ok, "episode_not_after_play");
    // Named for what it checks: the live process identity is unread or is
    // not the one recorded with the anchor (it also fails with no anchor).
    need(g.identity_ok, "game_identity_unconfirmed");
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
            anchor_kind: Some(AnchorKind::Battle),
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
                "popup_streak",
                Box::new(|g| {
                    g.anchor_kind = Some(AnchorKind::ProcessSave);
                    g.streak = POPUP_FIRST_START_STREAK - 1;
                }),
            ),
            (
                "anchor_too_old",
                Box::new(|g| g.anchor_ms = Some(g.now_ms - POPUP_ANCHOR_WINDOW_MS - 1)),
            ),
            (
                "anchor_too_old",
                Box::new(|g| g.anchor_ms = Some(g.now_ms + 1)),
            ),
            ("episode_not_after_play", Box::new(|g| g.episode_ok = false)),
            (
                "game_identity_unconfirmed",
                Box::new(|g| g.identity_ok = false),
            ),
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

    #[test]
    fn a_process_save_popup_needs_the_longer_streak_and_a_battle_one_does_not() {
        let mut g = open();
        g.anchor_kind = Some(AnchorKind::ProcessSave);
        g.streak = POPUP_FIRST_START_STREAK;
        assert!(popup_dismiss_blockers(&g).is_empty());
        g.streak = 5;
        assert_eq!(popup_dismiss_blockers(&g), vec!["popup_streak"]);
        let mut g = open();
        g.streak = 5;
        assert!(popup_dismiss_blockers(&g).is_empty());
    }

    // ---- D-076: the process_save anchor -------------------------------------

    use crate::screen::PopupButton;

    const GAME: GameIdentity = (4242, 1_000);
    const T0: u128 = 5_000_000;

    fn fsi(now: u128) -> FirstStartInput<'static> {
        FirstStartInput {
            enabled: true,
            now_ms: now,
            screen: "popup",
            button: Some(PopupButton::Close),
            sig: Some(77),
            identity: Some(GAME),
            battle_anchor: false,
            profile: Some(1),
            raid_mtime_ms: Some(T0 - 60_000),
            slot_root_detected: true,
            others_quiet_since_game_start: true,
        }
    }

    /// `n` heartbeats 2 s apart starting at `T0`; returns the next time.
    fn run(a: &mut FirstStartAnchor, n: u32) -> u128 {
        let mut t = T0;
        for _ in 0..n {
            a.update(&fsi(t));
            t += 2_000;
        }
        t
    }

    #[test]
    fn the_anchor_appears_with_the_15th_stable_heartbeat_and_not_before() {
        let mut a = FirstStartAnchor::default();
        run(&mut a, POPUP_FIRST_START_STREAK - 1);
        assert_eq!(a.anchor_ms(), None);
        assert_eq!(a.stable(), POPUP_FIRST_START_STREAK - 1);
        assert_eq!(a.blockers(), ["popup_not_stable_long_enough"]);
        let t = T0 + 14 * 2_000;
        a.update(&fsi(t));
        assert_eq!(a.anchor_ms(), Some(t));
        assert_eq!(a.identity(), Some(GAME));
        assert!(a.blockers().is_empty());
        // It stays (same time) while everything holds.
        a.update(&fsi(t + 2_000));
        assert_eq!(a.anchor_ms(), Some(t));
        assert!(!a.spent());
    }

    #[test]
    fn the_flag_off_never_anchors() {
        let mut a = FirstStartAnchor::default();
        let mut t = T0;
        for _ in 0..40 {
            let mut i = fsi(t);
            i.enabled = false;
            a.update(&i);
            t += 2_000;
        }
        assert_eq!(a.anchor_ms(), None);
        assert_eq!(a.stable(), 0);
        assert_eq!(a.blockers(), ["flag_off"]);
    }

    #[test]
    fn every_hard_condition_blocks_by_name() {
        type M = (&'static str, Box<dyn Fn(&mut FirstStartInput)>);
        let cases: Vec<M> = vec![
            (
                "battle_anchor_owns_the_popup",
                Box::new(|i| i.battle_anchor = true),
            ),
            ("not_profile_1", Box::new(|i| i.profile = Some(0))),
            (
                "expired",
                Box::new(|i| {
                    i.now_ms = POPUP_EXPIRES_MS;
                    i.raid_mtime_ms = Some(i.now_ms - 60_000);
                }),
            ),
            ("not_profile_1", Box::new(|i| i.profile = None)),
            (
                "save_folder_not_detected",
                Box::new(|i| i.slot_root_detected = false),
            ),
            ("raid_file_missing", Box::new(|i| i.raid_mtime_ms = None)),
            // Written before the game process started (and equal).
            (
                "raid_not_written_after_game_start",
                Box::new(|i| i.raid_mtime_ms = Some(999)),
            ),
            (
                "raid_not_written_after_game_start",
                Box::new(|i| i.raid_mtime_ms = Some(1_000)),
            ),
            (
                "raid_not_within_30_min",
                Box::new(|i| {
                    i.raid_mtime_ms = Some(i.now_ms - POPUP_FIRST_START_RAID_MAX_AGE_MS - 1)
                }),
            ),
            (
                "raid_not_within_30_min",
                Box::new(|i| i.raid_mtime_ms = Some(i.now_ms + 1)),
            ),
            ("no_game_identity", Box::new(|i| i.identity = None)),
            (
                "other_slots_not_quiet_since_game_start",
                Box::new(|i| i.others_quiet_since_game_start = false),
            ),
            ("not_popup_screen", Box::new(|i| i.screen = "none")),
            ("not_popup_screen", Box::new(|i| i.screen = "unknown")),
            ("not_popup_screen", Box::new(|i| i.screen = "combat")),
            (
                "popup_button_or_state_unknown",
                Box::new(|i| i.button = None),
            ),
            ("popup_button_or_state_unknown", Box::new(|i| i.sig = None)),
        ];
        for (want, f) in cases {
            // From the start: never anchors.
            let mut a = FirstStartAnchor::default();
            let mut t = T0;
            for _ in 0..30 {
                let mut i = fsi(t);
                f(&mut i);
                a.update(&i);
                t += 2_000;
            }
            assert_eq!(a.anchor_ms(), None, "{want}");
            assert!(a.blockers().contains(&want), "{want}: {:?}", a.blockers());
            // After an anchor exists: the failure drops it and SPENDS the run.
            let mut a = FirstStartAnchor::default();
            let t = run(&mut a, POPUP_FIRST_START_STREAK);
            assert!(a.anchor_ms().is_some(), "{want}");
            let mut i = fsi(t);
            f(&mut i);
            a.update(&i);
            assert_eq!(a.anchor_ms(), None, "{want}");
            assert!(a.spent(), "{want}");
            // Even a perfect 15 more heartbeats cannot re-anchor.
            let mut t = t + 2_000;
            for _ in 0..30 {
                a.update(&fsi(t));
                t += 2_000;
            }
            assert_eq!(a.anchor_ms(), None, "{want}: spent run");
            assert!(a.blockers().contains(&"run_spent"), "{want}");
        }
    }

    #[test]
    fn the_raid_age_bound_is_inclusive_at_30_minutes() {
        let mut a = FirstStartAnchor::default();
        let mut t = T0;
        for _ in 0..POPUP_FIRST_START_STREAK {
            let mut i = fsi(t);
            i.raid_mtime_ms = Some(t - POPUP_FIRST_START_RAID_MAX_AGE_MS);
            a.update(&i);
            t += 2_000;
        }
        // Exactly 30 min old on every heartbeat is still inside the bound.
        assert!(a.anchor_ms().is_some());
    }

    #[test]
    fn an_aging_raid_file_closes_the_anchor_for_good() {
        let mut a = FirstStartAnchor::default();
        let mtime = T0 - 60_000;
        let mut t = T0;
        for _ in 0..POPUP_FIRST_START_STREAK {
            let mut i = fsi(t);
            i.raid_mtime_ms = Some(mtime);
            a.update(&i);
            t += 2_000;
        }
        assert!(a.anchor_ms().is_some());
        let mut i = fsi(mtime + POPUP_FIRST_START_RAID_MAX_AGE_MS + 1);
        i.raid_mtime_ms = Some(mtime);
        a.update(&i);
        assert_eq!(a.anchor_ms(), None);
        assert!(a.spent());
    }

    #[test]
    fn an_unstable_popup_restarts_the_count() {
        type M = (&'static str, Box<dyn Fn(&mut FirstStartInput)>);
        // Each change happens once at the 10th heartbeat and then stays.
        let cases: Vec<M> = vec![
            (
                "button",
                Box::new(|i| i.button = Some(PopupButton::BottomCentre)),
            ),
            ("state signature", Box::new(|i| i.sig = Some(78))),
            ("process id", Box::new(|i| i.identity = Some((4243, 1_000)))),
            (
                "process start",
                Box::new(|i| i.identity = Some((4242, 1_500))),
            ),
        ];
        for (why, f) in cases {
            let mut a = FirstStartAnchor::default();
            let mut t = T0;
            for k in 0..(10 + POPUP_FIRST_START_STREAK - 1) {
                let mut i = fsi(t);
                if k >= 10 {
                    f(&mut i);
                }
                a.update(&i);
                t += 2_000;
            }
            // 10 old + 14 new: still short of 15 in a row.
            assert_eq!(a.anchor_ms(), None, "{why}");
            assert_eq!(a.stable(), POPUP_FIRST_START_STREAK - 1, "{why}");
            let mut i = fsi(t);
            f(&mut i);
            a.update(&i);
            assert!(
                a.anchor_ms().is_some(),
                "{why}: 15 in a row after the change"
            );
        }
    }

    #[test]
    fn a_none_a_gap_or_another_screen_inside_the_streak_restarts_it() {
        for why in ["none", "unknown", "dungeon_explore", "gap"] {
            let mut a = FirstStartAnchor::default();
            let mut t = run(&mut a, 10);
            if why == "gap" {
                t += 1_001; // 3001 ms since the last heartbeat
            } else {
                let mut i = fsi(t);
                i.screen = match why {
                    "none" => "none",
                    "unknown" => "unknown",
                    _ => "dungeon_explore",
                };
                a.update(&i);
                assert_eq!(a.stable(), 0, "{why}");
                t += 2_000;
            }
            for _ in 0..(POPUP_FIRST_START_STREAK - 1) {
                a.update(&fsi(t));
                t += 2_000;
            }
            assert_eq!(a.anchor_ms(), None, "{why}");
            a.update(&fsi(t));
            assert!(a.anchor_ms().is_some(), "{why}");
        }
    }

    #[test]
    fn an_established_anchor_is_spent_when_the_popup_ends_so_a_second_popup_never_anchors() {
        let mut a = FirstStartAnchor::default();
        let t = run(&mut a, POPUP_FIRST_START_STREAK);
        assert!(a.anchor_ms().is_some());
        // The popup goes away (clicked or closed by hand).
        let mut i = fsi(t);
        i.screen = "dungeon_explore";
        a.update(&i);
        assert_eq!(a.anchor_ms(), None);
        assert!(a.spent());
        // A later popup, however stable, is not anchored by this path.
        let mut t = t + 2_000;
        for _ in 0..40 {
            a.update(&fsi(t));
            t += 2_000;
        }
        assert_eq!(a.anchor_ms(), None);
        assert_eq!(a.identity(), None);
    }

    #[test]
    fn a_popup_that_never_reached_the_anchor_does_not_spend_the_run() {
        let mut a = FirstStartAnchor::default();
        let t = run(&mut a, 10);
        let mut i = fsi(t);
        i.screen = "dungeon_explore";
        a.update(&i);
        assert!(!a.spent());
        let mut t = t + 2_000;
        for _ in 0..POPUP_FIRST_START_STREAK {
            a.update(&fsi(t));
            t += 2_000;
        }
        assert!(a.anchor_ms().is_some());
    }

    #[test]
    fn a_battle_anchor_closes_the_path_for_the_rest_of_the_run() {
        // F5: the path serves only a popup that was up before any play.
        let mut a = FirstStartAnchor::default();
        let mut t = T0;
        for _ in 0..30 {
            let mut i = fsi(t);
            i.battle_anchor = true;
            a.update(&i);
            t += 2_000;
        }
        assert_eq!(a.anchor_ms(), None);
        assert!(a.spent());
        // The battle chain breaks later; a clean, stable popup is still
        // refused by this path.
        for _ in 0..40 {
            a.update(&fsi(t));
            t += 2_000;
        }
        assert_eq!(a.anchor_ms(), None);
        assert!(a.blockers().contains(&"run_spent"));
    }

    #[test]
    fn a_single_battle_anchor_heartbeat_between_popups_spends_the_run() {
        let mut a = FirstStartAnchor::default();
        let mut t = run(&mut a, 10);
        let mut i = fsi(t);
        i.battle_anchor = true;
        i.screen = "combat";
        a.update(&i);
        assert!(a.spent());
        t += 2_000;
        for _ in 0..POPUP_FIRST_START_STREAK + 5 {
            a.update(&fsi(t));
            t += 2_000;
        }
        assert_eq!(a.anchor_ms(), None);
    }

    #[test]
    fn the_latch_is_off_in_the_shipped_code_and_gates_the_listing() {
        // Flip this assertion together with the reviewed change that sets
        // the latch (after E7 is recorded and reviewed).
        assert!(!std::hint::black_box(POPUP_FIRST_START_LATCH));
        // effective = flag AND latch; the listing needs a popup, no battle
        // anchor and an unexpired trial.
        assert!(first_start_listing_allowed(true, true, false, T0));
        assert!(!first_start_listing_allowed(false, true, false, T0));
        assert!(!first_start_listing_allowed(true, false, false, T0));
        assert!(!first_start_listing_allowed(true, true, true, T0));
        assert!(!first_start_listing_allowed(
            true,
            true,
            false,
            POPUP_EXPIRES_MS
        ));
        assert!(first_start_listing_allowed(
            true,
            true,
            false,
            POPUP_EXPIRES_MS - 1
        ));
    }
}
