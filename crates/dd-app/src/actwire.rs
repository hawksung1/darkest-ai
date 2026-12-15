//! The advisor's wiring of the Actuator (`dd-act`): from the ranked actions
//! the advice path already computes to one gated click, or, in dry-run, to a
//! line on the HUD saying what WOULD be clicked. Design, threat analysis and
//! the list of what stays refused: `docs/design/dd-act.md` section 12.
//!
//! This module and `main.rs` are the only places that name `dd_act` (CI
//! guard). It adds **no gate of its own that lowers another**: every check of
//! the Actuator, the ConfirmGate, the emergency stop, the STOP file and the
//! spare-slot guard stays in force, and this module only feeds them facts and
//! asks them for permission.
//!
//! ```text
//! advice (rec.ranked, legal, observation) / popup read / planner screen
//!   -> ActInput --offer--> StateClock::observe -> enforce_legal_at -> Offer (LegalAction)
//!   -> tick: Actuator::pending_step (the badge the HUD must draw)
//!        dry-run : Actuator::preview -> HUD line + input log (no gate, no backend)
//!        live    : run gate (D-064 first-click gates + F10) -> badge presented
//!                  -> Gate::propose -> Allow | NeedsConfirm (HUD: "Press F9")
//!                  -> hardware F9 (SafetyService) -> Gate::confirm_action -> Permit
//!                  -> RunConsent::authorize -> Actuator::perform (one click)
//! ```
//!
//! What this module decides, and the safety properties it keeps:
//! * **Off by default.** Nothing here runs without `--act` (live) or
//!   `--act-dry-run`; both together, or `--act-auto` without `--act`, is a
//!   usage error. Dry-run never installs the sealed Win32 backend (the
//!   advisor then has no way to send input at all, by construction: the
//!   safety root it uses has the backend that refuses every event) and never
//!   calls `Gate::propose` or `Actuator::perform`.
//! * **Irreversible kinds always need the hardware confirm key.** The gate's
//!   policy decides, with the opt-in reversible tier OFF: [`gate_config`] is
//!   the only place a [`GateConfig`] is made, it never turns the tier on, and
//!   nothing in this crate (flag, file, heartbeat, IPC) can (D-083: only the
//!   user, from a settings window that does not exist yet; until then tier 2
//!   confirms like everything else).
//! * **One consent per click, bound to the click.** [`RunConsent`] is spent
//!   by the Actuator right before its first event and dies with the call;
//!   it is authorized only after the gate's permit exists AND the run gate is
//!   open ([`ActController::tick`]).
//! * **The badge comes first.** The percentage of the click is drawn, with
//!   its dwell, before a permit is even asked for ([`PresentedBadges`] is
//!   fed only by what a presented frame showed).
//! * **Unmeasured targets stay refused**, with a HUD reason: the Actuator's
//!   production layout is fixed; this module cannot add a coordinate.
//! * **The user's hand pauses it**: the listen-only mouse hook and the idle
//!   rule are the Actuator's; a consent-key press covers exactly one click.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dd_act::plan::try_build;
use dd_act::{
    Actuator, BadgeProof, BadgeSource, ClickRequest, Config, Deps, HardPress, Host, Lookups,
    PlanContext, Preview, Refusal, ScreenProbe, SkillInfo, SkillSide, StartConsent, StopFile,
    StopSignal, SubScreen, TargetId,
};
use dd_core::{
    Action, ActionKind, LegalAction, Observation, Phase, RankedAction, Screen, StateClock,
    StateVersion, StateWatch, enforce_legal_at,
};
use dd_ui::clickables::ScreenContext;
use dd_ui::control::{
    AssistMode, ConfirmRequest, EmergencyStop, Gate, GateConfig, GateDecision, GestureFilter,
    HotkeyService, KindPolicy, ModeChange, Permit, SafetyRoot, ScreenReporter, SlotControl,
    StopReset, UserGesture, UserMouseWatch,
};
use dd_ui::{AnchorId, HudModel, Message};

use crate::live::AdviceRecord;
use crate::screen::{self, Context, PopupButton};

// ---------------------------------------------------------------------------
// Flags
// ---------------------------------------------------------------------------

/// What `--act` / `--act-dry-run` asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActMode {
    /// Nothing is wired (the default).
    #[default]
    Off,
    /// Show on the HUD what would be clicked; no backend, no input.
    DryRun,
    /// Click, behind every gate.
    Live,
}

/// The act flags of the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ActFlags {
    pub mode: ActMode,
    /// `--act-auto`: ask for auto-play (still needs the user's hardware F9
    /// to turn on, and still confirms everything that is not combat
    /// skill/move/pass).
    pub auto: bool,
}

impl ActFlags {
    /// Combines the three switches; contradictory ones are an error.
    pub fn from_switches(act: bool, dry_run: bool, auto: bool) -> Result<ActFlags, String> {
        match (act, dry_run, auto) {
            (true, true, _) => Err("--act and --act-dry-run cannot be combined".into()),
            (false, _, true) => Err("--act-auto needs --act".into()),
            (true, false, auto) => Ok(ActFlags {
                mode: ActMode::Live,
                auto,
            }),
            (false, true, _) => Ok(ActFlags {
                mode: ActMode::DryRun,
                auto: false,
            }),
            (false, false, false) => Ok(ActFlags::default()),
        }
    }
}

/// The one place a gate configuration is made: the default policy, with the
/// opt-in reversible auto tier (D-083) OFF. There is no parameter, flag or
/// file that can change this; turning the tier on is a user action in a
/// settings window that does not exist yet.
pub fn gate_config() -> GateConfig {
    GateConfig::new(KindPolicy::default())
}

// ---------------------------------------------------------------------------
// Facts fed to the Actuator
// ---------------------------------------------------------------------------

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// The coarse screen of a screen-reader context (`None` = not a known
/// screen: nothing is clicked).
pub fn screen_of(ctx: Context) -> Option<Screen> {
    match ctx {
        Context::Combat => Some(Screen::Combat),
        Context::DungeonExplore => Some(Screen::DungeonExplore),
        Context::Popup => Some(Screen::Popup),
        Context::Unknown => None,
    }
}

/// The phase an observation of `screen` carries (what the gate's recognized
/// screen report must agree with).
pub fn phase_of(screen: Screen) -> Phase {
    match screen {
        Screen::Combat => Phase::Combat,
        Screen::Town | Screen::Prep => Phase::Town,
        // popups, the map, camp and anything else: outside combat, in a raid
        _ => Phase::Dungeon,
    }
}

/// The sub-screen the reader knows for a popup (only the measured tutorial
/// popup's close button; nothing else is read yet).
fn sub_of(screen: Screen, button: Option<PopupButton>) -> Option<SubScreen> {
    match (screen, button) {
        (Screen::Popup, Some(PopupButton::Close)) => Some(SubScreen::PopupTutorial),
        _ => None,
    }
}

/// The latest screen read, as the Actuator's [`ScreenProbe`].
#[derive(Debug, Default)]
pub struct ScreenFeed(Mutex<Option<dd_act::ScreenRead>>);

impl ScreenFeed {
    fn set(&self, read: Option<dd_act::ScreenRead>) {
        *lock(&self.0) = read;
    }
}

