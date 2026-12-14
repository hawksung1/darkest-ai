//! D-081 (proposed; user direction 2026-12-14): "F10 = start". The user's
//! hardware F10 press is the ONE explicit consent that replaces the manual
//! first click, for the first popup and the first combat click of an advisor
//! run. Design, the list of gates F10 satisfies and the ones that remain, and
//! the bypass analysis: `docs/design/f10-start.md`.
//!
//! Nothing here sends input and nothing here reads a file's contents. This
//! module only decides what the advisor's heartbeat reports (`f10_*` fields
//! and the popup anchor kind `f10`, `first_click_ok`'s F10 requirement), which
//! the PC helpers (`tools/pc-helpers`) re-check before the one click they may
//! send. The press itself comes from `dd_ui::control::StartPress` (hardware
//! events only, game in front, no modifier, one per physical press).
//!
//! A *grant* exists only while ALL of these hold on every heartbeat, and is
//! minted only by a fresh press (<= [`F10_PRESS_MAX_AGE_MS`] old) at a moment
//! when they all held:
//!  * the trial rules are not expired, the STOP file is absent (unknown =
//!    present), no stop chord was seen, the game window is in front;
//!  * the watched slot is `profile_1` under the detected save folder, the
//!    advisor has run >= 30 s, exactly one followed game process whose
//!    identity (PID + creation time) was read <= 3 s ago;
//!  * every other slot is quiet since the GAME PROCESS start (names and times
//!    only, `slot_quiet`, the D-064 exception; no new listing site);
//!  * the screen reading (kind, popup button, state signature, process) has
//!    been the same for >= [`F10_STABLE_HEARTBEATS`] heartbeats (10 s) with no
//!    gap above 3 s;
//!  * popup: no battle anchor (that path owns the popup), the single known
//!    button has a verified registry entry, `profile_1`'s raid file was
//!    written after the game process started and within 30 min, the badge
//!    has been presented for at least 1 s;
//!  * combat: a ranked action exists, the combat badge has been presented
//!    for at least 1 s, and every D-064/D-065 first-click gate except F10
//!    itself holds (the identity evidence for a battle is NOT replaced by
//!    the press).
//!
//! The grant lives at most [`F10_GRANT_TTL_MS`], and dies (it is never
//! revived: a new press is needed) the moment any condition fails or the
//! reading changes. Single use and the per-run / per-game-process click
//! budgets are enforced by the helpers from the actions log, because only
//! they see the click (design 4.5).

use std::path::{Path, PathBuf};

use crate::popup::{GameIdentity, POPUP_EXPIRES_MS, POPUP_FIRST_START_RAID_MAX_AGE_MS};
use crate::screen::PopupButton;

/// D-081 review B3 (CEO decision, option b): the compiled-in latch of the F10
/// POPUP route. A popup carries no slot data, so a press cannot be tied to
/// `profile_1` rather than the user's real campaign (R1 of
/// `docs/research/popup-first-start.md`, T3 of `docs/design/f10-start.md`).
/// It stays `false` in every build until a slot-identity signal exists (E7 in
/// `docs/phase0-recon.md`) and the route is security-reviewed again; while it
/// is `false` no popup grant can exist, whatever the user presses (the
/// heartbeat says `f10_popup_latched: true`). Only the COMBAT consent is live.
/// Flipping it is a reviewed code change, never a launch option. The code and
/// tests of the route stay; tests flip the latch through
/// [`StartInput::popup_latch_open`] and `Session::f10_popup_latch`.
pub const POPUP_F10_ANCHOR_LATCH: bool = false;

/// Test-only override of the latch (defence in depth, review hardening 2):
/// true only when dd-app itself is built with its dev-only `test-support`
/// feature (a self dev-dependency; CI checks that no normal build has it).
const POPUP_LATCH_TEST_OVERRIDE: bool = cfg!(feature = "test-support");

/// Whether the popup route is open: what a caller asks for AND the compiled-in
/// latch (or the test override). A caller passing `true` cannot open a route
/// that [`POPUP_F10_ANCHOR_LATCH`] keeps shut.
fn popup_route_open(requested: bool, test_override: bool) -> bool {
    requested && (POPUP_F10_ANCHOR_LATCH || test_override)
}

