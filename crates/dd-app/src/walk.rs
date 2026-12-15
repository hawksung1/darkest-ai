//! Dungeon walking, advisor side (design `docs/design/dungeon-walk.md`): reads
//! the map and raid saves of the watched spare slot, runs the planner
//! ([`crate::walk_plan`]), builds the HUD model with the percent badge, and
//! computes the bookkeeping the PC helper's gate re-checks
//! (`tools/pc-helpers/walk.ps1`).
//!
//! Nothing here sends input. The walk step is **closed end to end**: the
//! registry says its click targets are `verified: false` and no map-to-screen
//! transform is calibrated ([`MAP_TRANSFORM_CALIBRATED`]), so
//! [`walk_step_blockers`] can never come out empty today.
//!
//! The ranked-action box is what the player sees before any click: every
//! candidate with its whole percent (summing to 100), a short reason, or the
//! named reason when nothing can be ranked. The badge fields of the heartbeat
//! (`walk_badge_ms`, `walk_badge_pct`) come from what the renderer really
//! drew ([`WalkState::note_presented`], fed by the frame pipeline), not from
//! what the model asked for. An unverified map anchor is still never drawn,
//! but the box is, so the number is on screen and the gate can compare it.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use dd_save::folder::{ProfileSelector, SaveFolder, SaveKind};
use dd_save::views::{MapView, RaidView, WalkSnapshot};
use dd_ui::HudModel;
use dd_ui::i18n::Message;
use dd_ui::model::{Highlight, HudAction};
use dd_ui::{AnchorId, Presented, ScoreKind};

use crate::hudbox::{BoxClock, TargetBadgeClock};
use crate::walk_plan::{self, NoWalk, Objective, WalkPlan};

/// Whether the map-to-screen transform (which pixel a map icon is drawn at)
/// has been measured live. It has not: no code may flip this to `true`
/// before `docs/design/dungeon-walk.md` 6 (measurement 2) is recorded.
pub const MAP_TRANSFORM_CALIBRATED: bool = false;
/// Dungeon-screen heartbeats (2 s apart) in a row before any walk click.
pub const WALK_MIN_STREAK: u32 = 5;
/// The battle proof (`slot_live` seen true) may be at most this old.
pub const WALK_IDENTITY_WINDOW_MS: u128 = 10 * 60 * 1000;
/// Same expiry as the other trial rules (2026-12-26 00:00 KST).
pub const WALK_EXPIRES_MS: u128 = 1_798_210_800_000;
/// Advisor uptime before any walk click.
pub const WALK_MIN_UPTIME_MS: u128 = 30_000;
/// The walk badge must have been on screen this long before a click.
pub const WALK_BADGE_MIN_MS: u128 = 1_000;
/// The plan may be built from a save read at most this long ago.
pub const WALK_PLAN_MAX_AGE_MS: u128 = 5_000;
/// The save is re-read at most this often while the dungeon is on screen.
const REFRESH_EVERY: Duration = Duration::from_millis(1500);

/// Consecutive dungeon-screen readings. Same rules as the popup tracker:
/// only a fresh reading of another screen ends the streak, "none" neither
/// extends nor ends it.
#[derive(Debug, Clone, Default)]
pub struct WalkTracker {
    streak: u32,
    since_ms: Option<u128>,
}

impl WalkTracker {
    /// `screen` is the heartbeat's screen name (`Context::name()` or "none").
    pub fn update(&mut self, screen: &str, now_ms: u128) {
        match screen {
            "dungeon_explore" => {
                self.streak = self.streak.saturating_add(1);
                self.since_ms.get_or_insert(now_ms);
            }
            "none" => {}
            _ => *self = WalkTracker::default(),
        }
    }
    pub fn streak(&self) -> u32 {
        self.streak
    }
    pub fn since_ms(&self) -> Option<u128> {
        self.since_ms
    }
}

/// Reads the map and raid of a save folder (read-only). The folder is
/// opened through [`SaveFolder::open`] with the default selector, so any path
/// leading into `profile_0` is refused. Returns the snapshot and the later of
/// the two files' modification times (unix ms).
pub fn read_walk(dir: &Path) -> Result<(WalkSnapshot, Option<u128>), String> {
    let folder = SaveFolder::open(dir, &ProfileSelector::new()).map_err(|e| format!("{e:?}"))?;
    let map_doc = folder
        .load(&SaveKind::Map)
        .map_err(|e| format!("map: {e:?}"))?;
    let raid_doc = folder
        .load(&SaveKind::Raid)
        .map_err(|e| format!("raid: {e:?}"))?;
    let mtime = folder.list().ok().and_then(|list| {
        let ms = |k: SaveKind| {
            list.iter()
                .find(|f| f.kind == k)
                .and_then(|f| f.modified)
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis())
        };
        ms(SaveKind::Map).max(ms(SaveKind::Raid))
    });
    let map = MapView::new(&map_doc).map_err(|e| format!("map view: {e}"))?;
    let raid = RaidView::new(&raid_doc).map_err(|e| format!("raid view: {e}"))?;
    Ok((WalkSnapshot::new(&map, &raid), mtime))
}

/// The advisor's walking state: the last read, its plan, and the badge dwell.
#[derive(Debug)]
pub struct WalkState {
    dir: Option<PathBuf>,
    pub tracker: WalkTracker,
    last_read: Option<Instant>,
    read_at_ms: Option<u128>,
    save_mtime_ms: Option<u128>,
    plan: Option<Result<WalkPlan, NoWalk>>,
    read_error: bool,
    /// How long the walk box's number has been on presented frames.
    clock: BoxClock,
    /// How long the badge on the click target's own anchor has been
    /// presented (D-070). The corner box does not feed it.
    target_badge: TargetBadgeClock,
    /// When `slot_live` (a battle played in the watched slot) last held.
    last_slot_live_ms: Option<u128>,
    /// The overlay currently shows the walk model.
    pub view: bool,
}

