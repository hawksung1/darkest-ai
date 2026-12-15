//! The hamlet loop: what to do, in what order, from the moment the game
//! arrives in town (after an expedition, after a retreat, or at the first town
//! of a new game) until the party embarks (spec `docs/spec/economy-play.md`
//! 3.2, investor correction 2026-12-14: the AI must run the whole town loop
//! by itself).
//!
//! Pure decision logic. No I/O, no click path, no input code: the output is a
//! list of [`TownOp`]s (an [`Action`] with its [`ActionKind`], target,
//! percent, reason and confirm flag) that the actuator (`dd-act`) executes
//! later. Every op leaves through [`dd_core::enforce_legal`]
//! (CLAUDE.md rule 2; one choke point, `emit`).
//!
//! # The state machine
//! The machine has **no hidden cursor**. Its state is the pair (step,
//! [`StepState`]) and it is re-derived on every call of [`plan_visit`] from a
//! fresh [`TownSnapshot`] of the live game. A step is *complete* when its
//! postcondition already holds in that snapshot, so a lost click, a user
//! action or a restart can never desynchronise it, and the same snapshot
//! always gives the same answer (deterministic: every ranking below is seeded
//! by [`TownConfig::seed`] / [`PrepConfig::seed`]). Steps, in order:
//!
//! | # | [`Step`] | Ops (kind) | Source of the choice |
//! |---|---|---|---|
//! | 1 | `DismissPopups` | `dialog_choice` close / next / ok | fixed map from the popup kind (no choice is ever picked for the player) |
//! | 2 | `CollectLoot` | `dialog_choice take_all`; inspects gold + heirlooms | fixed; read-only otherwise |
//! | 3 | `Heal` | `treat` | `town::plan` restricted to treatments, gold less the provisions reserve |
//! | 4 | `Upgrades` | `upgrade` | `town::plan` restricted to upgrades, [`TownLoopConfig::upgrade_priority`] tiers |
//! | 5 | `Roster` | `recruit`, (`dismiss_hero`) | party-fill rule, then `town::plan` restricted to recruit (+ dismiss only when allowed and paired) |
//! | 6 | `Trinkets` | `equip` | stash trinkets of the committed prep plan |
//! | 7 | `ChooseQuest` | `navigate prep`, `choose_quest` | `prep::plan`, quest with the largest summed plan probability |
//! | 8 | `ChooseParty` | `set_party` | best plan of that quest, minimum party size and stress guard |
//! | 9 | `Provisions` | `provision` | provision plan of that plan, never above the wallet |
//! | 10 | `Embark` | `embark` | only when the selection equals the plan |
//!
//! Each step has explicit preconditions read from the snapshot. A
//! precondition that is `None` (not read) **refuses** the step with a named
//! [`Unresolved`] and a named precondition (rule 3): nothing is guessed, no
//! default is filled in. A refused step is *required* (the loop halts there)
//! or *optional* (steps 2 to 6; the loop continues without it when
//! [`TownLoopConfig::skip_refused_optional`] is true, the default, and lists
//! it in [`VisitPlan::degraded`]; skipping only ever means spending nothing).
//!
//! # Money
//! Provisions come first: the cost of the committed plan's provisions is
//! reserved before any treatment or upgrade is ranked (an expedition without
//! light is worse than unrelieved stress; a policy placeholder, [unverified]),
//! so steps 3 and 4 can never take the provisions' gold. Steps 3 and 4 also
//! keep [`TownLoopConfig::gold_reserve`] and
//! [`PrepConfig::gold_reserve`](crate::prep::PrepConfig::gold_reserve) (the
//! provisioning budget is the wallet less the latter, so spending it earlier
//! would starve step 9). When the reserve cannot be computed (the prep inputs
//! are unread) steps 3 and 4 refuse: they would otherwise spend unknown money.
//! Step 9 additionally keeps the cart within the wallet itself, because
//! `provision_plan` subtracts only the prep reserve from its budget, not the
//! units already in the cart: step 9 buys at most
//! `gold - prep reserve - cart cost`. **[unverified]** That formula assumes
//! the gold read from the game is *gross* (the cart is not yet deducted from
//! it); if the game shows the wallet net of the cart, the cart cost is
//! subtracted twice (the loop under-buys, never overspends). See
//! `docs/design/town-loop.md` section 3 and experiment E-TOWN-1.
//!
//! # Confirmation
//! [`TownOp::auto_tier_eligible`] is `true` only when the action is in the
//! reversible auto tier of D-083 ([`Action::reversible_auto_eligible`]):
//! `choose_quest`, `set_party` and `equip`. Treatments, upgrades, recruits,
//! dismissals, provisions, embark, every popup choice and the `navigate` to
//! the prep screen are never eligible and always need the hardware confirm.
//! **`true` is only eligibility**: whether an eligible press is made without
//! the confirm is decided by the dd-ui policy (the user's opt-in) and by the
//! dd-act gate, never by this module, so a consumer must not read
//! `auto_tier_eligible == false` as "press without confirm" nor `true` as
//! "skip the confirm". This module widens nothing: the flag only reports what
//! `dd-core` already says.
//!
//! # Ops are raw actions
//! A [`TownOp`] carries a raw [`Action`] chosen against the snapshot it was
//! planned from. It is not a permit: `dd-act` must re-legalize every op
//! against a fresh observation (`enforce_legal` again, screen and popup
//! re-read) immediately before pressing, and discard the op when the state
//! moved. The `enforce_legal` check here is the planner's exit (rule 2), not
//! the click layer's.
//!
//! # Dismissal and the game's confirm popup
//! With [`TownLoopConfig::allow_dismiss`] the dismissal press opens the game's
//! own "dismiss?" confirmation. That popup is a yes/no question
//! ([`PopupKind::Confirm`]), which step 1 refuses by design (no rule answers a
//! question for the player), so the visit **halts there** and a human decides.
//! Dismissals stay off by default for the same reason.
//!
//! # Percents
//! Never a calibrated probability. [`PercentKind`] says what a number is:
//! `Forced` (the only sensible press, a sequencing fact, 100), `RuleUncalibrated`
//! (a `town::plan` entry percent: rule weights, uncalibrated) or
//! `PlanUncalibrated` (probability that the committed prep plan is the best
//! candidate under the same uncertain rule weights; not a per-button percent).
//!
//! # Not modelled here (kept as named refusals or notes, never guessed)
//! Hero HP (no field, no action; whether the hamlet restores it by itself is
//! not in the repo docs), buying trinkets at the Nomad Wagon (no stock or
//! price read and no `spend` mapping for trinkets), the Resolve gate of a
//! building level, the campaign readiness gate of the spec (EC9: "ready /
//! farm first"), and anything in [`crate::town::UNMODELLED`].
//!
//! Reason keys (`reason`) are message keys with an English default catalog to
//! be added to the dd-ui catalogs (CLAUDE.md i18n); they are stable ids, not
//! text.

use std::cell::OnceCell;
use std::collections::BTreeMap;

use dd_core::{Action, ActionKind, ParamValue, Phase, RankedAction, Screen, enforce_legal};