/// Same expiry as the trial rules F10 builds on (2026-12-26 00:00 KST).
pub const F10_EXPIRES_MS: u128 = POPUP_EXPIRES_MS;
/// Heartbeats (2 s apart) the reading must have been stable: N = 5, 10 s.
pub const F10_STABLE_HEARTBEATS: u32 = 5;
/// A press is evaluated at the next heartbeat; older than this it is stale.
pub const F10_PRESS_MAX_AGE_MS: u128 = 4_000;
/// How long a grant may live (an agent turn must fit in it).
pub const F10_GRANT_TTL_MS: u128 = 120_000;
/// The badge of the click about to be sent must have been presented this long.
pub const F10_BADGE_MIN_MS: u128 = 1_000;
/// Advisor uptime before F10 counts (same as the other gates).
pub const F10_MIN_UPTIME_MS: u128 = 30_000;
/// Longest gap between two heartbeats inside a stable run.
pub const F10_MAX_GAP_MS: u128 = 3_000;

/// What the press starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartKind {
    /// The first popup's verified dismiss button (`act2.ps1 -a popup-dismiss`).
    Popup,
    /// The first combat click (`act2.ps1 -a click`, D-064 first-click path).
    Combat,
}

impl StartKind {
    pub fn name(self) -> &'static str {
        match self {
            StartKind::Popup => "popup",
            StartKind::Combat => "combat",
        }
    }
    fn of_screen(screen: &str) -> Option<StartKind> {
        match screen {
            "popup" => Some(StartKind::Popup),
            "combat" => Some(StartKind::Combat),
            _ => None,
        }
    }
}

/// `%USERPROFILE%\dd-watch\STOP`, the helpers' STOP file. `None` when the
/// profile folder is unknown (then [`stop_file_present`] says "present").
pub fn stop_file_path() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .filter(|v| !v.is_empty())
        .map(|p| PathBuf::from(p).join("dd-watch").join("STOP"))
}

/// Whether the STOP file stops us. Fails closed: an unknown path or any error
/// other than "not found" counts as present. Names a single file; lists no
/// folder.
pub fn stop_file_present(path: Option<&Path>) -> bool {
    match path {
        None => true,
        Some(p) => match std::fs::metadata(p) {
            Ok(_) => true,
            Err(e) => e.kind() != std::io::ErrorKind::NotFound,
        },
    }
}

/// Every reason name the tracker can report (refusals and blockers); each has
/// the catalog keys `f10-refused-<name with - for _>` in en and ko (a test
/// keeps the two in step).
pub const ALL_REASONS: &[&str] = &[
    "expired",
    "stop_file",
    "game_not_foreground",
    "not_profile_1",
    "save_folder_not_detected",
    "uptime",
    "no_game_identity",
    "not_a_start_screen",
    "state_unknown",
    "screen_unstable",
    "other_slots_not_quiet_since_game_start",
    "popup_route_latched",
    "battle_anchor_owns_the_popup",
    "popup_button_unknown_or_unverified",
    "raid_file_missing",
    "raid_not_written_after_game_start",
    "raid_not_within_30_min",
    "badge_not_shown",
    "no_ranked_action",
    "first_click_gates_closed",
    "cancelled_by_stop_chord",
    "press_stale",
    "press_in_the_future",
    "grant_already_live",
    "grant_expired",
    "reading_changed",
];

/// The HUD catalog key of a refusal reason.
pub fn reason_key(reason: &str) -> String {
    format!("f10-refused-{}", reason.replace('_', "-"))
}

/// One heartbeat's input.
#[derive(Debug, Clone, Copy)]
pub struct StartInput<'a> {
    pub now_ms: u128,
    pub uptime_ms: u128,
    /// A hardware F10 press (OS time, unix ms) seen since the last update.
    pub press_ms: Option<u128>,
    /// A stop chord was seen since the last update.
    pub cancel: bool,
    /// The STOP file is present (or unknown).
    pub stop_file_present: bool,
    /// The game window is in front now.
    pub game_foreground: bool,
    /// The heartbeat's screen name (`none` when no fresh reading).
    pub screen: &'a str,
    /// The screen/save state signature of the fresh reading.
    pub sig: Option<u64>,
    /// The popup's single known button (`None`: not exactly one known).
    pub button: Option<PopupButton>,
    /// The clickable registry's verified flag for that button.
    pub button_verified: bool,
    /// Identity of the followed Darkest process, read within the last 3 s.
    pub identity: Option<GameIdentity>,
    pub profile: Option<u8>,
    pub slot_root_detected: bool,
    /// Every other slot quiet since the GAME PROCESS start (names and times
    /// only). `None` = not computed this heartbeat (only allowed when no
    /// press or grant needs it; otherwise it counts as not quiet).
    pub others_quiet_since_game_start: Option<bool>,
    /// Modification time of the watched slot's raid file.
    pub raid_mtime_ms: Option<u128>,
    /// The battle chain has an anchor (it owns the popup).
    pub battle_anchor: bool,
    /// How long the popup's dismiss badge has been presented.
    pub popup_badge_ms: Option<u128>,
    /// The latest combat advice has at least one ranked action.
    pub ranked_action: bool,
    /// How long a combat badge has been presented.
    pub combat_badge_ms: Option<u128>,
    /// Every D-064/D-065 first-click gate except the F10 one is open.
    pub d064_gates_open: bool,
    /// The popup route's latch is open ([`POPUP_F10_ANCHOR_LATCH`]; only
    /// tests pass `true`). Closed: a popup screen never gets a grant.
    pub popup_latch_open: bool,
}