impl ScreenProbe for ScreenFeed {
    fn current(&self) -> Option<dd_act::ScreenRead> {
        *lock(&self.0)
    }
}

/// What the HUD's presented frames showed: the badge (key, number) of every
/// target drawn, with when each first appeared. The Actuator's
/// [`BadgeSource`]. Fed only by [`ActController::on_frame`], i.e. only by a
/// frame that was really handed to the overlay (D-070: no badge rendered, no
/// click).
#[derive(Debug, Default)]
pub struct PresentedBadges(Mutex<Vec<BadgeProof>>);

impl PresentedBadges {
    /// A frame was presented with these badges for observation `version`.
    fn present(&self, version: StateVersion, shown: &[(String, u8)], now: Instant) {
        let mut g = lock(&self.0);
        let old = std::mem::take(&mut *g);
        *g = shown
            .iter()
            .map(|(key, pct)| {
                let since = old
                    .iter()
                    .find(|o| &o.key == key && o.version == version && o.pct == *pct)
                    .map_or(now, |o| o.shown_since);
                BadgeProof {
                    key: key.clone(),
                    version,
                    pct: *pct,
                    shown_since: since,
                    presented_at: now,
                }
            })
            .collect();
    }

    /// The overlay shows nothing now.
    fn hide(&self) {
        lock(&self.0).clear();
    }
}

impl BadgeSource for PresentedBadges {
    fn badge(&self, key: &str) -> Option<BadgeProof> {
        lock(&self.0).iter().find(|b| b.key == key).cloned()
    }
}

/// When the user's latest hardware consent-key press happened (F9 that
/// confirmed a request, F10 start). Fed only from hardware-filtered presses.
#[derive(Debug, Default)]
pub struct PressClock(Mutex<Option<Instant>>);

impl PressClock {
    fn note(&self, at: Instant) {
        let mut g = lock(&self.0);
        if g.is_none_or(|t| at > t) {
            *g = Some(at);
        }
    }
}

impl HardPress for PressClock {
    fn latest(&self) -> Option<Instant> {
        *lock(&self.0)
    }
}

/// How long an authorization lives if the Actuator does not spend it.
const CONSENT_TTL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
struct Auth {
    kind: ActionKind,
    key: String,
    version: StateVersion,
    at: Instant,
}

/// The Actuator's start consent (D-081), single use and bound to one click:
/// the controller authorizes it for exactly the click it is about to
/// perform (after the gate's permit exists and the run gate is open) and
/// revokes whatever is left when the call returns. `consume` hands it out
/// once, for the same kind, badge key and observation, within
/// [`CONSENT_TTL`].
#[derive(Debug, Default)]
pub struct RunConsent(Mutex<Option<Auth>>);

impl RunConsent {
    fn authorize(&self, kind: ActionKind, key: &str, version: StateVersion, now: Instant) {
        *lock(&self.0) = Some(Auth {
            kind,
            key: key.to_string(),
            version,
            at: now,
        });
    }

    fn revoke(&self) {
        *lock(&self.0) = None;
    }
}

impl StartConsent for RunConsent {
    fn consume(&self, kind: ActionKind, badge_key: &str, version: StateVersion) -> bool {
        let mut g = lock(&self.0);
        let ok = g.as_ref().is_some_and(|a| {
            a.kind == kind
                && a.key == badge_key
                && a.version == version
                && a.at.elapsed() <= CONSENT_TTL
        });
        if ok {
            *g = None;
        }
        ok
    }
}

// ---------------------------------------------------------------------------
// Input: what the advice path hands over
// ---------------------------------------------------------------------------

/// Everything the controller needs from one decision of the advice path.
#[derive(Debug, Clone)]
pub struct ActInput {
    pub screen: Screen,
    pub sub: Option<SubScreen>,
    pub obs: Observation,
    /// Every legal action of the observation.
    pub legal: Vec<Action>,
    /// The ranked actions, best first (already through `enforce_legal` by
    /// the Brain; [`ActController::offer`] filters them again).
    pub ranked: Vec<RankedAction>,
    pub lookups: Lookups,
    /// The whole percent of each click as the advice logged it, by badge key.
    pub pcts: Vec<(String, u8)>,
    /// The skill slot the screen shows selected (5 = move), if known.
    pub selected_slot: Option<u8>,
}

fn badge_key(ctx: ScreenContext, anchor: AnchorId) -> String {
    TargetId::Ui(ctx, anchor).badge_key()
}

/// The advice of a combat decision as an input. `None` unless the record is
/// an advised combat decision with an observation and the screen shows the
/// battle (a click is never planned from the save alone).
pub fn combat_input(rec: &AdviceRecord, read: Option<&screen::ScreenRead>) -> Option<ActInput> {
    let read = read.filter(|r| r.context == Context::Combat)?;
    let obs = rec.observation.clone()?;
    if !matches!(rec.status, crate::live::AdviceStatus::Advised) || rec.ranked.is_empty() {
        return None;
    }
    let selected = if read.selection_unknown {
        None
    } else {
        read.selected_slot
    };
    let mut lookups = Lookups::default();
    for r in &rec.ranked {
        if let (Some(id), Some(slot)) = (&r.skill, r.slot) {
            let side = match r.side.as_deref() {
                Some("enemy") => SkillSide::Enemy,
                Some("ally") => SkillSide::Ally,
                _ => SkillSide::SelfOrArea,
            };
            lookups
                .skills
                .entry(id.clone())
                .or_insert(SkillInfo { slot, side });
        }
    }
    // With a skill (or move) selected on screen the badges are the targets
    // of THAT command (clickflow step B); the action to carry out is the
    // best one of it. Otherwise the best action overall.
    let mut ranked: Vec<RankedAction> = rec
        .ranked
        .iter()
        .filter(|r| match selected {
            Some(5) => r.kind == "move",
            Some(k) => r.slot == Some(k),
            None => true,
        })
        .map(|r| RankedAction::new(r.action.clone(), r.score))
        .collect();
    if ranked.is_empty() {
        // keep the overall ranking: the guard in `tick` then says why
        ranked = rec
            .ranked
            .iter()
            .map(|r| RankedAction::new(r.action.clone(), r.score))
            .collect();
    }
    let pcts = rec
        .badges
        .iter()
        .filter_map(|(name, _rank, _prob, pct)| Some((format!("ui.{name}"), (*pct)?)))
        .collect();
    Some(ActInput {
        screen: Screen::Combat,
        sub: None,
        obs,
        legal: rec.legal.clone(),
        ranked,
        lookups,
        pcts,
        selected_slot: selected,
    })
}

/// The one legal action of a modal popup the advisor knows: its single
/// dismiss button (100 %, D-073). `None` when the button is not known.
pub fn popup_input(button: Option<PopupButton>) -> Option<ActInput> {
    let (name, anchor) = match button? {
        PopupButton::Close => ("close", AnchorId::PopupDismissClose),
        PopupButton::BottomCentre => ("continue", AnchorId::PopupDismissContinue),
    };
    let a = Action::new("dialog_choice").with("button", name);
    Some(ActInput {
        screen: Screen::Popup,
        sub: sub_of(Screen::Popup, button),
        obs: Observation::empty(phase_of(Screen::Popup)),
        legal: vec![a.clone()],
        ranked: vec![RankedAction::new(a, 1.0)],
        lookups: Lookups::default(),
        pcts: vec![(badge_key(ScreenContext::Popup, anchor), 100)],
        selected_slot: None,
    })
}