use crate::party::PARTY_SIZE_MAX;
use crate::plan_live::LiveInputs;
use crate::prep::{self, PrepConfig, PrepInput};
use crate::town::{self, HeroStatus, RecruitOffer, TownConfig, TownInput, TownOutput, done_action};
use crate::{Resolved, Unresolved, WorldView};

/// Reason keys of the ops.
pub mod reason {
    /// Close, continue or acknowledge a popup.
    pub const POPUP: &str = "town-loop-popup-dismiss";
    /// Take everything from the loot window.
    pub const LOOT: &str = "town-loop-loot-take-all";
    /// Treatment chosen by the town rule ranking.
    pub const HEAL: &str = "town-loop-heal-rule";
    /// Upgrade chosen by the town rule ranking.
    pub const UPGRADE: &str = "town-loop-upgrade-rule";
    /// Recruit chosen by the town rule ranking.
    pub const RECRUIT: &str = "town-loop-recruit-rule";
    /// Recruit forced because too few heroes are available.
    pub const FILL_PARTY: &str = "town-loop-fill-party";
    /// Dismiss paired with a recruit in the best plan.
    pub const DISMISS_PAIR: &str = "town-loop-dismiss-pair";
    /// Equip a stash trinket from the committed plan.
    pub const EQUIP: &str = "town-loop-equip-plan";
    /// Open the preparation screen.
    pub const OPEN_PREP: &str = "town-loop-open-prep";
    /// Pick the quest of the committed plan.
    pub const QUEST: &str = "town-loop-quest-plan";
    /// Put a hero of the committed plan in its slot.
    pub const PARTY: &str = "town-loop-party-plan";
    /// Buy provisions of the committed plan.
    pub const PROVISION: &str = "town-loop-provision-plan";
    /// Embark with the selection equal to the plan.
    pub const EMBARK: &str = "town-loop-embark";
}

// ---------------------------------------------------------------------------
// Inputs

/// Why the game is in town now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrival {
    /// The first town of a new campaign: the roster and the gold are what the
    /// game starts with and are read live (nothing is assumed about them).
    NewGame,
    /// An expedition just ended.
    AfterExpedition(ExpeditionEnd),
}

/// How the expedition that just ended finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpeditionEnd {
    /// The quest was completed.
    Cleared,
    /// The party retreated (loot kept, no quest reward).
    Retreated,
    /// The expedition was abandoned.
    Abandoned,
    /// Every hero died.
    PartyWiped,
}

/// The kind of popup on screen, as the screen reader names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopupKind {
    /// A tutorial popup with a close button (D-073).
    Tutorial,
    /// An expedition result screen.
    Result,
    /// A hero level-up notice.
    LevelUp,
    /// A plain notice with one OK button.
    Info,
    /// The loot window.
    Loot,
    /// A yes/no question.
    Confirm,
    /// A popup with several choices.
    Choice,
    /// Seen, but not recognised.
    Unknown,
}

/// Whether a popup is open. `None` in the snapshot = not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopupState {
    /// No popup.
    Clear,
    /// A popup of this kind.
    Open(PopupKind),
}

/// The estate before the expedition, to report what came back. Optional: only
/// a report, no step depends on it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WalletBefore {
    /// Gold before the expedition.
    pub gold: u64,
    /// Heirlooms before, by kind.
    pub heirlooms: BTreeMap<String, u64>,
}

/// What came back (signed, because loot can also be spent on the way).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReturnedLoot {
    /// Gold now minus gold before.
    pub gold: i64,
    /// Heirlooms now minus before, by kind (kinds with no change omitted).
    pub heirlooms: BTreeMap<String, i64>,
}

/// One snapshot of the live game for the town loop. Every `Option` is "not
/// read" (rule 3).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TownSnapshot {
    /// Why we are in town.
    pub arrival: Option<Arrival>,
    /// The recognised screen.
    pub screen: Option<Screen>,
    /// Popup state.
    pub popup: Option<PopupState>,
    /// World snapshot (gold, roster size, quests on offer, loaded data).
    pub world: WorldView,
    /// `town` input.
    pub town: TownInput,
    /// `prep` input.
    pub prep: PrepInput,
    /// Estate before the expedition (report only).
    pub wallet_before: Option<WalletBefore>,
}

impl TownSnapshot {
    /// Builds a snapshot from the converted live inputs of
    /// [`crate::plan_live::build`].
    pub fn from_live(
        live: &LiveInputs,
        arrival: Option<Arrival>,
        screen: Option<Screen>,
        popup: Option<PopupState>,
    ) -> Self {
        Self {
            arrival,
            screen,
            popup,
            world: live.world.clone(),
            town: live.town.clone(),
            prep: live.prep.clone(),
            wallet_before: None,
        }
    }
}

/// Switches and numbers of the loop. **Placeholders, [unverified]** where
/// they are numbers: the caller owns them.
#[derive(Debug, Clone, PartialEq)]
pub struct TownLoopConfig {
    /// Ranking configuration of steps 3 to 5.
    pub town: TownConfig,
    /// Ranking configuration of steps 6 to 10.
    pub prep: PrepConfig,
    /// Gold kept back from steps 3 and 4 on top of the provisions and of
    /// `prep.gold_reserve` (which both steps keep too).
    pub gold_reserve: u64,
    /// Heroes that must be available (idle) before the loop stops recruiting
    /// to fill the party, and the smallest party it will embark.
    pub min_party_size: usize,
    /// Highest stress a party hero may have at embark. `None` = no limit (no
    /// number is invented).
    pub max_party_stress: Option<u16>,
    /// Whether step 5 may dismiss a hero at all (only as the first half of a
    /// dismiss-then-recruit pair of the best plan). Off by default: dismissing
    /// is permanent. The game asks its own yes/no confirmation after the
    /// dismiss press; step 1 refuses such a popup, so the visit halts there for
    /// a human (see the module docs).
    pub allow_dismiss: bool,
    /// Continue past a refused optional step (steps 2 to 6). Spends nothing.
    pub skip_refused_optional: bool,
    /// Building ids in value order, tier by tier (spec: stage coach and
    /// barracks first, then blacksmith and guild, then abbey, ...). Step 4
    /// only considers the first tier that has a legal upgrade, so gold and
    /// heirlooms are saved for it rather than spent on a lower tier. Empty =
    /// no tiers, `town::plan` alone orders the upgrades. The ids are the
    /// caller's data (the game's internal ids are not read here).
    pub upgrade_priority: Vec<Vec<String>>,
}