/// Every failed condition by name (empty = a press would mint a grant now).
/// `stable` is the stable-heartbeat count including this one; `strict` means
/// a press or grant needs the optional listing result.
pub fn blockers(i: &StartInput, stable: u32, strict: bool) -> Vec<&'static str> {
    blockers_with(i, stable, strict, POPUP_LATCH_TEST_OVERRIDE)
}

/// [`blockers`] with the test override of the popup latch spelled out, so a
/// test can run it as the shipped build does (`false`).
fn blockers_with(
    i: &StartInput,
    stable: u32,
    strict: bool,
    latch_override: bool,
) -> Vec<&'static str> {
    let mut out = Vec::new();
    let mut need = |ok: bool, name: &'static str| {
        if !ok {
            out.push(name);
        }
    };
    let kind = StartKind::of_screen(i.screen);
    need(i.now_ms < F10_EXPIRES_MS, "expired");
    need(!i.stop_file_present, "stop_file");
    need(i.game_foreground, "game_not_foreground");
    need(i.profile == Some(1), "not_profile_1");
    need(i.slot_root_detected, "save_folder_not_detected");
    need(i.uptime_ms >= F10_MIN_UPTIME_MS, "uptime");
    need(i.identity.is_some(), "no_game_identity");
    need(kind.is_some(), "not_a_start_screen");
    need(i.sig.is_some(), "state_unknown");
    need(stable >= F10_STABLE_HEARTBEATS, "screen_unstable");
    match i.others_quiet_since_game_start {
        Some(q) => need(q, "other_slots_not_quiet_since_game_start"),
        None => need(!strict, "other_slots_not_quiet_since_game_start"),
    }
    match kind {
        Some(StartKind::Popup) => {
            need(
                popup_route_open(i.popup_latch_open, latch_override),
                "popup_route_latched",
            );
            need(!i.battle_anchor, "battle_anchor_owns_the_popup");
            need(
                i.button.is_some() && i.button_verified,
                "popup_button_unknown_or_unverified",
            );
            match (i.raid_mtime_ms, i.identity) {
                (None, _) => need(false, "raid_file_missing"),
                (Some(m), Some((_, created))) => {
                    need(m > u128::from(created), "raid_not_written_after_game_start");
                    need(
                        m <= i.now_ms && i.now_ms - m <= POPUP_FIRST_START_RAID_MAX_AGE_MS,
                        "raid_not_within_30_min",
                    );
                }
                (Some(_), None) => {}
            }
            need(
                i.popup_badge_ms.is_some_and(|m| m >= F10_BADGE_MIN_MS),
                "badge_not_shown",
            );
        }
        Some(StartKind::Combat) => {
            need(i.ranked_action, "no_ranked_action");
            need(
                i.combat_badge_ms.is_some_and(|m| m >= F10_BADGE_MIN_MS),
                "badge_not_shown",
            );
            need(i.d064_gates_open, "first_click_gates_closed");
        }
        None => {}
    }
    out
}

/// What a grant is bound to: the exact reading it was minted on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Track {
    kind: StartKind,
    button: Option<PopupButton>,
    sig: Option<u64>,
    identity: Option<GameIdentity>,
}

/// A live grant.
#[derive(Debug, Clone, Copy)]
pub struct Grant {
    pub kind: StartKind,
    /// OS time of the press that minted it (the helpers' single-use key).
    pub press_ms: u128,
    pub minted_ms: u128,
    track: Track,
}

impl Grant {
    pub fn expires_ms(&self) -> u128 {
        self.press_ms + F10_GRANT_TTL_MS
    }
    pub fn identity(&self) -> Option<GameIdentity> {
        self.track.identity
    }
}

/// The F10 consent tracker. One `update` per heartbeat.
#[derive(Debug, Clone, Default)]
pub struct StartConsent {
    track: Option<Track>,
    last_hb_ms: Option<u128>,
    stable: u32,
    grant: Option<Grant>,
    cancelled: bool,
    last_key_ms: Option<u128>,
    last_press_ms: Option<u128>,
    /// Why the last evaluated press made no grant, or why the last grant
    /// ended (reporting only).
    last_refusal: Vec<&'static str>,
    /// Why a press would be refused right now (reporting only).
    blockers: Vec<&'static str>,
}