/// Why a planner screen produced no action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannerWait(pub String);

/// The router's chosen action for a planner screen (`dd_plan::router::
/// dispatch`, which legalizes it again and refuses any task of another
/// module, any kind outside the module's list and any click plan for
/// another screen). `world` is what the reader could fill: `None` = nothing
/// read, which is today's truth for town, prep, camp and the map, so the
/// answer is "not read" with the reason and nothing is clicked. A decision
/// carries no per-click percent yet (the planner percent is per task), so
/// `pcts` stays empty: the click then needs a badge number that the
/// planner does not supply and is refused with "no logged percent" — the
/// D-070 order: numbers first, then clicks.
pub fn planner_input(
    screen: Screen,
    sub: Option<SubScreen>,
    world: Option<&dd_plan::WorldView>,
    modules: &[&dyn dd_plan::PlanModule],
    legal: &[Action],
) -> Result<ActInput, PlannerWait> {
    use dd_plan::router::{Route, dispatch, route};
    let wait = |why: String| PlannerWait(why);
    match route(Some(screen)) {
        Ok(Route::Plan(_)) => {}
        Ok(Route::CombatBrain) => return Err(wait("combat is ranked by the combat Brain".into())),
        Ok(Route::PopupGate) => return Err(wait("popups are handled by the popup path".into())),
        Err(u) => return Err(wait(format!("screen not read ({u:?})"))),
    }
    let Some(world) = world else {
        return Err(wait(format!(
            "the {} planner has no data: the reader fills none of its fields yet",
            screen.name()
        )));
    };
    let decision = dispatch(Some(screen), modules, world, legal)
        .map_err(|u| wait(format!("the {} planner says {u:?}", screen.name())))?;
    let ranked: Vec<RankedAction> = decision
        .entries()
        .iter()
        .map(|e| RankedAction::new(e.task.action.clone(), e.percent as f32))
        .collect();
    if ranked.is_empty() {
        return Err(wait("the planner has no action".into()));
    }
    Ok(ActInput {
        screen,
        sub,
        obs: Observation::empty(phase_of(screen)),
        legal: legal.to_vec(),
        ranked,
        lookups: Lookups::default(),
        pcts: Vec::new(),
        selected_slot: None,
    })
}

// ---------------------------------------------------------------------------
// The input log
// ---------------------------------------------------------------------------

fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn unix_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
}

/// One line per decision about input, under the advisor's own log folder
/// (`logs/`, never committed). Fields: time, event, observation number,
/// action, badge key, advice percent, plan step, screen pixel, reason. No
/// window title, process path, user name or key typed is ever written.
#[derive(Debug)]
pub struct InputLog {
    path: PathBuf,
    file: Mutex<Option<std::fs::File>>,
}