impl WalkState {
    /// `dir` is the watched slot folder (`--save-dir`); `None` disables
    /// walking (no plan).
    pub fn new(dir: Option<PathBuf>) -> WalkState {
        WalkState {
            dir,
            tracker: WalkTracker::default(),
            last_read: None,
            read_at_ms: None,
            save_mtime_ms: None,
            plan: None,
            read_error: false,
            clock: BoxClock::default(),
            target_badge: TargetBadgeClock::default(),
            last_slot_live_ms: None,
            view: false,
        }
    }

    pub fn note_slot_live(&mut self, now_ms: u128) {
        self.last_slot_live_ms = Some(now_ms);
    }

    pub fn last_slot_live_ms(&self) -> Option<u128> {
        self.last_slot_live_ms
    }

    /// Re-reads the saves (at most every 1.5 s) and re-plans. Call only
    /// while the dungeon screen is showing. Returns true when the plan
    /// changed.
    pub fn refresh(&mut self, now_ms: u128) -> bool {
        if self.last_read.is_some_and(|t| t.elapsed() < REFRESH_EVERY) {
            return false;
        }
        self.last_read = Some(Instant::now());
        let Some(dir) = &self.dir else {
            return false;
        };
        let new = match read_walk(dir) {
            Ok((snap, mtime)) => {
                self.read_error = false;
                self.save_mtime_ms = mtime;
                self.read_at_ms = Some(now_ms);
                Some(walk_plan::plan(&snap))
            }
            // Caught mid-write or no dungeon files: no plan, never a stale one.
            Err(_) => {
                self.read_error = true;
                self.read_at_ms = None;
                None
            }
        };
        let changed = new != self.plan;
        self.plan = new;
        changed
    }

    /// Tests only (`test-support`, never in a release build): installs the
    /// plan a save read would have produced, so a test can drive the real
    /// frame pipeline without a dungeon save. The read throttle is armed so
    /// the next dungeon frame does not re-read the disk.
    #[cfg(feature = "test-support")]
    pub fn install_plan(&mut self, plan: Result<WalkPlan, NoWalk>, now_ms: u128) {
        self.plan = Some(plan);
        self.read_error = false;
        self.read_at_ms = Some(now_ms);
        self.last_read = Some(Instant::now());
    }

    /// How long the corner box has been presented (informational).
    pub fn box_ms(&self) -> Option<u128> {
        self.clock.ms()
    }

    /// Tests only: pretend both clocks have been running for `ms`.
    #[cfg(feature = "test-support")]
    pub fn backdate_clocks(&mut self, ms: u64) {
        self.clock.backdate(ms);
        self.target_badge.backdate(ms);
    }

    /// Forget the plan (the dungeon screen is gone).
    pub fn clear(&mut self) {
        self.plan = None;
        self.view = false;
        self.clock.on_hidden();
        self.target_badge.on_hidden();
    }

    pub fn plan(&self) -> Option<&Result<WalkPlan, NoWalk>> {
        self.plan.as_ref()
    }

    /// Age of the save read the plan comes from.
    pub fn plan_age_ms(&self, now_ms: u128) -> Option<u128> {
        self.read_at_ms.map(|t| now_ms.saturating_sub(t))
    }

    pub fn save_mtime_ms(&self) -> Option<u128> {
        self.save_mtime_ms
    }

    /// How long the badge on the click target's anchor has been presented
    /// (`None`: not presented; the corner box never counts).
    pub fn badge_ms(&self) -> Option<u128> {
        self.target_badge.ms()
    }

    /// The whole percent the renderer drew on that badge.
    pub fn badge_pct(&self) -> Option<u32> {
        self.target_badge.pct()
    }

    /// The anchor the click on the best candidate would use: the badge of
    /// the plan's rank-1 row sits on `WalkMapTarget(1)`.
    fn target_anchor(&self) -> Option<AnchorId> {
        self.plan
            .as_ref()
            .and_then(|p| p.as_ref().ok())
            .filter(|p| !p.candidates.is_empty())
            .map(|_| AnchorId::WalkMapTarget(1))
    }

    /// The dungeon screen is showing: refresh the plan. [`WalkFrame::Show`]
    /// carries the HUD model and the log line when the plan changed (or the
    /// walk view was not showing yet). With no plan (no readable map, no
    /// save folder: never show a stale plan) the model is the named n/a
    /// reason, not nothing.
    pub fn on_dungeon_frame(&mut self, now_ms: u128) -> WalkFrame {
        let changed = self.refresh(now_ms);
        if !changed && self.view {
            return WalkFrame::Unchanged;
        }
        self.view = true;
        match self.plan.as_ref() {
            Some(plan) => {
                WalkFrame::Show(Box::new((walk_model(plan), walk_log_line(now_ms, plan))))
            }
            None => WalkFrame::Show(Box::new((
                walk_unavailable_model(),
                format!("{{\"kind\":\"walk\",\"unix_ms\":{now_ms},\"none\":\"save_unreadable\"}}"),
            ))),
        }
    }

    /// The frame pipeline reports what it presented, or `None` when the walk
    /// view is not what the frame shows (hidden overlay, render failure,
    /// another view). Only this feeds the clocks: the box clock from the
    /// corner box, the target-badge clock (the one the gate uses) from the
    /// badge drawn on the click target's anchor.
    pub fn note_presented(&mut self, p: Option<&Presented>) {
        match p {
            Some(p) if self.view => {
                self.clock.on_presented(p);
                let anchor = self.target_anchor();
                self.target_badge.on_presented(p, anchor);
            }
            _ => {
                self.clock.on_hidden();
                self.target_badge.on_hidden();
            }
        }
    }