impl StartConsent {
    /// A hardware F10 key event (press, repeat or release) happened at this
    /// OS time (unix ms): the helpers' "no user input after F10" rule needs
    /// the latest one.
    pub fn note_key(&mut self, at_ms: u128) {
        self.last_key_ms = Some(self.last_key_ms.map_or(at_ms, |t| t.max(at_ms)));
    }

    pub fn update(&mut self, i: &StartInput) {
        let kind = StartKind::of_screen(i.screen);
        let track = kind.map(|k| Track {
            kind: k,
            button: i.button,
            sig: i.sig,
            identity: i.identity,
        });
        let gap_ok = self
            .last_hb_ms
            .is_some_and(|t| i.now_ms >= t && i.now_ms - t <= F10_MAX_GAP_MS);
        self.last_hb_ms = Some(i.now_ms);
        self.stable = match (track, self.track) {
            (Some(t), Some(old)) if gap_ok && t == old => self.stable.saturating_add(1),
            (Some(_), _) => 1,
            (None, _) => 0,
        };
        self.track = track;
        if i.cancel {
            // A stop chord ends this run's F10 for good (restart to re-arm).
            self.cancelled = true;
            self.last_refusal = vec!["cancelled_by_stop_chord"];
            self.grant = None;
        }
        let strict = i.press_ms.is_some() || self.grant.is_some();
        let mut b = blockers(i, self.stable, strict);
        if self.cancelled {
            b.push("cancelled_by_stop_chord");
        }
        // A live grant must keep holding on the very reading it was minted on.
        if let Some(g) = self.grant {
            let why = if i.now_ms >= g.expires_ms() {
                Some("grant_expired")
            } else if track != Some(g.track) {
                Some("reading_changed")
            } else {
                b.first().copied()
            };
            if let Some(w) = why {
                self.last_refusal = vec![w];
                self.grant = None;
            }
        }
        if let Some(p) = i.press_ms {
            self.last_press_ms = Some(p);
            if self.grant.is_some() {
                // A repeated press never extends or replaces a live grant.
                self.last_refusal = vec!["grant_already_live"];
            } else {
                let mut pb = b.clone();
                if p > i.now_ms {
                    pb.push("press_in_the_future");
                } else if i.now_ms - p > F10_PRESS_MAX_AGE_MS {
                    pb.push("press_stale");
                }
                match (pb.is_empty(), track) {
                    (true, Some(t)) => {
                        self.last_refusal.clear();
                        self.grant = Some(Grant {
                            kind: t.kind,
                            press_ms: p,
                            minted_ms: i.now_ms,
                            track: t,
                        });
                    }
                    _ => self.last_refusal = pb,
                }
            }
        }
        self.blockers = b;
    }

    pub fn grant(&self) -> Option<&Grant> {
        self.grant.as_ref()
    }
    /// A live grant of this kind.
    pub fn grant_of(&self, kind: StartKind) -> Option<&Grant> {
        self.grant.as_ref().filter(|g| g.kind == kind)
    }
    /// The grant that may anchor a popup (D-081): a live POPUP grant, and
    /// only while the route's latch is open. A combat grant never is one.
    pub fn popup_anchor(&self, latch_open: bool) -> Option<&Grant> {
        self.popup_anchor_with(latch_open, POPUP_LATCH_TEST_OVERRIDE)
    }

    fn popup_anchor_with(&self, latch_open: bool, latch_override: bool) -> Option<&Grant> {
        self.grant_of(StartKind::Popup)
            .filter(|_| popup_route_open(latch_open, latch_override))
    }
    pub fn stable(&self) -> u32 {
        self.stable
    }
    pub fn last_key_ms(&self) -> Option<u128> {
        self.last_key_ms
    }
    pub fn last_press_ms(&self) -> Option<u128> {
        self.last_press_ms
    }
    pub fn last_refusal(&self) -> &[&'static str] {
        &self.last_refusal
    }
    pub fn blockers(&self) -> &[&'static str] {
        &self.blockers
    }
    pub fn cancelled(&self) -> bool {
        self.cancelled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u128 = 1_000_000_000_000;
    const ID: GameIdentity = (4242, 999_999_400_000);

    fn popup_in() -> StartInput<'static> {
        StartInput {
            now_ms: NOW,
            uptime_ms: 60_000,
            press_ms: None,
            cancel: false,
            stop_file_present: false,
            game_foreground: true,
            screen: "popup",
            sig: Some(7),
            button: Some(PopupButton::Close),
            button_verified: true,
            identity: Some(ID),
            profile: Some(1),
            slot_root_detected: true,
            others_quiet_since_game_start: Some(true),
            raid_mtime_ms: Some(NOW - 60_000),
            battle_anchor: false,
            popup_badge_ms: Some(1_500),
            ranked_action: false,
            combat_badge_ms: None,
            d064_gates_open: false,
            popup_latch_open: true,
        }
    }