impl InputLog {
    /// `<dir>/act-input.jsonl`, appended to. `dir` is the advisor's output
    /// folder (already checked to be a `logs` folder).
    pub fn open(dir: &Path) -> std::io::Result<InputLog> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join("act-input.jsonl");
        let f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        Ok(InputLog {
            path,
            file: Mutex::new(Some(f)),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn write(&self, line: &str) {
        use std::io::Write;
        if let Some(f) = lock(&self.file).as_mut() {
            let _ = writeln!(f, "{line}").and_then(|()| f.flush());
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn event(
        &self,
        event: &str,
        version: Option<StateVersion>,
        action: &str,
        key: Option<&str>,
        pct: Option<u8>,
        step: Option<(usize, usize)>,
        point: Option<(i32, i32)>,
        reason: &str,
    ) {
        self.write(&format!(
            "{{\"kind\":\"act\",\"unix_ms\":{},\"event\":{},\"version\":{},\"action\":{},\"badge\":{},\"pct\":{},\"step\":{},\"point\":{},\"reason\":{}}}",
            unix_ms(),
            json_str(event),
            version.map_or("null".into(), |v| v.seq().to_string()),
            json_str(action),
            key.map_or("null".into(), json_str),
            pct.map_or("null".into(), |p| p.to_string()),
            step.map_or("null".into(), |(i, n)| format!("[{},{n}]", i + 1)),
            point.map_or("null".into(), |(x, y)| format!("[{x},{y}]")),
            json_str(reason),
        ));
    }
}

// ---------------------------------------------------------------------------
// Refusal names (HUD message keys, log reasons)
// ---------------------------------------------------------------------------

/// The stable lowercase name of a refusal (log reason, HUD key suffix).
pub fn refusal_name(r: &Refusal) -> &'static str {
    match r {
        Refusal::UnknownTarget => "unknown-target",
        Refusal::TargetUnverified(_) => "target-unverified",
        Refusal::EmptyPlan => "empty-plan",
        Refusal::InvalidPlan(_) => "invalid-plan",
        Refusal::Stopped => "stopped",
        Refusal::StopFile => "stop-file",
        Refusal::NoConsent => "no-consent",
        Refusal::NoSlot => "no-slot",
        Refusal::ProfileZero => "profile-zero",
        Refusal::StaleObservation => "stale-observation",
        Refusal::ContextMismatch => "context-mismatch",
        Refusal::ForeignObservation => "foreign-observation",
        Refusal::ScreenUnread => "screen-unread",
        Refusal::WrongScreen => "wrong-screen",
        Refusal::WrongSubScreen => "wrong-sub-screen",
        Refusal::WindowUnavailable(_) => "window-unavailable",
        Refusal::NotForeground => "not-foreground",
        Refusal::WrongProcess => "wrong-process",
        Refusal::ProcessChanged => "process-changed",
        Refusal::DpiUnaware => "dpi-unaware",
        Refusal::LayoutSizeUnverified { .. } => "layout-size-unverified",
        Refusal::PointOutside => "point-outside",
        Refusal::CursorMoved => "cursor-moved",
        Refusal::UserActive => "user-active",
        Refusal::NoBadge => "no-badge",
        Refusal::BadgeStale => "badge-stale",
        Refusal::BadgeNumberMismatch => "badge-number-mismatch",
        Refusal::BadgeDwell => "badge-dwell",
        Refusal::NoAdviceNumber => "no-advice-number",
        Refusal::RateLimited => "rate-limited",
        Refusal::InFlight => "in-flight",
        Refusal::Gate(_) => "gate",
        Refusal::SendFailed(_) => "send-failed",
        Refusal::TooManyAnomalies => "too-many-anomalies",
    }
}

/// Every refusal-name HUD key the module can show (a test keeps the English
/// and Korean catalogs in step with this list).
pub const REFUSAL_KEYS: &[&str] = &[
    "unknown-target",
    "target-unverified",
    "empty-plan",
    "invalid-plan",
    "stopped",
    "stop-file",
    "no-consent",
    "no-slot",
    "profile-zero",
    "stale-observation",
    "context-mismatch",
    "foreign-observation",
    "screen-unread",
    "wrong-screen",
    "wrong-sub-screen",
    "window-unavailable",
    "not-foreground",
    "wrong-process",
    "process-changed",
    "dpi-unaware",
    "layout-size-unverified",
    "point-outside",
    "cursor-moved",
    "user-active",
    "no-badge",
    "badge-stale",
    "badge-number-mismatch",
    "badge-dwell",
    "no-advice-number",
    "rate-limited",
    "in-flight",
    "gate",
    "send-failed",
    "too-many-anomalies",
    "no-action",
    "selection-on-screen",
    "run-gate",
    "gate-advice",
    "planner-unread",
    "safety-service",
    "denied",
];

fn refused_message(r: &Refusal) -> Message {
    let m = Message::new(format!("act-refused-{}", refusal_name(r)));
    match r {
        Refusal::TargetUnverified(k) => m.arg("target", k.clone()),
        _ => m,
    }
}

fn refused_key(name: &str) -> Message {
    Message::new(format!("act-refused-{name}"))
}

// ---------------------------------------------------------------------------
// The controller
// ---------------------------------------------------------------------------

/// What the session knows about the run, per tick.
#[derive(Debug, Clone, Copy, Default)]
pub struct RunGate {
    /// The heartbeat's first-click verdict: every D-064/D-065 gate open and,
    /// unless `--auto-first-click`, a live F10 grant (fresh: a verdict older
    /// than a few seconds is `false`).
    pub first_click_ok: bool,
    /// The heartbeat's popup-dismiss anchor (the D-073 gates and its
    /// F10/battle anchor all open), identified by the anchor's time; each
    /// anchor covers one popup click.
    pub popup_anchor: Option<u128>,
    /// The followed game process (id, creation time), read recently.
    pub identity: Option<(u32, u64)>,
    /// The strict screen-vs-save party check passed recently (the battle on
    /// screen is the watched slot's own battle). Combat clicks need it for
    /// every click, not only the first.
    pub party_ok: bool,
    /// The overlay panel is up (a confirm text can be shown).
    pub hud_visible: bool,
    /// The hook thread (stop hotkeys, hardware confirm key, mouse hook,
    /// heartbeat) is running and answering.
    pub service_alive: bool,
}

/// What the controller wants the HUD to say.
#[derive(Debug, Clone, PartialEq)]
enum Status {
    /// Nothing to say.
    None,
    /// Dry-run: this would be clicked.
    Would {
        preview: Preview,
        pct: Option<u8>,
        blockers: Vec<&'static str>,
    },
    /// The click was refused (or cannot be made), with the reason.
    Refused(Message),
    /// Waiting for the user's F9.
    Confirm { target: String, pct: u8 },
    /// Waiting for the user's F9 to turn auto-play on.
    ConfirmAuto,
    /// A click was sent.
    Clicked {
        target: String,
        index: usize,
        total: usize,
    },
}

/// A pending confirmation.
#[derive(Debug)]
enum Stage {
    Idle,
    /// The gate asked for the user's confirm of the offered action.
    Confirm {
        req: ConfirmRequest,
        shown: bool,
        key: String,
        pct: u8,
    },
    /// The gate asked for the user's confirm of "enter auto-play".
    ConfirmAuto {
        req: ConfirmRequest,
        shown: bool,
    },
}

#[derive(Debug, Clone)]
struct Offer {
    legal: LegalAction,
    ctx: PlanContext,
    pcts: Vec<(String, u8)>,
    selected_slot: Option<u8>,
    screen: Screen,
    label: String,
}

impl Offer {
    fn pct_for(&self, key: &str) -> Option<u8> {
        self.pcts.iter().find(|(k, _)| k == key).map(|(_, p)| *p)
    }
}

/// The live-only parts of a safety root, taken out of it by the entry
/// point.
pub struct LiveParts {
    pub stop: EmergencyStop,
    pub gate: Arc<Gate>,
    pub clock: StateClock,
    pub screen: ScreenReporter,
    pub slot: SlotControl,
    /// Kept so the settings-window capability is not dropped (it is not
    /// wired: no settings window exists, a latched stop needs a restart).
    pub reset: StopReset,
}

impl std::fmt::Debug for LiveParts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LiveParts(..)")
    }
}

/// Designates the spare slot `profile_<profile>` inside the save folder
/// `remote` to the gate's slot guard (`profile_0` is refused there, with no
/// opt-in). Live mode only; dry-run never arms anything.
///
/// The guard learns what the game wrote only through
/// [`crate::slot_quiet::GuardLister`]: entry names and modification times of
/// the profile folders (never sizes or contents), refused from the D-064
/// expiry on (security review B2 of PR #86), so after 2026-12-26 arming
/// fails and a live run cannot start unless D-064 is renewed.
pub fn arm_spare_slot(slot: &SlotControl, remote: &Path, profile: u8) -> Result<(), String> {
    if profile == 0 {
        return Err("profile_0 is never played: the watched slot must be a spare slot".into());
    }
    let cfg = dd_save::steam::SteamConfig {
        remote_dir: Some(remote.to_path_buf()),
        ..dd_save::steam::SteamConfig::default()
    };
    slot.arm(
        &cfg,
        dd_save::ProfileId(profile),
        std::sync::Arc::new(crate::slot_quiet::GuardLister),
    )
    .map_err(|e| format!("spare slot: {e}"))
}

/// The pieces a hook thread owns: given to the Windows safety service by
/// the entry point.
pub struct HookParts {
    pub stop: EmergencyStop,
    pub hotkeys: HotkeyService,
    pub gestures: GestureFilter,
}

impl std::fmt::Debug for HookParts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HookParts(..)")
    }
}

/// Splits a safety root into what the controller keeps and what the hook
/// thread owns.
pub fn split_root(root: SafetyRoot) -> (LiveParts, HookParts) {
    let SafetyRoot {
        stop,
        reset,
        gate,
        state_clock,
        hotkeys,
        gestures,
        slot,
        screen,
    } = root;
    (
        LiveParts {
            stop: stop.clone(),
            gate,
            clock: state_clock,
            screen,
            slot,
            reset,
        },
        HookParts {
            stop,
            hotkeys,
            gestures,
        },
    )
}

/// What the entry point gives the controller besides the safety parts.
pub struct ActEnv {
    /// The OS facts (the Windows host in the shipped build, a fake in tests).
    pub host: Arc<dyn Host>,
    /// The user's mouse (the hook thread's watch).
    pub mouse: UserMouseWatch,
    /// The STOP file every click re-checks.
    pub stop_file: StopFile,
    /// The advisor's output folder (the input log goes here).
    pub log_dir: PathBuf,
    /// The watched spare slot (`profile_N`, N >= 1).
    pub profile: u8,
}

impl std::fmt::Debug for ActEnv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ActEnv(..)")
    }
}

/// Retries without a click after a soft refusal, before waiting for a new
/// decision.
const MAX_SOFT_RETRIES: u32 = 5;
/// Pause before a soft refusal is retried with a fresh observation.
const RETRY_AFTER: Duration = Duration::from_millis(1500);

