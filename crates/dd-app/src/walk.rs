//! Dungeon walking, advisor side (design `docs/design/dungeon-walk.md`): reads
//! the map and raid saves of the watched spare slot, runs the planner
//! ([`crate::walk_plan`]), builds the HUD model with the percent badge, and
//! computes the bookkeeping the PC helper's gate re-checks
//! (`tools/pc-helpers/walk.ps1`).
//!
//! Nothing here sends input. The walk step is **closed end to end**: the
//! registry says its click targets are `verified: false` and no map-to-screen
//! transform is calibrated ([`MAP_TRANSFORM_CALIBRATED`]), so
//! [`walk_step_blockers`] can never come out empty today, and an unverified
//! anchor is never drawn, so the badge a click would need never appears.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use dd_save::folder::{ProfileSelector, SaveFolder, SaveKind};
use dd_save::views::{MapView, RaidView, WalkSnapshot};
use dd_ui::HudModel;
use dd_ui::i18n::Message;
use dd_ui::model::{Highlight, HudAction};
use dd_ui::{AnchorId, ScoreKind};

use crate::walk_plan::{self, NoWalk, WalkPlan};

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
    /// Since when the HUD has shown the walk badge of the current plan.
    badge_since: Option<Instant>,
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
            badge_since: None,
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

    /// Forget the plan (the dungeon screen is gone).
    pub fn clear(&mut self) {
        self.plan = None;
        self.view = false;
        self.badge_since = None;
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

    /// How long the badge has been drawn (`None`: not drawn).
    pub fn badge_ms(&self) -> Option<u128> {
        self.badge_since.map(|t| t.elapsed().as_millis())
    }

    /// The dungeon screen is showing: refresh the plan. [`WalkFrame::Show`]
    /// carries the HUD model and the log line when the plan changed (or the
    /// walk view was not showing yet); [`WalkFrame::Hide`] when there is no
    /// plan (no readable map: never show a stale one).
    pub fn on_dungeon_frame(&mut self, now_ms: u128) -> WalkFrame {
        let changed = self.refresh(now_ms);
        let drawn = dd_ui::clickables::walk_targets()
            .first()
            .is_some_and(|k| k.verified);
        self.track_badge(drawn && self.plan.as_ref().is_some_and(Result::is_ok));
        let Some(plan) = self.plan.as_ref() else {
            self.view = false;
            return WalkFrame::Hide;
        };
        if !changed && self.view {
            return WalkFrame::Unchanged;
        }
        self.view = true;
        WalkFrame::Show(Box::new((walk_model(plan), walk_log_line(now_ms, plan))))
    }

    /// The heartbeat fields for this moment (see [`heartbeat_fields`]).
    pub fn heartbeat_json(&self, c: &WalkCtx) -> String {
        let best = self
            .plan
            .as_ref()
            .and_then(|p| p.as_ref().ok())
            .and_then(|p| p.candidates.first());
        let reg = dd_ui::clickables::walk_targets();
        let target = best.and_then(|_| reg.first());
        let plan_pct = self
            .plan
            .as_ref()
            .and_then(|p| p.as_ref().ok())
            .and_then(|p| whole_percents(p).first().map(|v| u32::from(*v)));
        let badge_ms = self.badge_ms();
        let blockers = walk_step_blockers(&WalkGate {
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
            badge_shown_ms: badge_ms.filter(|_| self.view && c.screen_is_dungeon),
            plan_pct,
            // The badge drawn is the model's best badge: same number as the
            // plan, or nothing when it is not drawn.
            badge_pct: badge_ms.and(plan_pct),
        });
        heartbeat_fields(
            &blockers,
            self,
            target.map(|k| (k.name, k.cx as i32, k.cy as i32, k.verified)),
            badge_ms.filter(|_| self.view && c.screen_is_dungeon),
            plan_pct,
            best.map(|b| b.name.as_str()),
        )
    }

    /// Marks the badge as drawn (`drawn`) or not; returns how long it has
    /// been drawn. The overlay never draws an anchor the registry marks
    /// unverified, so with today's registry this is always `None`.
    pub fn track_badge(&mut self, drawn: bool) -> Option<u128> {
        if drawn {
            self.badge_since.get_or_insert_with(Instant::now);
        } else {
            self.badge_since = None;
        }
        self.badge_since.map(|t| t.elapsed().as_millis())
    }
}