    /// The heartbeat fields for this moment (see [`heartbeat_fields`]).
    pub fn heartbeat_json(&self, c: &WalkCtx) -> String {
        let best = self
            .plan
            .as_ref()
            .and_then(|p| p.as_ref().ok())
            .and_then(|p| p.candidates.first());
        // The click target of the best candidate (rank 1): the registry entry
        // of its own anchor, never just the first entry of the table.
        let reg = dd_ui::clickables::walk_targets();
        let target = best.and_then(|_| {
            let id = self.target_anchor()?;
            reg.iter().find(|k| k.id == id)
        });
        let plan_pct = self
            .plan
            .as_ref()
            .and_then(|p| p.as_ref().ok())
            .and_then(|p| whole_percents(p).first().map(|v| u32::from(*v)));
        let badge_ms = self.badge_ms().filter(|_| !c.act_live);
        let mut blockers = walk_step_blockers(&WalkGate {
            now_ms: c.now_ms,
            uptime_ms: c.uptime_ms,
            profile: c.profile,
            screen_is_dungeon: c.screen_is_dungeon,
            plan_available: best.is_some(),
            plan_age_ms: self.plan_age_ms(c.now_ms),
            target_verified: target.is_some_and(|k| k.verified),
            map_transform_calibrated: MAP_TRANSFORM_CALIBRATED,
            streak: self.tracker.streak(),
            last_slot_live_ms: self.last_slot_live_ms,
            slot_root_detected: c.slot_root_detected,
            other_slots_quiet: c.other_slots_quiet,
            best_area: best.map(|b| b.name.clone()),
            badge_area: self
                .target_badge
                .area()
                .map(str::to_owned)
                .filter(|_| self.view && c.screen_is_dungeon),
            badge_shown_ms: badge_ms.filter(|_| self.view && c.screen_is_dungeon),
            plan_pct,
            // The number the renderer drew on the click target's badge
            // (never the plan's own number copied over, never the corner
            // box's): another number than the plan, or none, is a mismatch.
            badge_pct: self
                .badge_pct()
                .filter(|_| self.view && c.screen_is_dungeon && !c.act_live),
        });
        if c.act_live {
            blockers.push("act_live");
        }
        heartbeat_fields(
            &blockers,
            self,
            // Published plan facts a helper could read as a target: null
            // under act_live (the blockers above were computed with them).
            target
                .filter(|_| !c.act_live)
                .map(|k| (k.name, k.cx as i32, k.cy as i32, k.verified)),
            if self.view && c.screen_is_dungeon && !c.act_live {
                DrawnBox {
                    ms: badge_ms,
                    pct: self.badge_pct(),
                    sum: self.clock.sum(),
                    area: self.target_badge.area().map(str::to_owned),
                }
            } else {
                DrawnBox::default()
            },
            plan_pct.filter(|_| !c.act_live),
            best.filter(|_| !c.act_live).map(|b| b.name.as_str()),
        )
    }
}

/// What the dungeon screen should do to the HUD.
#[derive(Debug)]
pub enum WalkFrame {
    /// Nothing new.
    Unchanged,
    /// Show this model and write this log line.
    Show(Box<(HudModel, String)>),
}

/// What the heartbeat knows besides the walk state.
#[derive(Debug, Clone, Copy)]
pub struct WalkCtx {
    pub now_ms: u128,
    pub uptime_ms: u128,
    pub profile: Option<u8>,
    pub screen_is_dungeon: bool,
    pub slot_root_detected: bool,
    pub other_slots_quiet: bool,
    /// The advisor's own Actuator is live (`--act`, review A-a of PR #86):
    /// it is the only clicker, so the walk gate is closed with the blocker
    /// `act_live` and the drawn-badge fields a helper could read are null.
    pub act_live: bool,
}

/// The advice-log record of a walk decision (D-070: a click needs a logged
/// advice value): the candidates with their percents, or why there is none.
pub fn walk_log_line(now_ms: u128, plan: &Result<WalkPlan, NoWalk>) -> String {
    match plan {
        Ok(p) => {
            let pcts = whole_percents(p);
            format!(
                "{{\"kind\":\"walk\",\"unix_ms\":{now_ms},\"objective\":\"{:?}\",\"target\":\"{}\",\"unmodeled\":{},\"candidates\":[{}]}}",
                p.objective,
                json_id(&p.target_name),
                p.objective_unmodeled,
                p.candidates
                    .iter()
                    .enumerate()
                    .map(|(i, c)| format!(
                        "{{\"area\":\"{}\",\"cost\":{},\"pct\":{}}}",
                        json_id(&c.name),
                        c.cost,
                        pcts[i]
                    ))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        }
        Err(e) => format!(
            "{{\"kind\":\"walk\",\"unix_ms\":{now_ms},\"none\":\"{}\"}}",
            e.name()
        ),
    }
}

/// A game identifier for a JSON string: anything but letters, digits and
/// underscore is dropped (area keys such as `rooB` never contain others).
fn json_id(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect()
}

/// Whole percents of the candidates of a plan, largest remainder, so the
/// integers sum to exactly 100 (a three-way tie shows 34/33/33). This is the
/// number on the rows and the badges, in the log and in the heartbeat.
pub fn whole_percents(plan: &WalkPlan) -> Vec<u8> {
    let raw: Vec<f32> = plan
        .candidates
        .iter()
        .map(|c| c.prob.clamp(0.0, 1.0) * 100.0)
        .collect();
    let mut out: Vec<u8> = raw.iter().map(|v| *v as u8).collect();
    let mut left = 100u32.saturating_sub(out.iter().map(|v| u32::from(*v)).sum());
    let mut order: Vec<usize> = (0..raw.len()).collect();
    order.sort_by(|&i, &j| {
        let fi = raw[i] - raw[i].floor();
        let fj = raw[j] - raw[j].floor();
        fj.total_cmp(&fi).then(i.cmp(&j))
    });
    for i in order {
        if left == 0 {
            break;
        }
        if raw[i] > 0.0 {
            out[i] += 1;
            left -= 1;
        }
    }
    out
}

/// The short reason of a walk candidate (catalog message).
fn walk_reason(p: &WalkPlan, c: &crate::walk_plan::WalkCandidate) -> Message {
    let key = match (p.objective, c.prob > 0.0) {
        (Objective::ReachFinalRoom, true) => "walk-reason-final-room",
        (Objective::ExploreFrontier, true) => "walk-reason-nearest",
        (_, false) => "walk-reason-longer",
    };
    Message::new(key).arg("cost", c.cost)
}

/// The catalog key naming why a walk plan does not exist.
fn no_walk_key(e: NoWalk) -> &'static str {
    match e {
        NoWalk::InBattle => "walk-na-in-battle",
        NoWalk::PositionUnknown => "walk-na-position-unknown",
        NoWalk::MapUnreadable => "walk-na-map-unreadable",
        NoWalk::NothingToDo => "walk-na-nothing-to-do",
        NoWalk::Unreachable => "walk-na-unreachable",
    }
}