/// The controller: owns the Actuator, the offer of the current decision and
/// the confirmation stage. Single-threaded (the overlay thread).
pub struct ActController {
    flags: ActFlags,
    profile: u8,
    actuator: Actuator,
    host: Arc<dyn Host>,
    feed: Arc<ScreenFeed>,
    badges: Arc<PresentedBadges>,
    presses: Arc<PressClock>,
    consent: Arc<RunConsent>,
    stop: Arc<dyn StopSignal>,
    clock: StateClock,
    watch: StateWatch,
    gate: Arc<Gate>,
    reporter: ScreenReporter,
    _keep: (SlotControl, StopReset),
    log: Option<InputLog>,
    last_input: Option<ActInput>,
    offer: Option<Offer>,
    stage: Stage,
    status: Status,
    /// The game process of the run that already sent a first click.
    started: Option<(u32, u64)>,
    /// The popup anchor whose one click was used.
    popup_spent: Option<u128>,
    /// The gate was moved to single step once; it never moves itself again.
    entered: bool,
    auto_asked: bool,
    retries: u32,
    retry_at: Option<Instant>,
    /// A soft retry may only run on a screen read captured after this
    /// instant (the soft refusal's time): review A2 of PR #86, an old
    /// decision is never re-stamped without fresh evidence.
    retry_floor: Option<Instant>,
    /// The latest valid screen reading the reader delivered (its capture
    /// time included), or none.
    last_read: Option<(Screen, Option<SubScreen>, Instant)>,
    last_logged: Option<String>,
    clicks: u32,
    /// The run facts of the latest tick (re-checked when a gesture arrives).
    last_run: RunGate,
}

impl std::fmt::Debug for ActController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActController")
            .field("mode", &self.flags.mode)
            .field("clicks", &self.clicks)
            .finish_non_exhaustive()
    }
}

impl ActController {
    /// Builds the controller. `flags.mode` must be `DryRun` or `Live`. The
    /// spare slot is designated separately ([`arm_spare_slot`]); a gate whose
    /// slot is not armed refuses every action (fail closed).
    pub fn new(flags: ActFlags, env: ActEnv, parts: LiveParts) -> Result<ActController, String> {
        if flags.mode == ActMode::Off {
            return Err("act is off".into());
        }
        if env.profile == 0 {
            return Err("profile_0 is never played: the watched slot must be a spare slot".into());
        }
        let log = InputLog::open(&env.log_dir)
            .map_err(|e| format!("input log in {}: {e}", env.log_dir.display()))?;
        let feed = Arc::new(ScreenFeed::default());
        let badges = Arc::new(PresentedBadges::default());
        let presses = Arc::new(PressClock::default());
        let consent = Arc::new(RunConsent::default());
        let stop: Arc<dyn StopSignal> = Arc::new(parts.stop.clone());
        let host = env.host.clone();
        let actuator = Actuator::new(
            Deps {
                host: env.host,
                screen: feed.clone(),
                badges: badges.clone(),
                consent: consent.clone(),
                stop: stop.clone(),
                stop_file: env.stop_file,
                user_mouse: Arc::new(env.mouse),
                presses: presses.clone(),
                clock: parts.clock.watch(),
            },
            Config::default(),
        );
        let watch = parts.clock.watch();
        Ok(ActController {
            flags,
            profile: env.profile,
            actuator,
            host,
            feed,
            badges,
            presses,
            consent,
            stop,
            clock: parts.clock,
            watch,
            gate: parts.gate,
            reporter: parts.screen,
            _keep: (parts.slot, parts.reset),
            log: Some(log),
            last_input: None,
            offer: None,
            stage: Stage::Idle,
            status: Status::None,
            started: None,
            popup_spent: None,
            entered: false,
            auto_asked: false,
            retries: 0,
            retry_at: None,
            retry_floor: None,
            last_read: None,
            last_logged: None,
            clicks: 0,
            last_run: RunGate::default(),
        })
    }

    pub fn mode(&self) -> ActMode {
        self.flags.mode
    }

    /// Clicks sent so far.
    pub fn clicks(&self) -> u32 {
        self.clicks
    }

    /// The gate's mode for the HUD pill.
    pub fn assist_mode(&self) -> AssistMode {
        self.gate.mode()
    }

    /// The input log (tests and the entry point's startup line).
    pub fn log_path(&self) -> Option<&Path> {
        self.log.as_ref().map(InputLog::path)
    }

    fn event(&self, event: &str, key: Option<&str>, pct: Option<u8>, reason: &str) {
        if let Some(l) = &self.log {
            let (v, a) = self.offer.as_ref().map_or((None, String::new()), |o| {
                (Some(o.legal.version()), o.label.clone())
            });
            l.event(event, v, &a, key, pct, None, None, reason);
        }
    }

    fn log_once(&mut self, sig: String, f: impl FnOnce(&InputLog)) {
        if self.last_logged.as_deref() != Some(sig.as_str()) {
            self.last_logged = Some(sig);
            if let Some(l) = &self.log {
                f(l);
            }
        }
    }

    // ---- facts ----------------------------------------------------------

    /// The screen reader's latest reading (or none): feeds the Actuator's
    /// screen probe and the gate's recognized-screen report. `at` is when
    /// the frame was captured.
    pub fn note_screen(&mut self, read: Option<(Context, Option<PopupButton>, Instant)>) {
        match read.and_then(|(c, b, at)| screen_of(c).map(|s| (s, sub_of(s, b), at))) {
            Some((screen, sub, at)) => {
                self.feed.set(Some(dd_act::ScreenRead { screen, sub, at }));
                self.reporter.recognized(phase_of(screen));
                self.last_read = Some((screen, sub, at));
            }
            None => {
                self.feed.set(None);
                self.reporter.unknown();
                self.last_read = None;
            }
        }
    }

    /// A hardware F10 start press (the user's consent key for the first
    /// click): it counts as the user's own last input for one click.
    pub fn note_start_press(&self, at: Instant) {
        self.presses.note(at);
    }

    /// A frame was handed to the overlay: `model`'s badges that were drawn
    /// (`drawn`) are now the presented badges; a pending confirmation
    /// request is marked shown when its text was on this frame.
    pub fn on_frame(&mut self, model: &HudModel, drawn: &[AnchorId], confirm_visible: bool) {
        let Some(offer) = &self.offer else {
            self.badges.hide();
            return;
        };
        let ctx = match offer.screen {
            Screen::Popup => ScreenContext::Popup,
            Screen::DungeonExplore => ScreenContext::DungeonExplore,
            _ => ScreenContext::Combat,
        };
        let shown: Vec<(String, u8)> = model
            .badges
            .iter()
            .flatten()
            .filter(|h| h.badge && drawn.contains(&h.anchor))
            .filter_map(|h| Some((badge_key(ctx, h.anchor), h.pct?)))
            .collect();
        self.badges
            .present(offer.legal.version(), &shown, Instant::now());
        if confirm_visible {
            match &mut self.stage {
                Stage::Confirm { req, shown, .. } | Stage::ConfirmAuto { req, shown } => {
                    if !*shown && self.gate.mark_shown(req).is_ok() {
                        *shown = true;
                    }
                }
                Stage::Idle => {}
            }
        }
    }