impl Default for TownLoopConfig {
    fn default() -> Self {
        Self {
            town: TownConfig::default(),
            prep: PrepConfig::default(),
            gold_reserve: 0,
            min_party_size: PARTY_SIZE_MAX,
            max_party_stress: None,
            allow_dismiss: false,
            skip_refused_optional: true,
            upgrade_priority: Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// Outputs

/// A step of the loop, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Step {
    /// 1: dismiss popups, result screens, level-up notices.
    DismissPopups,
    /// 2: collect loot, inspect what came back.
    CollectLoot,
    /// 3: stress relief, disease and quirk treatment.
    Heal,
    /// 4: hamlet building upgrades.
    Upgrades,
    /// 5: recruit (dismiss only per rules).
    Roster,
    /// 6: equip trinkets.
    Trinkets,
    /// 7: pick the quest.
    ChooseQuest,
    /// 8: choose the party.
    ChooseParty,
    /// 9: buy provisions.
    Provisions,
    /// 10: embark.
    Embark,
}

impl Step {
    /// All steps in order.
    pub const ALL: [Step; 10] = [
        Step::DismissPopups,
        Step::CollectLoot,
        Step::Heal,
        Step::Upgrades,
        Step::Roster,
        Step::Trinkets,
        Step::ChooseQuest,
        Step::ChooseParty,
        Step::Provisions,
        Step::Embark,
    ];

    /// 1-based number.
    pub fn number(self) -> u8 {
        self as u8 + 1
    }

    /// Stable log name.
    pub fn name(self) -> &'static str {
        match self {
            Step::DismissPopups => "dismiss_popups",
            Step::CollectLoot => "collect_loot",
            Step::Heal => "heal",
            Step::Upgrades => "upgrades",
            Step::Roster => "roster",
            Step::Trinkets => "trinkets",
            Step::ChooseQuest => "choose_quest",
            Step::ChooseParty => "choose_party",
            Step::Provisions => "provisions",
            Step::Embark => "embark",
        }
    }

    /// A refusal of a required step halts the loop; a refusal of an optional
    /// step only skips it (see [`TownLoopConfig::skip_refused_optional`]).
    pub fn required(self) -> bool {
        match self {
            Step::DismissPopups
            | Step::ChooseQuest
            | Step::ChooseParty
            | Step::Provisions
            | Step::Embark => true,
            Step::CollectLoot | Step::Heal | Step::Upgrades | Step::Roster | Step::Trinkets => {
                false
            }
        }
    }
}

/// What a percent means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PercentKind {
    /// The only sensible press at this point; a sequencing fact, not a
    /// probability.
    Forced,
    /// A `town::plan` entry: rule weights, uncalibrated.
    RuleUncalibrated,
    /// Probability that the committed prep plan is the best candidate under
    /// the uncertain rule weights, uncalibrated; not a per-button percent.
    PlanUncalibrated,
}

/// One operation for the actuator.
#[derive(Debug, Clone, PartialEq)]
pub struct TownOp {
    /// The step it belongs to.
    pub step: Step,
    /// Its typed kind.
    pub kind: ActionKind,
    /// The action (what `enforce_legal` checked).
    pub action: Action,
    /// What it acts on, as stable `key=value` pairs (log text, not a click
    /// coordinate).
    pub target: String,
    /// Whole percent, see [`PercentKind`].
    pub percent: u32,
    /// What the percent means.
    pub percent_kind: PercentKind,
    /// Reason key, see [`reason`].
    pub reason: &'static str,
    /// The action is in the reversible auto tier of `dd-core` (D-083). This is
    /// *eligibility only*: `false` means the press always needs the hardware
    /// confirm; `true` does not skip it, the dd-ui policy (the user's opt-in)
    /// and the dd-act gate decide that. Never read `false` as "press without
    /// confirm".
    pub auto_tier_eligible: bool,
    /// The screen the op is performed on.
    pub requires_screen: Screen,
}

/// A step that was not carried out, with the named reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refusal {
    /// The step.
    pub step: Step,
    /// Why (same vocabulary as the other planner modules).
    pub reason: Unresolved,
    /// The precondition that failed, by name.
    pub precondition: &'static str,
}

/// State of one step in a [`VisitPlan`].
#[derive(Debug, Clone, PartialEq)]
pub enum StepState {
    /// Press this now.
    Ready(TownOp),
    /// The postcondition already holds (the text says why).
    Complete(&'static str),
    /// The step does not apply here (the text says why).
    NotApplicable(&'static str),
    /// A precondition is unknown or false.
    Refused(Refusal),
    /// An earlier step has not finished.
    Waiting(Step),
}

/// One step with its state.
#[derive(Debug, Clone, PartialEq)]
pub struct StepPlan {
    /// The step.
    pub step: Step,
    /// Its state.
    pub state: StepState,
    /// Parts of the step that are refused by design whatever the state (for
    /// example buying trinkets), so the report lists them every visit.
    pub also_refused: Vec<Refusal>,
}

/// What the machine says now.
#[derive(Debug, Clone, PartialEq)]
pub enum Next<'a> {
    /// Press this.
    Op(&'a TownOp),
    /// A required step is refused: do nothing, show "n/a" with the reason.
    Halted(&'a Refusal),
}

/// The ordered state of the whole loop for one snapshot.
#[derive(Debug, Clone, PartialEq)]
pub struct VisitPlan {
    /// Why we are in town.
    pub arrival: Option<Arrival>,
    /// All ten steps in order.
    pub steps: Vec<StepPlan>,
    /// The step that decides what happens now.
    pub current: Step,
    /// Optional steps that were refused and skipped.
    pub degraded: Vec<Refusal>,
    /// What came back, when the estate before the expedition was given.
    pub returned: Option<ReturnedLoot>,
    /// What [`VisitPlan::next`] reports if `current` were ever neither Ready
    /// nor Refused (cannot happen by construction).
    fallback: Refusal,
}

impl VisitPlan {
    /// The next press, or the refusal that halts the loop.
    pub fn next(&self) -> Next<'_> {
        match self.steps.iter().find(|s| s.step == self.current) {
            Some(StepPlan {
                state: StepState::Ready(op),
                ..
            }) => Next::Op(op),
            Some(StepPlan {
                state: StepState::Refused(r),
                ..
            }) => Next::Halted(r),
            // `current` is a Ready or Refused step by construction
            // ([`plan_visit`]); anything else is a halt, never a press.
            _ => Next::Halted(&self.fallback),
        }
    }
}

// ---------------------------------------------------------------------------
// Evaluation

fn refuse(step: Step, reason: Unresolved, precondition: &'static str) -> StepState {
    StepState::Refused(Refusal {
        step,
        reason,
        precondition,
    })
}

/// The name of an unread input, for `precondition`.
fn named(reason: Unresolved) -> &'static str {
    match reason {
        Unresolved::MissingInput(n) => n,
        Unresolved::MissingData(_) => "data_loaded",
        _ => "plan",
    }
}

fn str_param<'a>(a: &'a Action, k: &str) -> Option<&'a str> {
    match a.params.get(k) {
        Some(ParamValue::Str(s)) => Some(s.as_str()),
        _ => None,
    }
}