/// What the dungeon screen should do to the HUD.
#[derive(Debug)]
pub enum WalkFrame {
    /// Nothing new.
    Unchanged,
    /// Show this model and write this log line.
    Show(Box<(HudModel, String)>),
    /// No plan: hide the walk view.
    Hide,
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

/// The HUD while the dungeon map is on screen: the ranked walk candidates as
/// rows, the best (up to) three as badges on the walk-target anchors, and a
/// note saying the rule is not a simulation. The number means the same as
/// everywhere (`docs/design/hud-scoring.md` 1): the probability that this is
/// the click to make now, summing to 100 % over the candidates. With no plan
/// there are no rows and no badge, only the reason.
pub fn walk_model(plan: &Result<WalkPlan, NoWalk>) -> HudModel {
    let mut m = HudModel::empty();
    m.score_kind = ScoreKind::BestPress;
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
                    reason: None,
                    highlights: Vec::new(),
                    pct: Some(pcts[i]),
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
        Err(NoWalk::NothingToDo) => {
            m.badges = Some(Vec::new());
            m.notes.push("walk-none-done".into());
        }
        Err(_) => {
            m.badges = Some(Vec::new());
            m.notes.push("walk-none-other".into());
        }
    }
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
    /// How long the best candidate's badge has been drawn (`None`: not shown).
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
    need(
        g.badge_shown_ms.is_some_and(|m| m >= WALK_BADGE_MIN_MS),
        "badge_not_shown",
    );
    need(
        g.plan_pct.is_some() && g.plan_pct == g.badge_pct,
        "badge_number_mismatch",
    );
    out
}

/// The heartbeat fields (appended to the heartbeat line, leading comma).
/// `target` is the registry entry of the best candidate's walk target:
/// `(name, centre x, centre y, verified)`. The helper takes no click point
/// from here: its own table is empty until measured.
pub fn heartbeat_fields(
    blockers: &[&str],
    state: &WalkState,
    target: Option<(&str, i32, i32, bool)>,
    badge_ms: Option<u128>,
    plan_pct: Option<u32>,
    best_area: Option<&str>,
) -> String {
    let opt = |v: Option<u128>| v.map_or("null".to_owned(), |v| v.to_string());
    format!(
        ",\"walk_step_ok\":{},\"walk_blockers\":[{}],\"walk_streak\":{},\"walk_since_ms\":{},\"walk_badge_ms\":{},\"walk_plan_pct\":{},\"walk_best\":{},\"walk_save_mtime_ms\":{},\"walk_target\":{}",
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
        // Area keys (`rooB`) are game identifiers; quote only plain ones.
        best_area
            .filter(|a| a.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
            .map_or("null".to_owned(), |a| format!("\"{a}\"")),
        opt(state.save_mtime_ms()),
        target.map_or("null".to_owned(), |(n, x, y, v)| format!(
            "{{\"name\":\"{n}\",\"x\":{x},\"y\":{y},\"verified\":{v}}}"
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
    fn no_plan_means_no_rows_and_no_badge() {
        for e in [NoWalk::NothingToDo, NoWalk::InBattle, NoWalk::Unreachable] {
            let m = walk_model(&Err(e));
            assert!(m.actions.is_empty());
            assert_eq!(m.badges, Some(Vec::new()));
            assert_eq!(m.notes.len(), 1);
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
            None,
            Some(100),
            Some("coBF"),
        );
        let v: serde_json::Value = serde_json::from_str(&format!("{{\"x\":0{f}}}")).unwrap();
        assert_eq!(v["walk_step_ok"], false);
        assert_eq!(v["walk_blockers"][1], "map_transform_uncalibrated");
        assert_eq!(v["walk_target"]["verified"], false);
        assert_eq!(v["walk_best"], "coBF");
        assert!(v["walk_badge_ms"].is_null());
        // An area key with quotes or spaces is not copied into the line.
        let f = heartbeat_fields(&blockers, &state, None, None, None, Some("a\"b"));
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
        });
        let v: serde_json::Value = serde_json::from_str(&format!("{{\"x\":0{f}}}")).unwrap();
        assert_eq!(v["walk_step_ok"], false);
        let b: Vec<&str> = v["walk_blockers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_str().unwrap())
            .collect();
        // The badge is not drawn (unverified anchor), so these hold too.
        assert!(b.contains(&"target_unverified"), "{b:?}");
        assert!(b.contains(&"map_transform_uncalibrated"), "{b:?}");
        assert!(b.contains(&"badge_not_shown"), "{b:?}");
        assert_eq!(v["walk_plan_pct"], 100);
        assert_eq!(v["walk_target"]["verified"], false);
    }

    #[test]
    fn a_state_without_a_save_folder_never_plans() {
        let mut s = WalkState::new(None);
        assert!(!s.refresh(1_000));
        assert!(s.plan().is_none());
        assert_eq!(s.plan_age_ms(2_000), None);
        assert_eq!(s.track_badge(false), None);
        s.clear();
    }

    #[test]
    fn profile_zero_is_refused_by_the_reader() {
        let r = read_walk(Path::new("/nonexistent/remote/profile_0"));
        assert!(r.is_err());
    }
}