    /// The overlay shows nothing: no badge is presented any more.
    pub fn on_hidden(&mut self) {
        self.badges.hide();
    }

    // ---- offers ---------------------------------------------------------

    /// No action is on offer for the screen now (a screen this module does
    /// not drive, or nothing legal): drops the old offer and says why.
    pub fn offer_none(&mut self, status: Option<Message>) {
        if self.offer.take().is_some() {
            self.event("offer_dropped", None, None, "screen-changed");
        }
        self.last_input = None;
        self.drop_stage();
        self.status = status.map_or(Status::None, Status::Refused);
    }

    fn drop_stage(&mut self) {
        // A request that is not live any more must never be confirmable.
        if !matches!(self.stage, Stage::Idle) {
            self.gate.invalidate_all();
            self.stage = Stage::Idle;
        }
    }

    /// A new decision of the advice path: stamps a new observation, runs the
    /// ranked actions through `enforce_legal_at` and offers the best one.
    pub fn offer(&mut self, input: ActInput) {
        if self.flags.mode == ActMode::Off {
            return;
        }
        // The older offer, and any confirmation asked for it, are void: they
        // were for another observation.
        self.drop_stage();
        self.last_input = Some(input.clone());
        self.retries = 0;
        self.retry_at = None;
        self.retry_floor = None;
        self.make_offer(input);
    }

    fn make_offer(&mut self, input: ActInput) {
        let version = self.clock.observe();
        let ranked = enforce_legal_at(input.ranked.clone(), &input.legal, &input.obs, version);
        let Some(best) = ranked.into_iter().next() else {
            self.offer = None;
            self.status = Status::Refused(refused_key("no-action"));
            return;
        };
        let label = action_text(best.legal.action());
        let mut ctx = PlanContext::new(input.screen).at(version);
        ctx.sub = input.sub;
        ctx.lookups = input.lookups;
        self.offer = Some(Offer {
            legal: best.legal,
            ctx,
            pcts: input.pcts,
            selected_slot: input.selected_slot,
            screen: input.screen,
            label,
        });
        self.status = Status::None;
    }

    /// Re-offers the last decision under a fresh observation (after a soft
    /// refusal burnt the previous one).
    fn refresh(&mut self) {
        if let Some(input) = self.last_input.clone() {
            self.make_offer(input);
        }
    }

    // ---- gestures -------------------------------------------------------

    /// A hardware F9 gesture (from the safety service). It is the user's
    /// confirm only if a request was shown and is still the gate's live one;
    /// anything else is dropped.
    pub fn on_gesture(&mut self, g: UserGesture) {
        if self.flags.mode != ActMode::Live {
            return;
        }
        let at = g.at();
        match std::mem::replace(&mut self.stage, Stage::Idle) {
            Stage::Confirm {
                req,
                shown: true,
                key,
                pct,
            } => match self.gate.confirm_action(&req, g) {
                Ok(permit) => {
                    self.presses.note(at);
                    let screen = self.offer.as_ref().map(|o| o.screen);
                    let run = self.last_run;
                    if screen.is_some_and(|s| self.run_gate(&run, s).is_ok()) {
                        self.perform(permit, &key, pct);
                    } else {
                        // the permit is dropped unused: nothing is sent
                        self.status = Status::Refused(refused_key("run-gate"));
                    }
                }
                Err(e) => {
                    self.event("confirm_refused", Some(&key), Some(pct), &format!("{e:?}"));
                    self.status = Status::Refused(
                        refused_key("denied").arg("why", format!("confirm refused: {e:?}")),
                    );
                }
            },
            Stage::ConfirmAuto { req, shown: true } => match self.gate.confirm_auto(&req, g) {
                Ok(()) => {
                    self.presses.note(at);
                    self.event("mode", None, None, "auto");
                    self.status = Status::None;
                }
                Err(e) => {
                    self.event("confirm_refused", None, None, &format!("{e:?}"));
                    self.status = Status::Refused(
                        refused_key("denied").arg("why", format!("confirm refused: {e:?}")),
                    );
                }
            },
            other => self.stage = other,
        }
    }

    // ---- the tick -------------------------------------------------------

    /// The run gate: the first click of a run needs the D-064/D-065 first-
    /// click verdict (with F10) on a combat screen, or, for a popup, the
    /// D-073 popup-dismiss anchor (one click per anchor); later clicks only
    /// the same game process. Any other process, or an unknown one, is the
    /// first click again.
    fn run_gate(&self, run: &RunGate, screen: Screen) -> Result<(), ()> {
        let Some(id) = run.identity else {
            return Err(());
        };
        // The overlay's followed process must be the one in front (the
        // Actuator binds the foreground window's process on its own).
        if self.host.window().map(|w| w.pid) != Ok(id.0) {
            return Err(());
        }
        if self.started == Some(id) {
            // later clicks: the same game, and in combat still the watched
            // slot's own battle
            return if screen == Screen::Combat && !run.party_ok {
                Err(())
            } else {
                Ok(())
            };
        }
        match screen {
            Screen::Combat if run.first_click_ok => Ok(()),
            Screen::Popup
                if run
                    .popup_anchor
                    .is_some_and(|a| self.popup_spent != Some(a)) =>
            {
                Ok(())
            }
            _ => Err(()),
        }
    }

    /// Records which route the click that was just sent used, so that it
    /// cannot be used twice.
    fn note_route(&mut self, screen: Screen) {
        let run = self.last_run;
        let Some(id) = run.identity else { return };
        if self.started == Some(id) {
            return;
        }
        match screen {
            Screen::Combat if run.first_click_ok => self.started = Some(id),
            Screen::Popup => self.popup_spent = run.popup_anchor,
            _ => {}
        }
    }