/// `key=value` pairs of an action, in key order.
fn target_of(a: &Action) -> String {
    a.params
        .iter()
        .map(|(k, v)| match v {
            ParamValue::Int(n) => format!("{k}={n}"),
            ParamValue::Str(s) => format!("{k}={s}"),
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn is_legal(action: &Action, legal: &[Action]) -> bool {
    !enforce_legal(vec![RankedAction::new(action.clone(), 1.0)], legal).is_empty()
}

fn percent_of(p: f64) -> u32 {
    if p.is_finite() {
        (p.clamp(0.0, 1.0) * 100.0).round() as u32
    } else {
        0
    }
}

/// The quest, plan and trinket status every prep-based step works from.
#[derive(Debug, Clone)]
struct Committed {
    plan: prep::PlanSummary,
    /// Summed probability of all plans of the chosen quest.
    quest_p: f64,
    trinkets: Resolved<()>,
}

/// Which kind of town task a step ranks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    Treat,
    Upgrade,
    Roster,
}

/// The recruit offers the party-fill rule and the heal guard may count: a
/// legal `recruit` action with a read, finite class need. One definition, so
/// the two never disagree about how many heroes a recruit could add.
struct FillOffers<'o> {
    /// `(class need, offer id)` of the usable offers.
    ranked: Vec<(f64, &'o str)>,
    /// A legal offer whose class need is not read (it cannot be ranked).
    unread: bool,
}

struct Eval<'a> {
    snap: &'a TownSnapshot,
    cfg: &'a TownLoopConfig,
    legal: &'a [Action],
    committed: OnceCell<Resolved<Committed>>,
}

impl<'a> Eval<'a> {
    fn screen(&self) -> Option<Screen> {
        self.snap.screen
    }

    /// The single exit of every op (rule 2): `enforce_legal` decides.
    fn emit(
        &self,
        step: Step,
        action: Action,
        percent: u32,
        percent_kind: PercentKind,
        reason: &'static str,
        screen: Screen,
    ) -> StepState {
        let Some(kind) = action.typed_kind() else {
            return refuse(
                step,
                Unresolved::Unsupported("action kind is not a known kind"),
                "action_kind",
            );
        };
        if !is_legal(&action, self.legal) {
            return refuse(step, Unresolved::NoLegalAction, "action_legal");
        }
        StepState::Ready(TownOp {
            step,
            kind,
            target: target_of(&action),
            auto_tier_eligible: action.reversible_auto_eligible(Phase::Town),
            action,
            percent,
            percent_kind,
            reason,
            requires_screen: screen,
        })
    }

    fn committed(&self) -> &Resolved<Committed> {
        self.committed.get_or_init(|| {
            let out = prep::plan(
                &self.snap.world,
                &self.snap.prep,
                &self.cfg.prep,
                self.legal,
            )
            .map_err(|e| self.name_unread_hero(e))?;
            let sel = self
                .snap
                .prep
                .selection
                .as_ref()
                .ok_or(Unresolved::MissingInput("selection"))?;
            // Probability per quest, in order of first appearance (the plans
            // are sorted best first, so a tie keeps the better plan's quest).
            let mut sums: Vec<(&str, f64)> = Vec::new();
            for p in &out.plans {
                match sums.iter_mut().find(|(q, _)| *q == p.quest) {
                    Some((_, s)) => *s += p.p,
                    None => sums.push((p.quest.as_str(), p.p)),
                }
            }
            // A quest already chosen on screen is kept (no flip-flopping while
            // the cart or the equipment changes the ranking).
            let kept = sel
                .quest
                .as_deref()
                .and_then(|q| sums.iter().find(|(s, _)| *s == q).copied());
            let (quest, quest_p) = match kept {
                Some(k) => k,
                None => sums
                    .iter()
                    .copied()
                    .reduce(|a, b| if b.1 > a.1 { b } else { a })
                    .ok_or(Unresolved::NoLegalAction)?,
            };
            let plan = out
                .plans
                .iter()
                .find(|p| p.quest == quest)
                .cloned()
                .ok_or(Unresolved::NoLegalAction)?;
            Ok(Committed {
                plan,
                quest_p,
                trinkets: out.trinkets,
            })
        })
    }

    /// `prep::plan` answers `NoLegalAction` when no hero could be proven
    /// eligible. When no hero has all its fields read, say which field is
    /// unread instead (a named precondition, rule 3).
    fn name_unread_hero(&self, e: Unresolved) -> Unresolved {
        if e != Unresolved::NoLegalAction {
            return e;
        }
        let heroes = &self.snap.prep.heroes;
        let first_unread = |h: &crate::party::HeroInfo| -> Option<&'static str> {
            if h.in_treatment.is_none() {
                Some("hero.in_treatment")
            } else if h.level.is_none() {
                Some("hero.level")
            } else if h.class.is_none() {
                Some("hero.class")
            } else if h.stress.is_none() {
                Some("hero.stress")
            } else if h.equipped.is_none() {
                Some("hero.equipped")
            } else if h.skill_launch_masks.is_none() {
                Some("hero.skill_launch_masks")
            } else {
                None
            }
        };
        if !heroes.is_empty()
            && heroes.iter().all(|h| first_unread(h).is_some())
            && let Some(n) = heroes.first().and_then(first_unread)
        {
            return Unresolved::MissingInput(n);
        }
        e
    }

    /// Gold the provisions of the committed plan will need.
    fn provision_reserve(&self) -> Resolved<u64> {
        self.committed()
            .as_ref()
            .map(|c| c.plan.provision.total_cost)
            .map_err(|e| *e)
    }

    /// `Some(state)` when the step cannot run on this screen.
    fn hamlet_gate(&self, step: Step) -> Option<StepState> {
        match self.screen() {
            Some(Screen::Town) => None,
            Some(Screen::Prep) => Some(StepState::NotApplicable("already on the prep screen")),
            Some(_) => Some(refuse(
                step,
                Unresolved::WrongPhase("screen is not the hamlet"),
                "screen",
            )),
            None => Some(refuse(step, Unresolved::MissingInput("screen"), "screen")),
        }
    }

    fn prep_gate(&self, step: Step) -> Option<StepState> {
        match self.screen() {
            Some(Screen::Prep) => None,
            Some(_) => Some(refuse(
                step,
                Unresolved::WrongPhase("screen is not the prep screen"),
                "screen",
            )),
            None => Some(refuse(step, Unresolved::MissingInput("screen"), "screen")),
        }
    }

    // ---- step 1 ---------------------------------------------------------

    fn dismiss_popups(&self) -> StepState {
        let step = Step::DismissPopups;
        if self.snap.arrival.is_none() {
            return refuse(step, Unresolved::MissingInput("arrival"), "arrival");
        }
        let Some(screen) = self.screen() else {
            return refuse(step, Unresolved::MissingInput("screen"), "screen");
        };
        if !matches!(screen, Screen::Town | Screen::Prep | Screen::Popup) {
            return refuse(
                step,
                Unresolved::WrongPhase("screen is not a hamlet screen"),
                "screen",
            );
        }
        let Some(popup) = self.snap.popup else {
            return refuse(step, Unresolved::MissingInput("popup_state"), "popup_state");
        };
        let button = match popup {
            PopupState::Clear => {
                return if screen == Screen::Popup {
                    // Two readings disagree: no press (planner.md 3.1).
                    refuse(
                        step,
                        Unresolved::Pending("screen reads popup but no popup is open"),
                        "popup_state",
                    )
                } else {
                    StepState::Complete("no popup is open")
                };
            }
            PopupState::Open(_) if screen != Screen::Popup => {
                return refuse(
                    step,
                    Unresolved::Pending("a popup is open but the screen is not popup"),
                    "popup_state",
                );
            }
            // The loot window belongs to step 2.
            PopupState::Open(PopupKind::Loot) => {
                return StepState::Complete("the loot window is handled in step 2");
            }
            PopupState::Open(PopupKind::Tutorial) => "close",
            PopupState::Open(PopupKind::Result) => "next",
            PopupState::Open(PopupKind::LevelUp | PopupKind::Info) => "ok",
            PopupState::Open(PopupKind::Confirm | PopupKind::Choice) => {
                return refuse(
                    step,
                    Unresolved::Unsupported("popup needs a decision no rule makes"),
                    "popup_kind",
                );
            }
            PopupState::Open(PopupKind::Unknown) => {
                return refuse(
                    step,
                    Unresolved::Unsupported("popup kind not recognised"),
                    "popup_kind",
                );
            }
        };
        self.emit(
            step,
            Action::new(ActionKind::DialogChoice.name()).with("button", button),
            100,
            PercentKind::Forced,
            reason::POPUP,
            Screen::Popup,
        )
    }

    // ---- step 2 ---------------------------------------------------------

    fn collect_loot(&self) -> StepState {
        let step = Step::CollectLoot;
        if self.snap.popup == Some(PopupState::Open(PopupKind::Loot)) {
            // Take everything only after a cleared quest. A loot window after
            // any other ending (or on a new game) is unexpected: no rule
            // presses it for the player.
            match self.snap.arrival {
                Some(Arrival::AfterExpedition(ExpeditionEnd::Cleared)) => {}
                None => return refuse(step, Unresolved::MissingInput("arrival"), "arrival"),
                Some(_) => {
                    return refuse(
                        step,
                        Unresolved::Unsupported(
                            "a loot window is taken only after a cleared expedition",
                        ),
                        "arrival",
                    );
                }
            }
            return self.emit(
                step,
                Action::new(ActionKind::DialogChoice.name()).with("button", "take_all"),
                100,
                PercentKind::Forced,
                reason::LOOT,
                Screen::Popup,
            );
        }
        if self.snap.arrival == Some(Arrival::NewGame) {
            return StepState::NotApplicable("new game: no expedition has returned");
        }
        if self.snap.world.gold.is_none() {
            return refuse(step, Unresolved::MissingInput("gold"), "gold");
        }
        if self.snap.town.heirlooms.is_none() {
            return refuse(step, Unresolved::MissingInput("heirlooms"), "heirlooms");
        }
        StepState::Complete("gold and heirlooms are read")
    }

    // ---- steps 3 to 5 ---------------------------------------------------

    /// The town input of one step: the tables of the other kinds are emptied
    /// so that `town::plan` (whose plans mix kinds: a treatment plus every
    /// affordable upgrade and recruit) ranks only this step's kind. Every
    /// table is checked as read first, in the order of `town::plan`, so an
    /// unread table is a refusal here and never an "empty" one.
    fn scoped_input(&self, keep: Scope, tier: Option<&[String]>) -> Resolved<TownInput> {
        let t = &self.snap.town;
        let buildings = t
            .buildings
            .as_ref()
            .ok_or(Unresolved::MissingInput("buildings"))?;
        let tree = t
            .tree
            .as_ref()
            .ok_or(Unresolved::MissingInput("upgrade_tree"))?;
        let offers = t
            .offers
            .as_ref()
            .ok_or(Unresolved::MissingInput("recruit_offers"))?;
        t.quirk_rules
            .as_ref()
            .ok_or(Unresolved::MissingInput("quirk_rules"))?;
        t.roster_cap.ok_or(Unresolved::MissingInput("roster_cap"))?;
        let mut input = t.clone();
        if keep != Scope::Treat {
            input.buildings = Some(Vec::new());
        } else {
            input.buildings = Some(buildings.clone());
        }
        input.tree = Some(if keep == Scope::Upgrade {
            let mut t = tree.clone();
            if let Some(tier) = tier {
                t.offers.retain(|o| tier.contains(&o.building));
            }
            t
        } else {
            crate::economy::UpgradeTree {
                offers: Vec::new(),
                purchased: tree.purchased.clone(),
            }
        });
        input.offers = Some(if keep == Scope::Roster {
            offers.clone()
        } else {
            Vec::new()
        });
        Ok(input)
    }

    /// Runs `town::plan` over `scoped` (plus the internal hold entry, which is
    /// never emitted) with the reserve `reserve`.
    fn town_rank(
        &self,
        keep: Scope,
        tier: Option<&[String]>,
        scoped: Vec<Action>,
        reserve: u64,
    ) -> Resolved<TownOutput> {
        let input = self.scoped_input(keep, tier)?;
        let mut legal = scoped;
        legal.push(done_action());
        let mut cfg = self.cfg.town;
        cfg.gold_reserve = self
            .cfg
            .gold_reserve
            .saturating_add(self.cfg.prep.gold_reserve)
            .saturating_add(reserve);
        town::plan(&self.snap.world, &input, &cfg, &legal)
    }

    fn fill_offers<'o>(&self, offers: &'o [RecruitOffer]) -> FillOffers<'o> {
        let mut out = FillOffers {
            ranked: Vec::new(),
            unread: false,
        };
        for o in offers {
            if !is_legal(&town::recruit_action(&o.id), self.legal) {
                continue;
            }
            match o.class_need {
                Some(n) if n.is_finite() => out.ranked.push((n, o.id.as_str())),
                _ => out.unread = true,
            }
        }
        out
    }

    fn legal_of(&self, kinds: &[ActionKind]) -> Vec<Action> {
        self.legal
            .iter()
            .filter(|a| a.typed_kind().is_some_and(|k| kinds.contains(&k)))
            .cloned()
            .collect()
    }

    /// The top entry of a town ranking as a step state.
    fn step_from_town(
        &self,
        step: Step,
        out: Resolved<TownOutput>,
        why_key: &'static str,
        none_text: &'static str,
    ) -> StepState {
        let out = match out {
            Ok(o) => o,
            Err(e) => return refuse(step, e, named(e)),
        };
        let top = &out.entries[0];
        if top.task.action == done_action() {
            return StepState::Complete(none_text);
        }
        if top.task.action.typed_kind() == Some(ActionKind::DismissHero) {
            // `town::plan` only ever starts a plan with a dismissal as the
            // first half of a dismiss-then-recruit pair whose every task is
            // legal (a dismissal is never a fill item and a pair is dropped
            // unless its recruit is legal; its own tests pin that). The loop
            // relies on that guarantee instead of re-deriving it, and its
            // test `a_dismissal_is_never_pressed_when_its_recruit_is_not_legal`
            // fails if it ever breaks.
            return self.emit(
                step,
                top.task.action.clone(),
                top.percent,
                PercentKind::RuleUncalibrated,
                reason::DISMISS_PAIR,
                Screen::Town,
            );
        }
        self.emit(
            step,
            top.task.action.clone(),
            top.percent,
            PercentKind::RuleUncalibrated,
            why_key,
            Screen::Town,
        )
    }

    fn heal(&self) -> StepState {
        let step = Step::Heal;
        if let Some(s) = self.hamlet_gate(step) {
            return s;
        }
        if let Err(e) = self.scoped_input(Scope::Treat, None) {
            return refuse(step, e, named(e));
        }
        let scoped = self.legal_of(&[ActionKind::Treat]);
        if scoped.is_empty() {
            return StepState::Complete("no treatment is offered");
        }
        // A treated hero is away for the next expedition: never treat when
        // that would leave fewer heroes than the minimum party size, even
        // counting every recruit the roster could still take.
        let t = &self.snap.town;
        let mut idle = 0usize;
        for h in &t.heroes {
            match h.status {
                None => {
                    return refuse(step, Unresolved::MissingInput("hero.status"), "hero.status");
                }
                Some(HeroStatus::Idle) => idle += 1,
                Some(_) => {}
            }
        }
        // Only recruits the party-fill rule could actually take count: legal
        // and with a read class need, up to the roster cap.
        let recruitable = match (t.offers.as_ref(), t.roster_cap) {
            (Some(o), Some(cap)) => self
                .fill_offers(o)
                .ranked
                .len()
                .min((cap as usize).saturating_sub(t.heroes.len())),
            // Tables unread: `scoped_input` above names them.
            _ => 0,
        };
        if idle.saturating_sub(1) + recruitable < self.cfg.min_party_size {
            return StepState::Complete(
                "a treatment would leave fewer heroes than the minimum party size",
            );
        }
        let reserve = match self.provision_reserve() {
            Ok(r) => r,
            Err(e) => {
                return refuse(step, e, "provision_reserve");
            }
        };
        self.step_from_town(
            step,
            self.town_rank(Scope::Treat, None, scoped, reserve),
            reason::HEAL,
            "doing nothing ranks first (uncalibrated rule weights)",
        )
    }

    fn upgrades(&self) -> StepState {
        let step = Step::Upgrades;
        if let Some(s) = self.hamlet_gate(step) {
            return s;
        }
        if let Err(e) = self.scoped_input(Scope::Upgrade, None) {
            return refuse(step, e, named(e));
        }
        let ups = self.legal_of(&[ActionKind::Upgrade]);
        if ups.is_empty() {
            return StepState::Complete("no upgrade is offered");
        }
        // The first tier that has a legal upgrade decides; lower tiers wait.
        let in_tier = |a: &Action, tier: &[String]| {
            str_param(a, "building").is_some_and(|b| tier.iter().any(|t| t == b))
        };
        let tier: Option<&[String]> = self
            .cfg
            .upgrade_priority
            .iter()
            .find(|tier| ups.iter().any(|a| in_tier(a, tier)))
            .map(Vec::as_slice);
        let scoped: Vec<Action> = match tier {
            Some(t) => ups.iter().filter(|a| in_tier(a, t)).cloned().collect(),
            None => ups,
        };
        let reserve = match self.provision_reserve() {
            Ok(r) => r,
            Err(e) => {
                return refuse(step, e, "provision_reserve");
            }
        };
        self.step_from_town(
            step,
            self.town_rank(Scope::Upgrade, tier, scoped, reserve),
            reason::UPGRADE,
            "no affordable upgrade of the first tier: saving (uncalibrated rule weights)",
        )
    }

    fn roster(&self) -> StepState {
        let step = Step::Roster;
        if let Some(s) = self.hamlet_gate(step) {
            return s;
        }
        let t = &self.snap.town;
        let mut idle = 0usize;
        for h in &t.heroes {
            match h.status {
                None => {
                    return refuse(step, Unresolved::MissingInput("hero.status"), "hero.status");
                }
                Some(HeroStatus::Idle) => idle += 1,
                Some(_) => {}
            }
        }
        let Some(offers) = t.offers.as_ref() else {
            return refuse(
                step,
                Unresolved::MissingInput("recruit_offers"),
                "recruit_offers",
            );
        };
        let Some(cap) = t.roster_cap else {
            return refuse(step, Unresolved::MissingInput("roster_cap"), "roster_cap");
        };
        let room = (t.heroes.len() as u64) < u64::from(cap);
        if idle < self.cfg.min_party_size && room && !offers.is_empty() {
            // Too few heroes to field a party: take the best offered class.
            let fill = self.fill_offers(offers);
            // A legal offer that cannot be ranked could be the best one:
            // choosing among the others would be a guess (rule 3).
            if fill.unread {
                return refuse(
                    step,
                    Unresolved::MissingInput("offer.class_need"),
                    "offer.class_need",
                );
            }
            let mut best: Option<(f64, &str)> = None;
            for (n, id) in fill.ranked {
                if best.is_none_or(|(b, _)| n > b) {
                    best = Some((n, id));
                }
            }
            return match best {
                // Filling the party is needed, but *which* class is a rule
                // ranking by the class need, not a sequencing fact: the
                // percent is an uncalibrated rule number, never a probability.
                Some((_, id)) => self.emit(
                    step,
                    town::recruit_action(id),
                    100,
                    PercentKind::RuleUncalibrated,
                    reason::FILL_PARTY,
                    Screen::Town,
                ),
                None => refuse(step, Unresolved::NoLegalAction, "action_legal"),
            };
        }
        let kinds: &[ActionKind] = if self.cfg.allow_dismiss {
            &[ActionKind::Recruit, ActionKind::DismissHero]
        } else {
            &[ActionKind::Recruit]
        };
        let scoped = self.legal_of(kinds);
        if scoped.is_empty() {
            return StepState::Complete("no recruit is offered");
        }
        // Recruits are free: no provisions reserve is needed.
        self.step_from_town(
            step,
            self.town_rank(Scope::Roster, None, scoped, 0),
            reason::RECRUIT,
            "doing nothing ranks first (uncalibrated rule weights)",
        )
    }

    // ---- steps 6 to 10 --------------------------------------------------

    fn trinkets(&self) -> StepState {
        let step = Step::Trinkets;
        if !matches!(self.screen(), Some(Screen::Town | Screen::Prep)) {
            return match self.screen() {
                None => refuse(step, Unresolved::MissingInput("screen"), "screen"),
                Some(_) => refuse(
                    step,
                    Unresolved::WrongPhase("screen is not the hamlet or the prep screen"),
                    "screen",
                ),
            };
        }
        let c = match self.committed() {
            Ok(c) => c,
            Err(e) => return refuse(step, *e, "prep_plan"),
        };
        if let Some((hero, trinket)) = c.plan.equips.first() {
            let screen = self.screen().unwrap_or(Screen::Town);
            return self.emit(
                step,
                Action::new(ActionKind::Equip.name())
                    .with("hero", hero.as_str())
                    .with("trinket", trinket.as_str()),
                percent_of(c.plan.p),
                PercentKind::PlanUncalibrated,
                reason::EQUIP,
                screen,
            );
        }
        match c.trinkets {
            Ok(()) => StepState::Complete("no trinket to equip"),
            Err(e) => refuse(step, e, "trinket_effects"),
        }
    }

    fn choose_quest(&self) -> StepState {
        let step = Step::ChooseQuest;
        if self.screen() == Some(Screen::Town) {
            // The hamlet's embark/prepare button opens the preparation
            // screen; only when a prep plan exists (otherwise the next screen
            // could not be used anyway).
            if let Err(e) = self.committed() {
                return refuse(step, *e, "prep_plan");
            }
            return self.emit(
                step,
                done_action(),
                100,
                PercentKind::Forced,
                reason::OPEN_PREP,
                Screen::Town,
            );
        }
        if let Some(s) = self.prep_gate(step) {
            return s;
        }
        let c = match self.committed() {
            Ok(c) => c,
            Err(e) => return refuse(step, *e, "prep_plan"),
        };
        let selected = self
            .snap
            .prep
            .selection
            .as_ref()
            .and_then(|s| s.quest.as_deref());
        if selected == Some(c.plan.quest.as_str()) {
            return StepState::Complete("the planned quest is chosen");
        }
        self.emit(
            step,
            Action::new(ActionKind::ChooseQuest.name()).with("quest", c.plan.quest.as_str()),
            percent_of(c.quest_p),
            PercentKind::PlanUncalibrated,
            reason::QUEST,
            Screen::Prep,
        )
    }

    fn choose_party(&self) -> StepState {
        let step = Step::ChooseParty;
        if let Some(s) = self.prep_gate(step) {
            return s;
        }
        let c = match self.committed() {
            Ok(c) => c,
            Err(e) => return refuse(step, *e, "prep_plan"),
        };
        let party = &c.plan.party;
        if party.len() < self.cfg.min_party_size {
            return refuse(
                step,
                Unresolved::Pending("the best party is smaller than the minimum party size"),
                "party_size",
            );
        }
        if let Some(max) = self.cfg.max_party_stress {
            for id in party {
                let stress = self
                    .snap
                    .prep
                    .heroes
                    .iter()
                    .find(|h| h.id == *id)
                    .and_then(|h| h.stress);
                match stress {
                    None => {
                        return refuse(
                            step,
                            Unresolved::MissingInput("hero.stress"),
                            "hero.stress",
                        );
                    }
                    Some(s) if s > max => {
                        return refuse(
                            step,
                            Unresolved::Pending("a party hero's stress is above the ceiling"),
                            "party_stress",
                        );
                    }
                    Some(_) => {}
                }
            }
        }
        let Some(sel) = self.snap.prep.selection.as_ref() else {
            return refuse(step, Unresolved::MissingInput("selection"), "selection");
        };
        for (slot, hero) in party.iter().enumerate() {
            if sel.party.get(slot).and_then(|s| s.as_deref()) != Some(hero.as_str()) {
                return self.emit(
                    step,
                    Action::new(ActionKind::SetParty.name())
                        .with("hero", hero.as_str())
                        .with("slot", slot as i64 + 1),
                    percent_of(c.plan.p),
                    PercentKind::PlanUncalibrated,
                    reason::PARTY,
                    Screen::Prep,
                );
            }
        }
        // There is no "clear slot" action: a hero left in a slot beyond the
        // plan cannot be removed, and embark would take the wrong party.
        if sel.party.iter().skip(party.len()).any(Option::is_some) {
            return refuse(
                step,
                Unresolved::Pending("a party slot outside the plan is occupied"),
                "party_slots",
            );
        }
        StepState::Complete("the planned party is in place")
    }

    fn provisions(&self) -> StepState {
        let step = Step::Provisions;
        if let Some(s) = self.prep_gate(step) {
            return s;
        }
        let c = match self.committed() {
            Ok(c) => c,
            Err(e) => return refuse(step, *e, "prep_plan"),
        };
        let p = &self.snap.prep;
        let Some(shop) = p.shop.as_ref() else {
            return refuse(step, Unresolved::MissingInput("shop"), "shop");
        };
        let Some(policy) = p.policy.as_ref() else {
            return refuse(step, Unresolved::MissingInput("policy"), "policy");
        };
        let Some(sel) = p.selection.as_ref() else {
            return refuse(step, Unresolved::MissingInput("selection"), "selection");
        };
        let Some(gold) = self.snap.world.gold else {
            return refuse(step, Unresolved::MissingInput("gold"), "gold");
        };
        // The cart must stay within the wallet whatever the plan says.
        let mut cart_cost = 0u64;
        for (item, n) in &sel.provisions {
            let Some(it) = shop.items.get(item) else {
                return refuse(step, Unresolved::MissingInput("shop.prices"), "shop.prices");
            };
            cart_cost = cart_cost.saturating_add(it.unit_price.saturating_mul(u64::from(*n)));
        }
        if cart_cost > gold {
            return refuse(
                step,
                Unresolved::Unsupported("the cart costs more than the wallet"),
                "cart_cost",
            );
        }
        // The provision plan budgets `gold - prep reserve` and does not know
        // the cart; this step takes both off. [unverified] gross-wallet
        // assumption: see the module docs and E-TOWN-1.
        let avail = gold
            .saturating_sub(self.cfg.prep.gold_reserve)
            .saturating_sub(cart_cost);
        for l in &c.plan.provision.lines {
            let Some(price) = l.unit_price.filter(|p| *p > 0) else {
                continue;
            };
            let count = u64::from(l.buy).min(avail / price);
            if count == 0 {
                continue;
            }
            return self.emit(
                step,
                Action::new(ActionKind::Provision.name())
                    .with("item", l.item.as_str())
                    .with("count", count as i64),
                percent_of(c.plan.p),
                PercentKind::PlanUncalibrated,
                reason::PROVISION,
                Screen::Prep,
            );
        }
        // Nothing more to buy: torches and food must meet the plan.
        for l in &c.plan.provision.lines {
            let critical = l.item == policy.torch_item || l.item == policy.food_item;
            let have = sel.provisions.get(&l.item).copied().unwrap_or(0);
            if critical && have < l.want {
                return refuse(
                    step,
                    Unresolved::Pending("torches or food are short of the plan and not affordable"),
                    "provisions_short",
                );
            }
        }
        StepState::Complete("the cart meets the plan")
    }

    fn embark(&self) -> StepState {
        let step = Step::Embark;
        if let Some(s) = self.prep_gate(step) {
            return s;
        }
        let c = match self.committed() {
            Ok(c) => c,
            Err(e) => return refuse(step, *e, "prep_plan"),
        };
        // Embark never trusts that the earlier steps ran: it re-checks the
        // quest, the party and the cart against the plan itself.
        for earlier in [self.choose_quest(), self.choose_party(), self.provisions()] {
            match earlier {
                StepState::Complete(_) => {}
                StepState::Refused(r) => return refuse(step, r.reason, r.precondition),
                _ => {
                    return refuse(
                        step,
                        Unresolved::Pending("the selection does not match the plan yet"),
                        "selection_matches_plan",
                    );
                }
            }
        }
        self.emit(
            step,
            Action::new(ActionKind::Embark.name()),
            percent_of(c.plan.p),
            PercentKind::PlanUncalibrated,
            reason::EMBARK,
            Screen::Prep,
        )
    }

    fn eval(&self, step: Step) -> StepPlan {
        let state = match step {
            Step::DismissPopups => self.dismiss_popups(),
            Step::CollectLoot => self.collect_loot(),
            Step::Heal => self.heal(),
            Step::Upgrades => self.upgrades(),
            Step::Roster => self.roster(),
            Step::Trinkets => self.trinkets(),
            Step::ChooseQuest => self.choose_quest(),
            Step::ChooseParty => self.choose_party(),
            Step::Provisions => self.provisions(),
            Step::Embark => self.embark(),
        };
        let also_refused = match step {
            Step::Heal => vec![Refusal {
                step,
                reason: Unresolved::Unsupported("hero hp: no field is read and no action buys it"),
                precondition: "hero.hp",
            }],
            Step::Trinkets => vec![Refusal {
                step,
                reason: Unresolved::Unsupported(
                    "buying trinkets: no stock or price is read and no spend mapping exists",
                ),
                precondition: "nomad_wagon.stock",
            }],
            _ => Vec::new(),
        };
        StepPlan {
            step,
            state,
            also_refused,
        }
    }
}