/// The HUD while the dungeon map is on screen: the ranked walk candidates as
/// rows (target name, whole percent, short reason; walking is reversible, so
/// no confirm marker), the best (up to) three as badges on the walk-target
/// anchors, and a note saying the rule is not a simulation. The number means
/// the same as everywhere (`docs/design/hud-scoring.md` 1): the probability
/// that this is the click to make now, summing to 100 % over the candidates.
/// With no plan there are no rows: the box names the reason and shows "n/a".
pub fn walk_model(plan: &Result<WalkPlan, NoWalk>) -> HudModel {
    let mut m = HudModel::empty();
    m.score_kind = ScoreKind::BestPress;
    m.row_detail = true;
    match plan {
        Ok(p) => {
            let pcts = whole_percents(p);
            m.actions = p
                .candidates
                .iter()
                .enumerate()
                .map(|(i, c)| HudAction {
                    label: Message::new("walk-to").arg("area", &c.name),
                    prob: Some(c.prob),
                    reason: Some(walk_reason(p, c)),
                    highlights: Vec::new(),
                    pct: Some(pcts[i]),
                    confirm: false,
                })
                .collect();
            m.badges = Some(
                p.candidates
                    .iter()
                    .take(3)
                    .enumerate()
                    .map(|(i, c)| Highlight {
                        anchor: AnchorId::WalkMapTarget(i as u8 + 1),
                        rank: i as u8 + 1,
                        prob: Some(c.prob),
                        pct: Some(pcts[i]),
                        badge: true,
                    })
                    .collect(),
            );
            m.notes.push("walk-note-rule".into());
            if p.objective_unmodeled {
                m.notes.push("walk-note-unmodeled".into());
            }
        }
        Err(e) => {
            m.badges = Some(Vec::new());
            m.na_reason = Some(no_walk_key(*e).into());
        }
    }
    m
}

/// The dungeon box when the saves cannot be read (no save folder, or the
/// files were caught mid-write): never a stale plan, the named reason.
pub fn walk_unavailable_model() -> HudModel {
    let mut m = HudModel::empty();
    m.score_kind = ScoreKind::BestPress;
    m.row_detail = true;
    m.badges = Some(Vec::new());
    m.na_reason = Some("walk-na-no-save".into());
    m
}

/// Inputs of the walk-step gate (all computed by the advisor; the PC helper
/// re-checks the heartbeat fields built from them).
#[derive(Debug)]
pub struct WalkGate {
    pub now_ms: u128,
    pub uptime_ms: u128,
    pub profile: Option<u8>,
    pub screen_is_dungeon: bool,
    /// The plan has a best candidate.
    pub plan_available: bool,
    /// Age of the save read behind the plan.
    pub plan_age_ms: Option<u128>,
    /// The registry's verified flag for the walk target of the best candidate
    /// (`false` when the plan has none).
    pub target_verified: bool,
    /// [`MAP_TRANSFORM_CALIBRATED`].
    pub map_transform_calibrated: bool,
    pub streak: u32,
    pub last_slot_live_ms: Option<u128>,
    pub slot_root_detected: bool,
    pub other_slots_quiet: bool,
    /// The best candidate's area key, and the area key of the top row of the
    /// frame that carried the click target's badge (must be the same).
    pub best_area: Option<String>,
    pub badge_area: Option<String>,
    /// How long the badge on the click target's own anchor
    /// (`WalkMapTarget(1)` for the best candidate) has been presented
    /// (`None`: not presented). The corner box does not count (D-070).
    pub badge_shown_ms: Option<u128>,
    /// Percent of the best candidate in the plan, and the percent on the
    /// badge that was drawn (D-070: the number must be the logged advice).
    pub plan_pct: Option<u32>,
    pub badge_pct: Option<u32>,
}

/// Every failed condition by name (empty = open). Reporting only; the helper
/// re-checks the heartbeat.
pub fn walk_step_blockers(g: &WalkGate) -> Vec<&'static str> {
    let mut out = Vec::new();
    let mut need = |ok: bool, name: &'static str| {
        if !ok {
            out.push(name);
        }
    };
    need(g.now_ms < WALK_EXPIRES_MS, "expired");
    need(g.profile == Some(1), "not_profile_1");
    need(g.uptime_ms >= WALK_MIN_UPTIME_MS, "uptime");
    need(g.screen_is_dungeon, "not_dungeon_screen");
    need(g.plan_available, "no_plan");
    need(
        g.plan_age_ms.is_some_and(|a| a <= WALK_PLAN_MAX_AGE_MS),
        "plan_stale",
    );
    need(g.target_verified, "target_unverified");
    need(g.map_transform_calibrated, "map_transform_uncalibrated");
    need(g.streak >= WALK_MIN_STREAK, "walk_streak");
    need(
        g.last_slot_live_ms
            .is_some_and(|t| t <= g.now_ms && g.now_ms - t <= WALK_IDENTITY_WINDOW_MS),
        "no_recent_battle_proof",
    );
    need(g.slot_root_detected, "save_folder_not_detected");
    need(g.other_slots_quiet, "other_slots_not_quiet");
    // D-070: the number must be on the click target's own anchor, drawn by
    // the renderer, before the click. A number in the corner box is not it.
    need(g.badge_shown_ms.is_some(), "target_badge_not_presented");
    need(
        g.badge_shown_ms.is_some_and(|m| m >= WALK_BADGE_MIN_MS),
        "badge_not_shown",
    );
    need(
        g.plan_pct.is_some()
            && g.plan_pct == g.badge_pct
            && g.best_area.is_some()
            && g.best_area == g.badge_area,
        "badge_number_mismatch",
    );
    out
}

/// What the renderer really drew of the walk box (all `None`: nothing).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DrawnBox {
    /// How long the badge on the click target's anchor has been presented.
    pub ms: Option<u128>,
    /// The whole percent drawn on that badge.
    pub pct: Option<u32>,
    /// Sum of every percent drawn in the corner box (informational).
    pub sum: Option<u32>,
    /// The walk area named by the top row of the frame that carried the
    /// badge (must equal `walk_best`).
    pub area: Option<String>,
}