    fn combat_in() -> StartInput<'static> {
        StartInput {
            screen: "combat",
            button: None,
            button_verified: false,
            raid_mtime_ms: Some(NOW - 3_600_000),
            popup_badge_ms: None,
            ranked_action: true,
            combat_badge_ms: Some(1_500),
            d064_gates_open: true,
            ..popup_in()
        }
    }

    /// Feeds `n` heartbeats 2 s apart ending at `base.now_ms`.
    fn warm(c: &mut StartConsent, base: &StartInput, n: u32) {
        for k in (1..=n).rev() {
            c.update(&StartInput {
                now_ms: base.now_ms - u128::from(k) * 2_000,
                press_ms: None,
                ..*base
            });
        }
    }

    fn press_at(base: StartInput<'static>, age_ms: u128) -> StartInput<'static> {
        StartInput {
            press_ms: Some(base.now_ms - age_ms),
            ..base
        }
    }

    /// Warms with `base` (N - 1 heartbeats), then a press 1 s old is
    /// evaluated on the N-th.
    fn run(base: StartInput<'static>) -> StartConsent {
        let mut c = StartConsent::default();
        warm(&mut c, &base, F10_STABLE_HEARTBEATS - 1);
        c.update(&press_at(base, 1_000));
        c
    }

    #[test]
    fn a_press_on_a_stable_popup_mints_a_popup_grant() {
        let c = run(popup_in());
        let g = c.grant().expect("grant");
        assert_eq!(
            (g.kind, g.press_ms, g.identity()),
            (StartKind::Popup, NOW - 1_000, Some(ID))
        );
        assert!(c.last_refusal().is_empty() && c.blockers().is_empty());
        assert_eq!(g.expires_ms(), NOW - 1_000 + F10_GRANT_TTL_MS);
    }

    #[test]
    fn a_press_on_a_stable_combat_screen_mints_a_combat_grant() {
        let c = run(combat_in());
        assert_eq!(c.grant().map(|g| g.kind), Some(StartKind::Combat));
        assert!(c.grant_of(StartKind::Popup).is_none());
    }

    /// Every negative: the press must be refused with exactly this blocker.
    #[test]
    fn each_condition_is_needed_for_a_grant() {
        type Mutation = (
            &'static str,
            Box<dyn Fn(&mut StartInput<'static>)>,
            bool, // combat variant
        );
        let cases: Vec<Mutation> = vec![
            (
                "expired",
                Box::new(|i| {
                    i.now_ms = F10_EXPIRES_MS;
                    i.raid_mtime_ms = Some(F10_EXPIRES_MS - 60_000);
                }),
                false,
            ),
            (
                "popup_route_latched",
                Box::new(|i| i.popup_latch_open = false),
                false,
            ),
            ("stop_file", Box::new(|i| i.stop_file_present = true), false),
            ("stop_file", Box::new(|i| i.stop_file_present = true), true),
            (
                "game_not_foreground",
                Box::new(|i| i.game_foreground = false),
                false,
            ),
            (
                "game_not_foreground",
                Box::new(|i| i.game_foreground = false),
                true,
            ),
            // F10 on profile_0, on no slot, on another slot.
            ("not_profile_1", Box::new(|i| i.profile = Some(0)), false),
            ("not_profile_1", Box::new(|i| i.profile = Some(0)), true),
            ("not_profile_1", Box::new(|i| i.profile = Some(2)), false),
            ("not_profile_1", Box::new(|i| i.profile = None), false),
            (
                "save_folder_not_detected",
                Box::new(|i| i.slot_root_detected = false),
                false,
            ),
            ("uptime", Box::new(|i| i.uptime_ms = 29_999), false),
            ("no_game_identity", Box::new(|i| i.identity = None), false),
            ("state_unknown", Box::new(|i| i.sig = None), false),
            // Another slot changed: F10 refused.
            (
                "other_slots_not_quiet_since_game_start",
                Box::new(|i| i.others_quiet_since_game_start = Some(false)),
                false,
            ),
            (
                "other_slots_not_quiet_since_game_start",
                Box::new(|i| i.others_quiet_since_game_start = Some(false)),
                true,
            ),
            (
                "other_slots_not_quiet_since_game_start",
                Box::new(|i| i.others_quiet_since_game_start = None),
                false,
            ),
            // Popup specifics: unknown / unverified button, battle anchor,
            // raid file, badge.
            (
                "popup_button_unknown_or_unverified",
                Box::new(|i| i.button = None),
                false,
            ),
            (
                "popup_button_unknown_or_unverified",
                Box::new(|i| i.button_verified = false),
                false,
            ),
            (
                "battle_anchor_owns_the_popup",
                Box::new(|i| i.battle_anchor = true),
                false,
            ),
            (
                "raid_file_missing",
                Box::new(|i| i.raid_mtime_ms = None),
                false,
            ),
            (
                "raid_not_written_after_game_start",
                Box::new(|i| i.raid_mtime_ms = Some(999_999_400_000)),
                false,
            ),
            (
                "raid_not_within_30_min",
                Box::new(|i| {
                    // The game started long ago, the raid file is older than
                    // 30 min but still after the start.
                    i.identity = Some((4242, 996_400_000_000));
                    i.raid_mtime_ms = Some(NOW - POPUP_FIRST_START_RAID_MAX_AGE_MS - 1);
                }),
                false,
            ),
            (
                "raid_not_within_30_min",
                Box::new(|i| i.raid_mtime_ms = Some(NOW + 1)),
                false,
            ),
            (
                "badge_not_shown",
                Box::new(|i| i.popup_badge_ms = None),
                false,
            ),
            (
                "badge_not_shown",
                Box::new(|i| i.popup_badge_ms = Some(999)),
                false,
            ),
            // Combat specifics.
            (
                "no_ranked_action",
                Box::new(|i| i.ranked_action = false),
                true,
            ),
            (
                "badge_not_shown",
                Box::new(|i| i.combat_badge_ms = None),
                true,
            ),
            (
                "badge_not_shown",
                Box::new(|i| i.combat_badge_ms = Some(999)),
                true,
            ),
            (
                "first_click_gates_closed",
                Box::new(|i| i.d064_gates_open = false),
                true,
            ),
        ];
        for (want, f, combat) in cases {
            let mut base = if combat { combat_in() } else { popup_in() };
            f(&mut base);
            let c = run(base);
            assert!(c.grant().is_none(), "{want} (combat={combat})");
            assert_eq!(c.last_refusal(), [want], "{want} (combat={combat})");
            assert!(ALL_REASONS.contains(&want), "{want} has no HUD reason");
        }
    }

    #[test]
    fn a_caller_passing_true_cannot_open_a_latched_route() {
        // The shipped build: no override, the compiled-in latch decides.
        assert!(!popup_route_open(true, false));
        assert!(!popup_route_open(false, false));
        // Only the test override lets a request through; never without a request.
        assert!(popup_route_open(true, true));
        assert!(!popup_route_open(false, true));
        // This test build carries the override, as the other tests need.
        assert!(std::hint::black_box(POPUP_LATCH_TEST_OVERRIDE));
        // As the shipped build runs them (no override), a caller that says
        // "open" (`popup_latch_open: true`, a live popup grant) gets no route.
        let open = popup_in();
        assert!(open.popup_latch_open);
        assert!(
            blockers_with(&open, F10_STABLE_HEARTBEATS, true, false)
                .contains(&"popup_route_latched")
        );
        assert!(
            !blockers_with(&open, F10_STABLE_HEARTBEATS, true, true)
                .contains(&"popup_route_latched")
        );
        let c = run(popup_in());
        assert!(c.grant_of(StartKind::Popup).is_some());
        assert!(c.popup_anchor_with(true, false).is_none());
        assert!(c.popup_anchor_with(true, true).is_some());
    }

    #[test]
    fn the_popup_route_is_latched_in_the_shipped_build() {
        // B3: nothing but a reviewed code change may open it.
        assert!(!std::hint::black_box(POPUP_F10_ANCHOR_LATCH));
        // With the latch closed a perfect popup reading gets no grant, and
        // the combat route is unaffected.
        let c = run(StartInput {
            popup_latch_open: false,
            ..popup_in()
        });
        assert!(c.grant().is_none());
        assert_eq!(c.last_refusal(), ["popup_route_latched"]);
        let c = run(StartInput {
            popup_latch_open: false,
            ..combat_in()
        });
        assert_eq!(c.grant().map(|g| g.kind), Some(StartKind::Combat));
    }

    #[test]
    fn only_a_live_popup_grant_with_an_open_latch_anchors_a_popup() {
        let c = run(popup_in());
        assert!(c.popup_anchor(true).is_some());
        assert!(c.popup_anchor(false).is_none());
        // A combat grant never anchors a popup, latch open or not.
        let c = run(combat_in());
        assert!(c.grant().is_some());
        assert!(c.popup_anchor(true).is_none() && c.popup_anchor(false).is_none());
        assert!(StartConsent::default().popup_anchor(true).is_none());
    }

    #[test]
    fn an_unknown_screen_gives_no_grant() {
        for screen in ["none", "unknown", "dungeon_explore", "town"] {
            let c = run(StartInput {
                screen,
                ..popup_in()
            });
            assert!(c.grant().is_none(), "{screen}");
            assert!(c.last_refusal().contains(&"not_a_start_screen"), "{screen}");
        }
    }

    #[test]
    fn an_unstable_reading_gives_no_grant() {
        // One heartbeat short.
        let base = popup_in();
        let mut c = StartConsent::default();
        warm(&mut c, &base, F10_STABLE_HEARTBEATS - 2);
        c.update(&press_at(base, 1_000));
        assert!(c.grant().is_none());
        assert_eq!(c.last_refusal(), ["screen_unstable"]);
        // The button changes inside the window.
        let mut c = StartConsent::default();
        warm(&mut c, &base, 3);
        c.update(&StartInput {
            now_ms: NOW - 2_000,
            button: Some(PopupButton::BottomCentre),
            ..base
        });
        c.update(&press_at(base, 1_000));
        assert_eq!(c.stable(), 1);
        assert_eq!(c.last_refusal(), ["screen_unstable"]);
        // The state signature changes inside the window.
        let mut c = StartConsent::default();
        warm(&mut c, &base, 4);
        c.update(&StartInput {
            now_ms: NOW - 2_000,
            sig: Some(8),
            ..base
        });
        c.update(&press_at(base, 1_000));
        assert_eq!(c.last_refusal(), ["screen_unstable"]);
        // A heartbeat gap above 3 s breaks the run.
        let mut c = StartConsent::default();
        warm(&mut c, &base, 4);
        c.update(&StartInput {
            now_ms: NOW + 1_500,
            ..base
        });
        c.update(&StartInput {
            now_ms: NOW + 4_600,
            press_ms: Some(NOW + 4_000),
            ..base
        });
        assert_eq!(c.last_refusal(), ["screen_unstable"]);
        // A `none` reading in the middle ends it.
        let mut c = StartConsent::default();
        warm(&mut c, &base, 4);
        c.update(&StartInput {
            now_ms: NOW - 2_000,
            screen: "none",
            ..base
        });
        c.update(&press_at(base, 1_000));
        assert_eq!(c.last_refusal(), ["screen_unstable"]);
        // A different game process inside the window.
        let mut c = StartConsent::default();
        warm(&mut c, &base, 4);
        c.update(&StartInput {
            now_ms: NOW - 2_000,
            identity: Some((1, 5)),
            ..base
        });
        c.update(&press_at(base, 1_000));
        assert_eq!(c.last_refusal(), ["screen_unstable"]);
    }

    #[test]
    fn a_stale_or_future_press_is_refused() {
        let base = popup_in();
        let mut c = StartConsent::default();
        warm(&mut c, &base, F10_STABLE_HEARTBEATS - 1);
        c.update(&press_at(base, F10_PRESS_MAX_AGE_MS + 1));
        assert!(c.grant().is_none());
        assert_eq!(c.last_refusal(), ["press_stale"]);
        let mut c = StartConsent::default();
        warm(&mut c, &base, F10_STABLE_HEARTBEATS - 1);
        c.update(&StartInput {
            press_ms: Some(NOW + 1),
            ..base
        });
        assert_eq!(c.last_refusal(), ["press_in_the_future"]);
        // The boundary itself is fresh.
        let mut c = StartConsent::default();
        warm(&mut c, &base, F10_STABLE_HEARTBEATS - 1);
        c.update(&press_at(base, F10_PRESS_MAX_AGE_MS));
        assert!(c.grant().is_some());
    }

    #[test]
    fn no_press_no_grant_however_good_the_state() {
        let base = popup_in();
        let mut c = StartConsent::default();
        warm(&mut c, &base, 20);
        c.update(&base);
        assert!(c.grant().is_none());
        assert!(c.blockers().is_empty(), "everything else holds");
    }

    #[test]
    fn a_repeated_press_neither_extends_nor_replaces_a_live_grant() {
        let base = popup_in();
        let mut c = run(base);
        let first = c.grant().expect("grant").press_ms;
        // Later heartbeat, a second press: the grant is unchanged.
        let later = StartInput {
            now_ms: NOW + 2_000,
            press_ms: Some(NOW + 1_500),
            ..base
        };
        c.update(&later);
        let g = c.grant().expect("still live");
        assert_eq!((g.press_ms, g.minted_ms), (first, NOW));
        assert_eq!(c.last_refusal(), ["grant_already_live"]);
        // A press does not extend the TTL.
        c.update(&StartInput {
            now_ms: first + F10_GRANT_TTL_MS,
            press_ms: Some(first + F10_GRANT_TTL_MS - 500),
            ..base
        });
        assert!(c.grant().is_none(), "expired at press_ms + TTL");
    }

    #[test]
    fn a_grant_dies_when_anything_changes_and_needs_a_new_press() {
        let base = popup_in();
        type Change = (&'static str, Box<dyn Fn(&mut StartInput<'static>)>);
        let changes: Vec<Change> = vec![
            ("stop_file", Box::new(|i| i.stop_file_present = true)),
            (
                "game_not_foreground",
                Box::new(|i| i.game_foreground = false),
            ),
            ("not_profile_1", Box::new(|i| i.profile = Some(0))),
            (
                "other_slots_not_quiet_since_game_start",
                Box::new(|i| i.others_quiet_since_game_start = Some(false)),
            ),
            (
                "reading_changed",
                Box::new(|i| i.screen = "dungeon_explore"),
            ),
            ("reading_changed", Box::new(|i| i.sig = Some(99))),
            ("reading_changed", Box::new(|i| i.identity = Some((9, 9)))),
            ("badge_not_shown", Box::new(|i| i.popup_badge_ms = None)),
            (
                "grant_expired",
                Box::new(|i| i.now_ms = NOW + F10_GRANT_TTL_MS),
            ),
        ];
        for (want, f) in changes {
            let mut c = run(base);
            assert!(c.grant().is_some());
            let mut next = StartInput {
                now_ms: NOW + 2_000,
                ..base
            };
            f(&mut next);
            c.update(&next);
            assert!(c.grant().is_none(), "{want}");
            assert_eq!(c.last_refusal().first().copied(), Some(want), "{want}");
            // Back to the good state: still no grant without a new press.
            c.update(&StartInput {
                now_ms: NOW + 4_000,
                ..base
            });
            assert!(c.grant().is_none(), "no revival after {want}");
        }
    }

    #[test]
    fn a_stop_chord_voids_the_grant_and_blocks_the_run() {
        let base = popup_in();
        let mut c = run(base);
        assert!(c.grant().is_some());
        c.update(&StartInput {
            now_ms: NOW + 2_000,
            cancel: true,
            ..base
        });
        assert!(c.grant().is_none() && c.cancelled());
        // Even a fresh press on a perfect reading is refused afterwards.
        c.update(&StartInput {
            now_ms: NOW + 4_000,
            press_ms: Some(NOW + 3_500),
            ..base
        });
        assert!(c.grant().is_none());
        assert!(c.last_refusal().contains(&"cancelled_by_stop_chord"));
    }

    #[test]
    fn the_last_f10_key_time_only_moves_forward() {
        let mut c = StartConsent::default();
        assert_eq!(c.last_key_ms(), None);
        c.note_key(500);
        c.note_key(300);
        assert_eq!(c.last_key_ms(), Some(500));
        c.note_key(900);
        assert_eq!(c.last_key_ms(), Some(900));
    }

    #[test]
    fn every_reason_has_a_hud_text_in_both_catalogs() {
        for loc in ["en", "ko"] {
            let cat = dd_ui::Catalog::for_locale(loc);
            for r in ALL_REASONS.iter().copied().chain(["ready", "granted"]) {
                let key = match r {
                    "ready" => "f10-ready".to_string(),
                    "granted" => "f10-granted".to_string(),
                    r => reason_key(r),
                };
                assert!(cat.has(&key), "{loc}: {key}");
                let text = cat.tr(&dd_ui::Message::new(key.clone()).arg("slot", "profile_1"));
                assert_ne!(text, key, "{loc}: {key} untranslated");
                assert!(!text.contains("$slot"), "{loc}: {key}");
            }
        }
        // The slot is named in the ready text.
        let en = dd_ui::Catalog::for_locale("en");
        let t = en.tr(&dd_ui::Message::new("f10-ready").arg("slot", "profile_1"));
        assert!(t.contains("profile_1") && t.contains("F10"), "{t}");
        // A reason is a list of unique names.
        let mut v = ALL_REASONS.to_vec();
        v.sort_unstable();
        v.dedup();
        assert_eq!(v.len(), ALL_REASONS.len());
    }

    #[test]
    fn the_stop_file_check_fails_closed() {
        assert!(stop_file_present(None));
        let dir = std::env::temp_dir().join(format!("dd-f10-stop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let f = dir.join("STOP");
        let _ = std::fs::remove_file(&f);
        assert!(!stop_file_present(Some(&f)));
        std::fs::write(&f, b"").expect("write");
        assert!(stop_file_present(Some(&f)));
        std::fs::remove_file(&f).expect("rm");
        assert!(!stop_file_present(Some(&f)));
        // An error other than "not found" (a path through a file) is present.
        // Unix only: Windows reports the same path as "not found".
        #[cfg(unix)]
        {
            std::fs::write(dir.join("plain"), b"x").expect("write");
            assert!(stop_file_present(Some(&dir.join("plain").join("STOP"))));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