/// What `step` says for this snapshot, **ignoring every earlier step**
/// (diagnostics and tests: the visit decides through [`plan_visit`]).
pub fn evaluate_step(
    snap: &TownSnapshot,
    cfg: &TownLoopConfig,
    legal: &[Action],
    step: Step,
) -> StepPlan {
    Eval {
        snap,
        cfg,
        legal,
        committed: OnceCell::new(),
    }
    .eval(step)
}

fn returned_loot(snap: &TownSnapshot) -> Option<ReturnedLoot> {
    let before = snap.wallet_before.as_ref()?;
    let gold = snap.world.gold?;
    let now = snap.town.heirlooms.as_ref()?;
    let mut heirlooms = BTreeMap::new();
    let kinds: std::collections::BTreeSet<&String> =
        now.keys().chain(before.heirlooms.keys()).collect();
    for k in kinds {
        let d = i64::try_from(now.get(k).copied().unwrap_or(0)).ok()?
            - i64::try_from(before.heirlooms.get(k).copied().unwrap_or(0)).ok()?;
        if d != 0 {
            heirlooms.insert(k.clone(), d);
        }
    }
    Some(ReturnedLoot {
        gold: i64::try_from(gold).ok()? - i64::try_from(before.gold).ok()?,
        heirlooms,
    })
}