/// The heartbeat fields (appended to the heartbeat line, leading comma).
/// `target` is the registry entry of the best candidate's walk target:
/// `(name, centre x, centre y, verified)`. The helper takes no click point
/// from here: its own table is empty until measured.
pub fn heartbeat_fields(
    blockers: &[&str],
    state: &WalkState,
    target: Option<(&str, i32, i32, bool)>,
    drawn: DrawnBox,
    plan_pct: Option<u32>,
    best_area: Option<&str>,
) -> String {
    let DrawnBox {
        ms: badge_ms,
        pct: badge_pct,
        sum: box_sum,
        area: badge_area,
    } = drawn;
    let opt = |v: Option<u128>| v.map_or("null".to_owned(), |v| v.to_string());
    // Area keys (`rooB`) are game identifiers; quote only plain ones.
    let area_json = best_area
        .filter(|a| a.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .map_or("null".to_owned(), |a| format!("\"{a}\""));
    format!(
        ",\"walk_step_ok\":{},\"walk_blockers\":[{}],\"walk_streak\":{},\"walk_since_ms\":{},\"walk_badge_ms\":{},\"walk_plan_pct\":{},\"walk_badge_pct\":{},\"walk_badge_area\":{},\"walk_box_sum\":{},\"walk_best\":{},\"walk_save_mtime_ms\":{},\"walk_target\":{}",
        blockers.is_empty(),
        blockers
            .iter()
            .map(|b| format!("\"{b}\""))
            .collect::<Vec<_>>()
            .join(","),
        state.tracker.streak(),
        opt(state.tracker.since_ms()),
        opt(badge_ms),
        plan_pct.map_or("null".to_owned(), |v| v.to_string()),
        badge_pct.map_or("null".to_owned(), |v| v.to_string()),
        badge_area
            .as_deref()
            .filter(|a| a.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
            .map_or("null".to_owned(), |a| format!("\"{a}\"")),
        box_sum.map_or("null".to_owned(), |v| v.to_string()),
        area_json,
        opt(state.save_mtime_ms()),
        target.map_or("null".to_owned(), |(n, x, y, v)| format!(
            "{{\"name\":\"{n}\",\"x\":{x},\"y\":{y},\"verified\":{v},\"area\":{area_json}}}"
        )),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::walk_plan::{Objective, WalkCandidate};

    fn plan(cands: &[(&str, f32)]) -> WalkPlan {
        WalkPlan {
            objective: Objective::ExploreFrontier,
            target: 9,
            target_name: "rooT".into(),
            candidates: cands
                .iter()
                .enumerate()
                .map(|(i, (n, p))| WalkCandidate {
                    area: i as i32,
                    name: (*n).into(),
                    cost: 6,
                    prob: *p,
                })
                .collect(),
            objective_unmodeled: false,
        }
    }

    fn open() -> WalkGate {
        WalkGate {
            now_ms: 1_000_000_000_000,
            uptime_ms: 60_000,
            profile: Some(1),
            screen_is_dungeon: true,
            plan_available: true,
            plan_age_ms: Some(1_000),
            target_verified: true,
            map_transform_calibrated: true,
            streak: 5,
            last_slot_live_ms: Some(1_000_000_000_000 - 60_000),
            slot_root_detected: true,
            other_slots_quiet: true,
            best_area: Some("coBF".into()),
            badge_area: Some("coBF".into()),
            badge_shown_ms: Some(1_000),
            plan_pct: Some(100),
            badge_pct: Some(100),
        }
    }

    #[test]
    fn the_gate_needs_every_condition() {
        assert!(walk_step_blockers(&open()).is_empty());
        type Mutation = (&'static str, Box<dyn Fn(&mut WalkGate)>);
        let cases: Vec<Mutation> = vec![
            (
                "expired",
                Box::new(|g| {
                    g.now_ms = WALK_EXPIRES_MS;
                    g.last_slot_live_ms = Some(g.now_ms - 1);
                }),
            ),
            ("not_profile_1", Box::new(|g| g.profile = Some(0))),
            ("not_profile_1", Box::new(|g| g.profile = None)),
            ("uptime", Box::new(|g| g.uptime_ms = 29_999)),
            (
                "not_dungeon_screen",
                Box::new(|g| g.screen_is_dungeon = false),
            ),
            ("no_plan", Box::new(|g| g.plan_available = false)),
            ("plan_stale", Box::new(|g| g.plan_age_ms = Some(5_001))),
            ("plan_stale", Box::new(|g| g.plan_age_ms = None)),
            ("target_unverified", Box::new(|g| g.target_verified = false)),
            (
                "map_transform_uncalibrated",
                Box::new(|g| g.map_transform_calibrated = false),
            ),
            ("walk_streak", Box::new(|g| g.streak = 4)),
            (
                "no_recent_battle_proof",
                Box::new(|g| g.last_slot_live_ms = None),
            ),
            (
                "no_recent_battle_proof",
                Box::new(|g| g.last_slot_live_ms = Some(g.now_ms - WALK_IDENTITY_WINDOW_MS - 1)),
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
            ("badge_not_shown", Box::new(|g| g.badge_shown_ms = None)),
            (
                "target_badge_not_presented",
                Box::new(|g| g.badge_shown_ms = None),
            ),
            (
                "badge_number_mismatch",
                Box::new(|g| g.badge_area = Some("rooB".into())),
            ),
            ("badge_number_mismatch", Box::new(|g| g.badge_area = None)),
            ("badge_number_mismatch", Box::new(|g| g.best_area = None)),
            (
                "badge_not_shown",
                Box::new(|g| g.badge_shown_ms = Some(999)),
            ),
            (
                "badge_number_mismatch",
                Box::new(|g| g.badge_pct = Some(99)),
            ),
            ("badge_number_mismatch", Box::new(|g| g.badge_pct = None)),
            ("badge_number_mismatch", Box::new(|g| g.plan_pct = None)),
        ];
        for (want, f) in cases {
            let mut g = open();
            f(&mut g);
            let got = walk_step_blockers(&g);
            assert!(got.contains(&want), "{want}: {got:?}");
            // A mutation that sets both numbers to None names the mismatch
            // once; every other mutation names only its own condition.
            assert!(got.len() <= 2, "{want}: {got:?}");
        }
    }

    #[test]
    fn closed_end_to_end_with_the_real_registry_and_constant() {
        // Everything else open; the registry flag and the calibration
        // constant alone keep the step closed.
        let targets = dd_ui::clickables::walk_targets();
        assert_eq!(targets.len(), 3);
        let mut g = open();
        g.target_verified = targets[0].verified;
        g.map_transform_calibrated = MAP_TRANSFORM_CALIBRATED;
        assert_eq!(
            walk_step_blockers(&g),
            vec!["target_unverified", "map_transform_uncalibrated"]
        );
        // And the walk anchors are never in a drawable (verified) set.
        let set = dd_ui::AnchorSet::dd1_16x9();
        for k in &targets {
            assert!(!set.is_verified(k.id), "{:?}", k.id);
        }
    }

    #[test]
    fn tracker_counts_dungeon_readings_and_ends_only_on_a_positive_other_screen() {
        let mut t = WalkTracker::default();
        t.update("dungeon_explore", 100);
        t.update("none", 200);
        t.update("dungeon_explore", 300);
        assert_eq!((t.streak(), t.since_ms()), (2, Some(100)));
        t.update("combat", 400);
        assert_eq!((t.streak(), t.since_ms()), (0, None));
        t.update("dungeon_explore", 500);
        assert_eq!(t.since_ms(), Some(500));
        t.update("popup", 600);
        assert_eq!(t.streak(), 0);
    }

    #[test]
    fn the_model_has_rows_and_at_most_three_badges_that_match_the_rows() {
        let p = plan(&[("coA", 0.5), ("coB", 0.5), ("coC", 0.0), ("coD", 0.0)]);
        let m = walk_model(&Ok(p));
        assert_eq!(m.actions.len(), 4);
        let badges = m.badges.as_ref().unwrap();
        assert_eq!(badges.len(), 3);
        for (i, b) in badges.iter().enumerate() {
            assert_eq!(b.anchor, AnchorId::WalkMapTarget(i as u8 + 1));
            assert_eq!(b.prob, m.actions[i].prob);
            assert!(b.badge);
        }
        assert_eq!(m.score_kind, ScoreKind::BestPress);
        assert_eq!(badges[0].pct, m.actions[0].pct);
        assert!(m.notes.iter().any(|n| n.key == "walk-note-rule"));
        let sum: f32 = m.actions.iter().filter_map(|a| a.prob).sum();
        assert!((sum - 1.0).abs() < 1e-6);
    }

    #[test]
    fn no_plan_means_no_rows_no_badge_and_a_named_reason() {
        for e in [
            NoWalk::NothingToDo,
            NoWalk::InBattle,
            NoWalk::Unreachable,
            NoWalk::PositionUnknown,
            NoWalk::MapUnreadable,
        ] {
            let m = walk_model(&Err(e));
            assert!(m.actions.is_empty());
            assert_eq!(m.badges, Some(Vec::new()));
            let why = m.na_reason.as_ref().expect("a named reason");
            assert!(why.key.starts_with("walk-na-"), "{why:?}");
            assert!(m.row_detail);
        }
        let m = walk_unavailable_model();
        assert_eq!(m.na_reason.as_ref().unwrap().key, "walk-na-no-save");
    }

    #[test]
    fn every_row_has_a_name_a_percent_a_reason_and_the_percents_sum_to_100() {
        for n in 2..=4usize {
            let cands: Vec<(&str, f32)> = ["coA", "coB", "coC", "coD"]
                .iter()
                .take(n)
                .map(|c| (*c, 1.0 / n as f32))
                .collect();
            let m = walk_model(&Ok(plan(&cands)));
            assert_eq!(m.actions.len(), n);
            let sum: u32 = m.actions.iter().map(|a| u32::from(a.pct.unwrap())).sum();
            assert_eq!(sum, 100, "{n} candidates");
            for a in &m.actions {
                assert!(a.reason.is_some() && !a.confirm);
                assert_eq!(a.label.key, "walk-to");
            }
        }
    }

    #[test]
    fn the_badge_percent_is_a_whole_percent() {
        let sum = |c: &[(&str, f32)]| {
            whole_percents(&plan(c))
                .iter()
                .map(|v| u32::from(*v))
                .sum::<u32>()
        };
        assert_eq!(whole_percents(&plan(&[("a", 1.0)])), vec![100]);
        assert_eq!(
            whole_percents(&plan(&[("a", 0.5), ("b", 0.5), ("c", 0.0)])),
            vec![50, 50, 0]
        );
        let third = [("a", 1.0 / 3.0), ("b", 1.0 / 3.0), ("c", 1.0 / 3.0)];
        assert_eq!(whole_percents(&plan(&third)), vec![34, 33, 33]);
        assert_eq!(sum(&third), 100);
    }

    #[test]
    fn heartbeat_fields_are_valid_json_and_say_closed() {
        let state = WalkState::new(None);
        let blockers = ["target_unverified", "map_transform_uncalibrated"];
        let f = heartbeat_fields(
            &blockers,
            &state,
            Some(("walk_target_1", 868, 600, false)),
            DrawnBox {
                ms: None,
                pct: Some(100),
                sum: Some(100),
                area: Some("coBF".into()),
            },
            Some(100),
            Some("coBF"),
        );
        let v: serde_json::Value = serde_json::from_str(&format!("{{\"x\":0{f}}}")).unwrap();
        assert_eq!(v["walk_step_ok"], false);
        assert_eq!(v["walk_blockers"][1], "map_transform_uncalibrated");
        assert_eq!(v["walk_target"]["verified"], false);
        assert_eq!(v["walk_best"], "coBF");
        assert!(v["walk_badge_ms"].is_null());
        assert_eq!(v["walk_badge_pct"], 100);
        assert_eq!(v["walk_badge_area"], "coBF");
        assert_eq!(v["walk_target"]["area"], "coBF");
        assert_eq!(v["walk_box_sum"], 100);
        // An area key with quotes or spaces is not copied into the line.
        let f = heartbeat_fields(
            &blockers,
            &state,
            None,
            DrawnBox::default(),
            None,
            Some("a\"b"),
        );
        let v: serde_json::Value = serde_json::from_str(&format!("{{\"x\":0{f}}}")).unwrap();
        assert!(v["walk_best"].is_null());
        assert!(v["walk_target"].is_null());
    }

    #[test]
    fn log_line_is_valid_json_with_the_percents_of_the_badge() {
        let p = plan(&[("coA", 0.5), ("coB", 0.5)]);
        let v: serde_json::Value = serde_json::from_str(&walk_log_line(5, &Ok(p))).unwrap();
        assert_eq!(v["kind"], "walk");
        assert_eq!(v["candidates"][0]["pct"], 50);
        assert_eq!(v["candidates"][1]["area"], "coB");
        let v: serde_json::Value =
            serde_json::from_str(&walk_log_line(5, &Err(NoWalk::InBattle))).unwrap();
        assert_eq!(v["none"], "in_battle");
    }

    #[test]
    fn the_heartbeat_of_a_live_looking_state_is_still_closed() {
        let mut s = WalkState::new(None);
        s.plan = Some(Ok(plan(&[("coBF", 1.0)])));
        s.read_at_ms = Some(1_000_000_000_000 - 500);
        s.view = true;
        s.note_slot_live(1_000_000_000_000 - 1_000);
        for _ in 0..6 {
            s.tracker.update("dungeon_explore", 1);
        }
        let f = s.heartbeat_json(&WalkCtx {
            now_ms: 1_000_000_000_000,
            uptime_ms: 120_000,
            profile: Some(1),
            screen_is_dungeon: true,
            slot_root_detected: true,
            other_slots_quiet: true,
            act_live: false,
        });
        let v: serde_json::Value = serde_json::from_str(&format!("{{\"x\":0{f}}}")).unwrap();
        assert_eq!(v["walk_step_ok"], false);
        let b: Vec<&str> = v["walk_blockers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_str().unwrap())
            .collect();
        // Nothing was presented, so the badge clock is empty too.
        assert!(b.contains(&"target_unverified"), "{b:?}");
        assert!(b.contains(&"map_transform_uncalibrated"), "{b:?}");
        assert!(b.contains(&"badge_not_shown"), "{b:?}");
        assert!(b.contains(&"target_badge_not_presented"), "{b:?}");
        assert!(v["walk_badge_ms"].is_null() && v["walk_badge_pct"].is_null());
        assert_eq!(v["walk_plan_pct"], 100);
        assert_eq!(v["walk_target"]["verified"], false);
        // The target follows the best candidate's own anchor and area.
        assert_eq!(v["walk_target"]["name"], "walk_target_1");
        assert_eq!(v["walk_target"]["area"], "coBF");
    }

    /// A `Presented` as the renderer would report it: a corner box with the
    /// given rows and, optionally, badges on clickables.
    fn presented(rows: &[(&str, u8)], badges: &[(AnchorId, u8)]) -> Presented {
        Presented {
            badge_anchors: badges.iter().map(|b| b.0).collect(),
            badges: badges
                .iter()
                .map(|(a, p)| dd_ui::layout::DrawnBadge {
                    anchor: *a,
                    pct: Some(*p),
                })
                .collect(),
            rows: rows
                .iter()
                .enumerate()
                .map(|(i, (area, pct))| dd_ui::layout::DrawnRow {
                    rank: i as u8 + 1,
                    label: format!("Walk to {area}"),
                    label_key: "walk-to".into(),
                    label_args: vec![("area".into(), (*area).into())],
                    pct: Some(*pct),
                    confirm: false,
                    reason: None,
                })
                .collect(),
            other_pct: 0,
            na_reason: None,
            note_keys: Vec::new(),
        }
    }

    fn live_state() -> WalkState {
        let mut s = WalkState::new(None);
        s.plan = Some(Ok(plan(&[("corE", 0.5), ("rooB", 0.5)])));
        s.read_at_ms = Some(1_000_000_000_000 - 500);
        s.view = true;
        s
    }

    fn beat_of(s: &WalkState, screen_is_dungeon: bool) -> serde_json::Value {
        let f = s.heartbeat_json(&WalkCtx {
            now_ms: 1_000_000_000_000,
            uptime_ms: 120_000,
            profile: Some(1),
            screen_is_dungeon,
            slot_root_detected: true,
            other_slots_quiet: true,
            act_live: false,
        });
        serde_json::from_str(&format!("{{\"x\":0{f}}}")).unwrap()
    }

    /// D-070: a number in the corner box is not the badge of a click. With
    /// no badge on the target's anchor the box alone leaves the badge fields
    /// empty and the gate reports it.
    #[test]
    fn the_corner_box_alone_never_counts_as_the_walk_badge() {
        let mut s = live_state();
        s.note_presented(Some(&presented(&[("corE", 50), ("rooB", 50)], &[])));
        s.backdate_clocks(5_000);
        s.note_presented(Some(&presented(&[("corE", 50), ("rooB", 50)], &[])));
        assert!(s.box_ms().unwrap() >= 5_000, "the box itself is timed");
        assert_eq!((s.badge_ms(), s.badge_pct()), (None, None));
        let v = beat_of(&s, true);
        assert!(v["walk_badge_ms"].is_null() && v["walk_badge_pct"].is_null());
        assert_eq!(v["walk_box_sum"], 100);
        let b = v["walk_blockers"].to_string();
        assert!(b.contains("target_badge_not_presented"), "{b}");
        assert!(b.contains("badge_not_shown"), "{b}");
        // A badge on another walk rank, or on the map panel, is not it either.
        for a in [AnchorId::WalkMapTarget(2), AnchorId::MapPanel] {
            s.note_presented(Some(&presented(&[("corE", 50)], &[(a, 50)])));
            assert_eq!(s.badge_ms(), None, "{a:?}");
        }
    }

    /// Review A-a of PR #86: while the advisor's own Actuator is live the
    /// walk gate is closed with the blocker `act_live` and the drawn-badge
    /// fields are null, whatever the presented frame showed.
    #[test]
    fn a_live_actuator_closes_the_walk_gate_and_its_badge_fields() {
        let mut s = live_state();
        let p = presented(
            &[("corE", 50), ("rooB", 50)],
            &[(AnchorId::WalkMapTarget(1), 50)],
        );
        s.note_presented(Some(&p));
        s.backdate_clocks(2_000);
        s.note_presented(Some(&p));
        let ctx = |act_live| WalkCtx {
            now_ms: 1_000_000_000_000,
            uptime_ms: 120_000,
            profile: Some(1),
            screen_is_dungeon: true,
            slot_root_detected: true,
            other_slots_quiet: true,
            act_live,
        };
        let json = |c: WalkCtx| -> serde_json::Value {
            serde_json::from_str(&format!("{{\"x\":0{}}}", s.heartbeat_json(&c))).unwrap()
        };
        let off = json(ctx(false));
        assert_eq!(
            off["walk_badge_pct"], 50,
            "the control case shows the badge"
        );
        assert!(off["walk_badge_ms"].as_u64().unwrap() >= 2_000);
        // the control case publishes the plan (best area, number, target)
        for k in ["walk_best", "walk_plan_pct", "walk_target"] {
            assert!(!off[k].is_null(), "{k} missing in the control: {off}");
        }
        let on = json(ctx(true));
        // review A6: the published plan facts are null under act_live
        for k in ["walk_best", "walk_plan_pct", "walk_target"] {
            assert!(on[k].is_null(), "{k} published under act_live: {on}");
        }
        assert_eq!(on["walk_step_ok"], false);
        assert!(on["walk_blockers"].to_string().contains("act_live"), "{on}");
        for k in [
            "walk_badge_ms",
            "walk_badge_pct",
            "walk_badge_area",
            "walk_box_sum",
        ] {
            assert!(on[k].is_null(), "{k} open under act_live: {on}");
        }
    }

    #[test]
    fn a_presented_target_badge_with_the_plans_number_and_area_clears_only_its_own_blockers() {
        let mut s = live_state();
        let p = presented(
            &[("corE", 50), ("rooB", 50)],
            &[(AnchorId::WalkMapTarget(1), 50)],
        );
        s.note_presented(Some(&p));
        s.backdate_clocks(2_000);
        s.note_presented(Some(&p));
        let v = beat_of(&s, true);
        assert_eq!(v["walk_badge_pct"], 50);
        assert_eq!(v["walk_badge_area"], "corE");
        assert_eq!(v["walk_best"], "corE");
        assert!(v["walk_badge_ms"].as_u64().unwrap() >= 2_000);
        let b = v["walk_blockers"].to_string();
        for gone in [
            "target_badge_not_presented",
            "badge_not_shown",
            "badge_number_mismatch",
        ] {
            assert!(!b.contains(gone), "{gone} in {b}");
        }
        // Still closed by the unmeasured target.
        assert!(b.contains("target_unverified") && b.contains("map_transform_uncalibrated"));
        // The same number on a badge whose frame names another best row is a
        // mismatch (the badge is for another click).
        let p = presented(
            &[("rooB", 50), ("corE", 50)],
            &[(AnchorId::WalkMapTarget(1), 50)],
        );
        s.note_presented(Some(&p));
        let v = beat_of(&s, true);
        assert_eq!(v["walk_badge_area"], "rooB");
        assert!(
            v["walk_blockers"]
                .to_string()
                .contains("badge_number_mismatch")
        );
        assert!(
            v["walk_badge_ms"].as_u64().unwrap() < 1_000,
            "best changed: dwell restarts"
        );
    }

    // Mutant killers for the presented-frame plumbing.

    #[test]
    fn a_frame_noted_while_the_walk_view_is_not_showing_feeds_no_clock() {
        let mut s = live_state();
        s.view = false;
        s.note_presented(Some(&presented(
            &[("corE", 50)],
            &[(AnchorId::WalkMapTarget(1), 50)],
        )));
        assert_eq!(
            (s.box_ms(), s.badge_ms(), s.badge_pct()),
            (None, None, None)
        );
    }

    #[test]
    fn clear_and_a_hidden_overlay_reset_both_clocks() {
        let p = presented(&[("corE", 50)], &[(AnchorId::WalkMapTarget(1), 50)]);
        for how in ["clear", "none"] {
            let mut s = live_state();
            s.note_presented(Some(&p));
            assert!(s.box_ms().is_some() && s.badge_ms().is_some());
            if how == "clear" {
                s.clear();
            } else {
                s.note_presented(None);
            }
            assert_eq!(
                (s.box_ms(), s.badge_ms(), s.badge_pct()),
                (None, None, None),
                "{how}"
            );
        }
    }

    #[test]
    fn the_badge_fields_are_empty_off_the_dungeon_screen() {
        let mut s = live_state();
        s.note_presented(Some(&presented(
            &[("corE", 50)],
            &[(AnchorId::WalkMapTarget(1), 50)],
        )));
        assert!(beat_of(&s, true)["walk_badge_pct"].is_number());
        let v = beat_of(&s, false);
        for k in [
            "walk_badge_ms",
            "walk_badge_pct",
            "walk_badge_area",
            "walk_box_sum",
        ] {
            assert!(v[k].is_null(), "{k}: {v}");
        }
        // The same when the walk view is off (the model was replaced).
        s.view = false;
        let v = beat_of(&s, true);
        assert!(v["walk_badge_pct"].is_null() && v["walk_badge_area"].is_null());
    }

    #[test]
    fn a_state_without_a_save_folder_never_plans() {
        let mut s = WalkState::new(None);
        assert!(!s.refresh(1_000));
        assert!(s.plan().is_none());
        assert_eq!(s.plan_age_ms(2_000), None);
        assert_eq!(s.badge_ms(), None);
        s.clear();
    }

    #[test]
    fn profile_zero_is_refused_by_the_reader() {
        let r = read_walk(Path::new("/nonexistent/remote/profile_0"));
        assert!(r.is_err());
    }
}