    /// One poll (about every 100 ms, overlay thread). Computes the pending
    /// click, shows what is wrong or what would happen, and, live, drives
    /// the gate to at most one click.
    pub fn tick(&mut self, run: &RunGate) {
        if self.flags.mode == ActMode::Off {
            return;
        }
        let now = Instant::now();
        self.last_run = *run;
        if self.stop.is_stopped() || self.gate.mode() == AssistMode::Stopped {
            self.drop_stage();
            self.consent.revoke();
            if !matches!(self.status, Status::Refused(ref m) if m.key.as_ref() == "act-refused-stopped")
            {
                self.event("stopped", None, None, "emergency stop latched");
            }
            self.status = Status::Refused(refused_key("stopped"));
            return;
        }
        if !run.service_alive {
            // no hook thread: no confirm key, no stop key, no mouse hook
            self.drop_stage();
            self.consent.revoke();
            self.status = Status::Refused(refused_key("safety-service"));
            return;
        }
        // Live: single step once, then auto only if asked (and confirmed).
        if self.flags.mode == ActMode::Live && !self.live_mode(run) {
            return;
        }
        let Some(offer) = self.offer.clone() else {
            return;
        };
        if self.watch.current() != Some(offer.legal.version()) {
            // another observation was stamped (a new decision is coming)
            self.offer = None;
            self.drop_stage();
            return;
        }
        // soft-refusal retry with a fresh observation
        // (review A2 of PR #86): only after a NEW screen read, captured after
        // the soft refusal, that still shows the offer's screen (and
        // sub-screen); without one the old decision waits and is not
        // re-stamped with a fresh observation. A new advice record comes
        // through `offer` instead and resets all of this.
        if let Some(t) = self.retry_at
            && now >= t
        {
            let fresh = self.last_read.is_some_and(|(screen, sub, at)| {
                self.retry_floor.is_some_and(|floor| at > floor)
                    && screen == offer.screen
                    && sub == offer.ctx.sub
            });
            if !fresh {
                return;
            }
            self.retry_at = None;
            self.retry_floor = None;
            self.drop_stage();
            self.refresh();
            return;
        }
        let key_of = |this: &Self, o: &Offer| {
            let req = ClickRequest {
                legal: &o.legal,
                ctx: &o.ctx,
                advice_pct: None,
            };
            this.actuator.pending_step(&req)
        };
        let Some(pending) = key_of(self, &offer) else {
            let why = try_build(&offer.legal, &offer.ctx)
                .err()
                .unwrap_or("no click for this action");
            self.log_once(
                format!("noplan:{}:{why}", offer.legal.version().seq()),
                |l| {
                    l.event(
                        "no_plan",
                        Some(offer.legal.version()),
                        &offer.label,
                        None,
                        None,
                        None,
                        None,
                        why,
                    );
                },
            );
            self.status = Status::Refused(refused_key("empty-plan"));
            return;
        };
        let key = pending.badge_key.clone();
        let pct = offer.pct_for(&key);
        // A skill (or move) that is already selected on screen is not
        // clicked again: what the game does with a second click on it
        // (deselect or keep) is unmeasured.
        if pending.index == 0
            && offer.screen == Screen::Combat
            && (key.starts_with("ui.skill_") || key == "ui.move")
            && offer.selected_slot.is_some()
        {
            self.log_once(format!("sel:{}:{key}", offer.legal.version().seq()), |l| {
                l.event(
                    "refused",
                    Some(offer.legal.version()),
                    &offer.label,
                    Some(&key),
                    pct,
                    None,
                    None,
                    "selection-on-screen",
                );
            });
            self.status = Status::Refused(refused_key("selection-on-screen"));
            return;
        }
        let req = ClickRequest {
            legal: &offer.legal,
            ctx: &offer.ctx,
            advice_pct: pct,
        };
        match self.flags.mode {
            ActMode::DryRun => self.tick_dry(&offer, &req, &key, pct),
            ActMode::Live => self.tick_live(&offer, &key, pct, run, now),
            ActMode::Off => {}
        }
    }

    fn tick_dry(&mut self, offer: &Offer, req: &ClickRequest<'_>, key: &str, pct: Option<u8>) {
        match self.actuator.preview(req, Some(self.profile)) {
            Ok(p) => {
                let blockers: Vec<&'static str> = p.blockers.iter().map(refusal_name).collect();
                let sig = format!(
                    "would:{}:{key}:{:?}:{}:{pct:?}",
                    offer.legal.version().seq(),
                    p.point,
                    blockers.join("+")
                );
                self.log_once(sig, |l| {
                    l.event(
                        "preview",
                        Some(offer.legal.version()),
                        &offer.label,
                        Some(key),
                        pct,
                        Some((p.index, p.total)),
                        Some(p.point),
                        &blockers.join("+"),
                    );
                });
                self.status = Status::Would {
                    preview: p,
                    pct,
                    blockers,
                };
            }
            Err(r) => {
                let name = refusal_name(&r);
                self.log_once(
                    format!("dryref:{}:{key}:{name}", offer.legal.version().seq()),
                    |l| {
                        l.event(
                            "preview_refused",
                            Some(offer.legal.version()),
                            &offer.label,
                            Some(key),
                            pct,
                            None,
                            None,
                            &format!("{name}: {r}"),
                        );
                    },
                );
                self.status = Status::Refused(refused_message(&r));
            }
        }
    }

    /// Single step (once) and, when asked, the auto-play request. Returns
    /// false while the gate is not in a mode that can act.
    fn live_mode(&mut self, run: &RunGate) -> bool {
        match self.gate.mode() {
            AssistMode::Advice => {
                if self.entered {
                    // it was in single step before and fell back (a stop, a
                    // lost precondition): never move it again by ourselves
                    self.status = Status::Refused(refused_key("stopped"));
                    return false;
                }
                match self.gate.cycle_mode() {
                    ModeChange::Changed(AssistMode::SingleStep) => {
                        self.entered = true;
                        self.event("mode", None, None, "single-step");
                    }
                    ModeChange::Changed(_) | ModeChange::NeedsConfirm(_) => {}
                    ModeChange::Refused(m) => {
                        // not ready yet (hooks, heartbeat, slot written):
                        // try again next poll
                        self.status =
                            Status::Refused(refused_key("denied").arg("why", format!("{m:?}")));
                        return false;
                    }
                }
                self.gate.mode() != AssistMode::Advice
            }
            AssistMode::SingleStep => {
                self.entered = true;
                if self.flags.auto
                    && !self.auto_asked
                    && run.hud_visible
                    && matches!(self.stage, Stage::Idle)
                {
                    self.auto_asked = true;
                    if let ModeChange::NeedsConfirm(req) = self.gate.cycle_mode() {
                        self.stage = Stage::ConfirmAuto { req, shown: false };
                        self.status = Status::ConfirmAuto;
                    }
                }
                true
            }
            AssistMode::Auto => {
                self.entered = true;
                true
            }
            AssistMode::Stopped => false,
        }
    }