/// The state of the whole loop for one snapshot.
///
/// `legal` is the union of the legal actions the caller can reach in this
/// visit (the hamlet's and the preparation screens'); every op is checked
/// against it by `enforce_legal`, and the prep ranking needs its own next
/// steps in it. Steps after the deciding one are
/// [`StepState::Waiting`]: what they would do depends on the state the
/// earlier steps produce, so they are decided on the next snapshot.
pub fn plan_visit(snap: &TownSnapshot, cfg: &TownLoopConfig, legal: &[Action]) -> VisitPlan {
    let eval = Eval {
        snap,
        cfg,
        legal,
        committed: OnceCell::new(),
    };
    let mut steps: Vec<StepPlan> = Vec::with_capacity(Step::ALL.len());
    let mut degraded: Vec<Refusal> = Vec::new();
    let mut current: Option<Step> = None;
    for step in Step::ALL {
        if let Some(on) = current {
            steps.push(StepPlan {
                step,
                state: StepState::Waiting(on),
                also_refused: Vec::new(),
            });
            continue;
        }
        let sp = eval.eval(step);
        match &sp.state {
            StepState::Ready(_) => current = Some(step),
            StepState::Refused(r) => {
                if step.required() || !cfg.skip_refused_optional {
                    current = Some(step);
                } else {
                    degraded.push(*r);
                }
            }
            StepState::Complete(_) | StepState::NotApplicable(_) | StepState::Waiting(_) => {}
        }
        steps.push(sp);
    }
    // Embark is the last step and is only ever Ready or Refused, so a
    // deciding step always exists; the fallback keeps `next` total anyway.
    let current = match current {
        Some(c) => c,
        None => {
            if let Some(last) = steps.last_mut() {
                last.state = refuse(
                    Step::Embark,
                    Unresolved::Pending("no step decides what to press"),
                    "plan",
                );
            }
            Step::Embark
        }
    };
    VisitPlan {
        arrival: snap.arrival,
        steps,
        current,
        degraded,
        returned: returned_loot(snap),
        fallback: Refusal {
            step: current,
            reason: Unresolved::Pending("no step decides what to press"),
            precondition: "plan",
        },
    }
}

/// How a driven visit ended.
#[derive(Debug, Clone, PartialEq)]
pub enum VisitEnd {
    /// The embark op was issued.
    Embarked,
    /// A required step is refused (or an optional one when skipping is off).
    Halted(Refusal),
    /// An op was issued and the snapshot did not change.
    Stalled(Box<TownOp>),
    /// The op limit was reached.
    OpLimit,
}

/// The log of a driven visit.
#[derive(Debug, Clone, PartialEq)]
pub struct VisitLog {
    /// Every op issued, in order.
    pub ops: Vec<TownOp>,
    /// Optional steps skipped at any point of the visit.
    pub degraded: Vec<Refusal>,
    /// How the visit ended.
    pub end: VisitEnd,
}

/// Runs a visit against a state source: plans, issues the next op, lets
/// `apply` carry it out and re-read the snapshot, and repeats until embark, a
/// halt, a stall (the same op twice in a row) or `max_ops`. The ops of the log
/// are the ordered sequence of the visit. `legal_of` builds the legal list
/// from the current snapshot; `apply` stands for the actuator plus the screen
/// reader (a simulator in tests).
pub fn drive_visit(
    cfg: &TownLoopConfig,
    mut snap: TownSnapshot,
    mut legal_of: impl FnMut(&TownSnapshot) -> Vec<Action>,
    mut apply: impl FnMut(&TownOp, &mut TownSnapshot),
    max_ops: usize,
) -> VisitLog {
    let mut log = VisitLog {
        ops: Vec::new(),
        degraded: Vec::new(),
        end: VisitEnd::OpLimit,
    };
    while log.ops.len() < max_ops {
        let legal = legal_of(&snap);
        let visit = plan_visit(&snap, cfg, &legal);
        for d in &visit.degraded {
            if !log.degraded.contains(d) {
                log.degraded.push(*d);
            }
        }
        match visit.next() {
            Next::Halted(r) => {
                log.end = VisitEnd::Halted(*r);
                return log;
            }
            Next::Op(op) => {
                log.ops.push(op.clone());
                let before = snap.clone();
                apply(op, &mut snap);
                if op.kind == ActionKind::Embark {
                    log.end = VisitEnd::Embarked;
                    return log;
                }
                if snap == before {
                    // The press changed nothing: repeating it would loop.
                    log.end = VisitEnd::Stalled(Box::new(op.clone()));
                    return log;
                }
            }
        }
    }
    log
}

/// The loop with its configuration (a thin wrapper for callers that keep the
/// config).
#[derive(Debug, Clone, Default)]
pub struct TownLoop {
    /// Configuration.
    pub config: TownLoopConfig,
}

impl TownLoop {
    /// A loop with this configuration.
    pub fn new(config: TownLoopConfig) -> Self {
        Self { config }
    }

    /// See [`plan_visit`].
    pub fn plan(&self, snap: &TownSnapshot, legal: &[Action]) -> VisitPlan {
        plan_visit(snap, &self.config, legal)
    }
}

#[cfg(test)]
mod tests;