    fn tick_live(
        &mut self,
        offer: &Offer,
        key: &str,
        pct: Option<u8>,
        run: &RunGate,
        now: Instant,
    ) {
        // A confirmation is waiting (or auto-play is being asked for): wait
        // for the user's F9 until it expires, then ask again.
        match &self.stage {
            Stage::Confirm { req, .. } | Stage::ConfirmAuto { req, .. } => {
                if Instant::now() > req.expires() {
                    self.event("confirm_expired", Some(key), pct, "timeout");
                    self.stage = Stage::Idle;
                }
                return;
            }
            Stage::Idle => {}
        }
        let Some(pct) = pct else {
            self.status = Status::Refused(refused_message(&Refusal::NoAdviceNumber));
            return;
        };
        if self.run_gate(run, offer.screen).is_err() {
            self.log_once(format!("run:{}", offer.legal.version().seq()), |l| {
                l.event(
                    "refused",
                    Some(offer.legal.version()),
                    &offer.label,
                    Some(key),
                    Some(pct),
                    None,
                    None,
                    "run-gate",
                );
            });
            self.status = Status::Refused(refused_key("run-gate"));
            return;
        }
        let req = ClickRequest {
            legal: &offer.legal,
            ctx: &offer.ctx,
            advice_pct: Some(pct),
        };
        // Everything the Actuator can check without sending: the hard
        // refusals are reasons, the badge must be established before a
        // request is made (a user's mouse or a rate wait may still be open:
        // the click re-checks them).
        let p = match self.actuator.preview(&req, self.gate.designated_slot()) {
            Ok(p) => p,
            Err(r) => {
                self.log_once(
                    format!(
                        "liveref:{}:{key}:{}",
                        offer.legal.version().seq(),
                        refusal_name(&r)
                    ),
                    |l| {
                        l.event(
                            "refused",
                            Some(offer.legal.version()),
                            &offer.label,
                            Some(key),
                            Some(pct),
                            None,
                            None,
                            &format!("{}: {r}", refusal_name(&r)),
                        );
                    },
                );
                self.status = Status::Refused(refused_message(&r));
                return;
            }
        };
        let badge_open = p.blockers.iter().find(|b| {
            matches!(
                b,
                Refusal::NoBadge
                    | Refusal::BadgeStale
                    | Refusal::BadgeNumberMismatch
                    | Refusal::BadgeDwell
                    | Refusal::NoAdviceNumber
            )
        });
        if let Some(b) = badge_open {
            // the badge is drawn first; wait for it
            self.status = Status::Refused(refused_message(b));
            return;
        }
        // Only combat skill/move/pass can run without a confirm; for those
        // the click itself re-checks the user and the rate, so ask for the
        // permit only when nothing is open, or the permit (and the
        // observation) would be burnt by a wait.
        if !p.blockers.is_empty() && !self.needs_confirm(&offer.legal) {
            self.status = Status::Refused(refused_message(&p.blockers[0]));
            return;
        }
        match self.gate.propose(&offer.legal) {
            GateDecision::Deny(m) => {
                self.status = Status::Refused(refused_key("denied").arg("why", format!("{m:?}")));
            }
            GateDecision::NeedsConfirm(req) => {
                self.event("confirm_asked", Some(key), Some(pct), "");
                self.stage = Stage::Confirm {
                    req,
                    shown: false,
                    key: key.to_string(),
                    pct,
                };
                self.status = Status::Confirm {
                    target: key.to_string(),
                    pct,
                };
            }
            GateDecision::Allow(permit) => {
                self.perform(permit, key, pct);
            }
        }
        let _ = now;
    }

    /// Whether the gate's policy makes `legal` wait for a hardware confirm
    /// (everything except tier-1 combat skill/move/pass).
    fn needs_confirm(&self, legal: &LegalAction) -> bool {
        let a = legal.action();
        a.typed_kind()
            .is_none_or(|k| !k.auto_eligible(legal.phase()) || k.is_irreversible())
            || self.gate.mode() != AssistMode::Auto
    }

    /// Sends the one click the permit allows.
    fn perform(&mut self, permit: Permit, key: &str, pct: u8) {
        let Some(offer) = self.offer.clone() else {
            return;
        };
        let Some(kind) = offer.legal.action().typed_kind() else {
            return;
        };
        let version = offer.legal.version();
        // The consent of exactly this click: the run gate was checked by the
        // caller (`tick_live`) and the permit exists.
        self.consent.authorize(kind, key, version, Instant::now());
        let req = ClickRequest {
            legal: &offer.legal,
            ctx: &offer.ctx,
            advice_pct: Some(pct),
        };
        let res = self.actuator.perform(&self.gate, permit, &req);
        self.consent.revoke();
        match res {
            Ok(rep) => {
                self.clicks += 1;
                self.retries = 0;
                if let Some(l) = &self.log {
                    l.event(
                        "click",
                        Some(version),
                        &offer.label,
                        Some(&rep.badge_key),
                        Some(pct),
                        Some((rep.index, rep.total)),
                        Some(rep.point),
                        "",
                    );
                }
                self.status = Status::Clicked {
                    target: rep.badge_key,
                    index: rep.index + 1,
                    total: rep.total,
                };
                // the decision is spent: the next one comes with the next
                // observation
                self.offer = None;
                self.last_input = None;
                self.note_route(offer.screen);
            }
            Err(r) => {
                let soft = !matches!(
                    r,
                    Refusal::SendFailed(_)
                        | Refusal::TooManyAnomalies
                        | Refusal::Stopped
                        | Refusal::StopFile
                        | Refusal::ProfileZero
                        | Refusal::NoSlot
                );
                self.event(
                    "refused",
                    Some(key),
                    Some(pct),
                    &format!("{}: {r}", refusal_name(&r)),
                );
                self.status = Status::Refused(refused_message(&r));
                if soft && self.retries < MAX_SOFT_RETRIES {
                    self.retries += 1;
                    self.retry_at = Some(Instant::now() + RETRY_AFTER);
                    self.retry_floor = Some(Instant::now());
                }
            }
        }
    }

    // ---- HUD ------------------------------------------------------------

    /// The HUD lines for the current status (at most two), each key starting
    /// with `act-`.
    pub fn notes(&self) -> Vec<Message> {
        let mut v = Vec::new();
        let pill = match self.flags.mode {
            ActMode::DryRun => Some("act-mode-dry-run"),
            ActMode::Live => Some(match self.gate.mode() {
                AssistMode::SingleStep => "act-mode-single-step",
                AssistMode::Auto => "act-mode-auto",
                _ => "act-mode-waiting",
            }),
            ActMode::Off => None,
        };
        match &self.status {
            Status::None => {}
            Status::Would {
                preview: p,
                pct,
                blockers,
            } => {
                v.push(
                    Message::new("act-would-click")
                        .arg("target", p.badge_key.clone())
                        .arg("x", p.point.0)
                        .arg("y", p.point.1)
                        .arg("pct", pct.map_or("-".to_string(), |p| p.to_string()))
                        .arg("index", p.index + 1)
                        .arg("total", p.total),
                );
                if let Some(b) = blockers.first() {
                    v.push(refused_key(b));
                }
            }
            Status::Refused(m) => v.push(m.clone()),
            Status::Confirm { target, pct } => v.push(
                Message::new("act-confirm")
                    .arg("target", target.clone())
                    .arg("pct", *pct),
            ),
            Status::ConfirmAuto => v.push(Message::new("act-confirm-auto")),
            Status::Clicked {
                target,
                index,
                total,
            } => v.push(
                Message::new("act-clicked")
                    .arg("target", target.clone())
                    .arg("index", *index)
                    .arg("total", *total),
            ),
        }
        if let Some(p) = pill {
            v.insert(0, Message::new(p));
        }
        v
    }

    /// Whether a confirmation request is waiting for its text to be shown.
    pub fn confirm_pending(&self) -> bool {
        matches!(
            self.stage,
            Stage::Confirm { shown: false, .. } | Stage::ConfirmAuto { shown: false, .. }
        )
    }

    /// The current observation of the offer, if any (tests, logging).
    pub fn offered(&self) -> Option<(&LegalAction, &str)> {
        self.offer.as_ref().map(|o| (&o.legal, o.label.as_str()))
    }
}

/// Compact text of an action for the log: `kind` plus its parameters.
fn action_text(a: &Action) -> String {
    use dd_core::ParamValue;
    if a.params.is_empty() {
        return a.kind.clone();
    }
    let p: Vec<String> = a
        .params
        .iter()
        .map(|(k, v)| match v {
            ParamValue::Int(i) => format!("{k}={i}"),
            ParamValue::Str(s) => format!("{k}={s}"),
        })
        .collect();
    format!("{} {}", a.kind, p.join(" "))
}

#[cfg(any(test, feature = "test-support"))]
pub mod testing;
#[cfg(test)]
mod tests;
