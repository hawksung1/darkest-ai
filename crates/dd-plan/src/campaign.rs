//! Campaign module: mode limits (the clock), the clear predicates and the
//! module stub. `campaign` never produces a click (planner.md 5.5); it will
//! produce a `Plan` that constrains `town` and `prep` (not in S0).

use dd_core::Action;
use dd_data::outofcombat::OocDomain;
use dd_sim::mode::ModeClocks;

use crate::{ModuleId, PlanDecision, PlanModule, Resolved, Unresolved, WorldView, stub_gate};

/// Hard difficulty modes with campaign limits (D-057: Butcher's Circus is
/// excluded; Stygian and Bloodmoon are the two modes with week/death clocks).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mode {
    /// Stygian difficulty.
    Stygian,
    /// Bloodmoon (needs the Crimson Court DLC).
    Bloodmoon,
}

/// Where a [`Limits`] value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitSource {
    /// Read from the install's mode rules (`new_game_plus_week_limit`,
    /// `new_game_plus_hero_death_limit`), through `dd_sim::mode::ModeClocks`.
    GameData,
    /// The wiki numbers of design/planner.md section 6.2 (Stygian 86 weeks and
    /// 12 deaths, Bloodmoon 100 and 16). **[unverified]** against the data
    /// (planner.md open question 10); use only when the data are not loaded
    /// and say so in the output.
    WikiUnverified,
}

/// Week and hero-death limits of a mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Campaign week limit.
    pub week_limit: u32,
    /// Hero-death limit.
    pub death_limit: u32,
    /// Whether reaching the limit already fails (`week >= week_limit`), as
    /// opposed to exceeding it. **[unverified]**: the wiki says "fail at week
    /// 86 or 12 hero deaths"; the exact boundary is not read from data.
    /// Named switch, default `true`.
    pub fail_on_reaching: bool,
    /// Provenance.
    pub source: LimitSource,
}

impl Limits {
    /// Limits from the install's mode rules. `MissingInput` when the data
    /// lack either number (never filled from the wiki table silently).
    pub fn from_mode_clocks(c: ModeClocks) -> Resolved<Self> {
        Ok(Self {
            week_limit: c.week_limit.ok_or(Unresolved::MissingInput("week_limit"))?,
            death_limit: c
                .hero_death_limit
                .ok_or(Unresolved::MissingInput("hero_death_limit"))?,
            fail_on_reaching: true,
            source: LimitSource::GameData,
        })
    }

    /// The wiki numbers, labelled [`LimitSource::WikiUnverified`].
    pub fn wiki_unverified(mode: Mode) -> Self {
        let (week_limit, death_limit) = match mode {
            Mode::Stygian => (86, 12),
            Mode::Bloodmoon => (100, 16),
        };
        Self {
            week_limit,
            death_limit,
            fail_on_reaching: true,
            source: LimitSource::WikiUnverified,
        }
    }
}

/// Why a campaign is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailReason {
    /// The week limit was reached or passed.
    WeekLimit,
    /// The hero-death limit was reached or passed.
    DeathLimit,
}

/// Calendar counters; `None` = not read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Clock {
    /// Current week.
    pub week: Option<u32>,
    /// Heroes lost so far in this campaign.
    pub hero_deaths: Option<u32>,
}

/// Result of checking a [`Clock`] against [`Limits`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockStatus {
    /// Still inside both limits; the remaining slack (limit minus current).
    Within {
        /// `week_limit - week`.
        weeks_left: u32,
        /// `death_limit - hero_deaths`.
        deaths_left: u32,
    },
    /// A limit is breached.
    Failed(FailReason),
}

impl Limits {
    fn week_breached(&self, week: u32) -> bool {
        if self.fail_on_reaching {
            week >= self.week_limit
        } else {
            week > self.week_limit
        }
    }

    fn death_breached(&self, deaths: u32) -> bool {
        if self.fail_on_reaching {
            deaths >= self.death_limit
        } else {
            deaths > self.death_limit
        }
    }
}

impl Clock {
    /// Checks the counters. A known breach is decisive even when the other
    /// counter is unknown; "within" needs both counters.
    pub fn status(&self, limits: &Limits) -> Resolved<ClockStatus> {
        if let Some(w) = self.week
            && limits.week_breached(w)
        {
            return Ok(ClockStatus::Failed(FailReason::WeekLimit));
        }
        if let Some(d) = self.hero_deaths
            && limits.death_breached(d)
        {
            return Ok(ClockStatus::Failed(FailReason::DeathLimit));
        }
        let week = self.week.ok_or(Unresolved::MissingInput("clock.week"))?;
        let deaths = self
            .hero_deaths
            .ok_or(Unresolved::MissingInput("clock.hero_deaths"))?;
        Ok(ClockStatus::Within {
            weeks_left: limits.week_limit.saturating_sub(week),
            deaths_left: limits.death_limit.saturating_sub(deaths),
        })
    }
}

// ---------------------------------------------------------------------------
// "Clear expedition" (planner.md 6.2): quest goal met and the party back.

/// What is known about an expedition's end.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExpeditionEnd {
    /// Heroes still alive in the party.
    pub heroes_alive: Option<u32>,
    /// The quest goal is met.
    pub goal_met: Option<bool>,
    /// The party is back in the hamlet.
    pub party_returned: Option<bool>,
}

/// Outcome classes of an expedition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpeditionOutcome {
    /// Goal met and party back (retreating after the goal still counts).
    Clear,
    /// Party back without the goal.
    Retreat,
    /// All heroes dead.
    Wipe,
    /// The party has not returned and is not wiped.
    InProgress,
}

/// Classifies an expedition. "No hero died" is **not** required (open
/// question Q1 of planner.md: the proposed definition is goal met and party
/// back). Missing inputs give `Unresolved`, never a guessed class.
pub fn expedition_outcome(e: &ExpeditionEnd) -> Resolved<ExpeditionOutcome> {
    match (e.heroes_alive, e.party_returned) {
        (Some(0), Some(true)) => Err(Unresolved::Unsupported(
            "party returned with no living hero (inputs contradict)",
        )),
        (Some(0), _) => Ok(ExpeditionOutcome::Wipe),
        (_, None) => Err(Unresolved::MissingInput("party_returned")),
        (_, Some(false)) => Ok(ExpeditionOutcome::InProgress),
        (_, Some(true)) => match e.goal_met {
            None => Err(Unresolved::MissingInput("goal_met")),
            Some(true) => Ok(ExpeditionOutcome::Clear),
            Some(false) => Ok(ExpeditionOutcome::Retreat),
        },
    }
}

/// The "clear expedition" predicate: `Ok(true)` for [`ExpeditionOutcome::Clear`],
/// `Ok(false)` for retreat or wipe, `Pending` while the expedition runs.
pub fn is_clear_expedition(e: &ExpeditionEnd) -> Resolved<bool> {
    match expedition_outcome(e)? {
        ExpeditionOutcome::Clear => Ok(true),
        ExpeditionOutcome::Retreat | ExpeditionOutcome::Wipe => Ok(false),
        ExpeditionOutcome::InProgress => Err(Unresolved::Pending("expedition not ended")),
    }
}

// ---------------------------------------------------------------------------
// "Clear campaign": the final Darkest Dungeon quest done before the limits.

/// Whether the final quest (Heart of Darkness) is done, and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinalQuest {
    /// Not completed.
    NotDone,
    /// Completed with the clock reading at completion.
    DoneAt(Clock),
}

/// What is known about the campaign.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CampaignState {
    /// Final quest status (`None` = not read).
    pub final_quest: Option<FinalQuest>,
    /// Clock now.
    pub clock: Clock,
}

/// Campaign outcome classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CampaignOutcome {
    /// Final quest completed inside the limits.
    Cleared,
    /// The limits were breached (before or at completion).
    Failed(FailReason),
    /// Not done and still inside the limits.
    InProgress,
}

/// Classifies the campaign. A completion counts only with its own clock
/// reading inside the limits; the current clock cannot stand in for it.
pub fn campaign_outcome(s: &CampaignState, limits: &Limits) -> Resolved<CampaignOutcome> {
    match s
        .final_quest
        .ok_or(Unresolved::MissingInput("final_quest"))?
    {
        FinalQuest::DoneAt(at) => match at.status(limits)? {
            ClockStatus::Within { .. } => Ok(CampaignOutcome::Cleared),
            ClockStatus::Failed(r) => Ok(CampaignOutcome::Failed(r)),
        },
        FinalQuest::NotDone => match s.clock.status(limits)? {
            ClockStatus::Within { .. } => Ok(CampaignOutcome::InProgress),
            ClockStatus::Failed(r) => Ok(CampaignOutcome::Failed(r)),
        },
    }
}

/// The "clear campaign" predicate: `Ok(true)` cleared, `Ok(false)` failed,
/// `Pending` while it runs.
pub fn is_clear_campaign(s: &CampaignState, limits: &Limits) -> Resolved<bool> {
    match campaign_outcome(s, limits)? {
        CampaignOutcome::Cleared => Ok(true),
        CampaignOutcome::Failed(_) => Ok(false),
        CampaignOutcome::InProgress => Err(Unresolved::Pending("campaign not ended")),
    }
}

/// Stub of the campaign module (no `Plan` yet).
#[derive(Debug, Clone, Copy, Default)]
pub struct CampaignModule;

impl PlanModule for CampaignModule {
    fn id(&self) -> ModuleId {
        ModuleId::Campaign
    }

    fn rank(&self, world: &WorldView, _legal: &[Action]) -> Resolved<PlanDecision> {
        stub_gate(
            ModuleId::Campaign,
            world,
            &[
                ("mode", world.mode.is_some()),
                ("clock.week", world.clock.week.is_some()),
                ("clock.hero_deaths", world.clock.hero_deaths.is_some()),
            ],
            &[OocDomain::Campaign],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock(w: u32, d: u32) -> Clock {
        Clock {
            week: Some(w),
            hero_deaths: Some(d),
        }
    }

    #[test]
    fn wiki_limits_match_the_design_and_are_labelled() {
        let s = Limits::wiki_unverified(Mode::Stygian);
        assert_eq!((s.week_limit, s.death_limit), (86, 12));
        let b = Limits::wiki_unverified(Mode::Bloodmoon);
        assert_eq!((b.week_limit, b.death_limit), (100, 16));
        assert_eq!(s.source, LimitSource::WikiUnverified);
        assert!(s.fail_on_reaching && b.fail_on_reaching);
    }

    #[test]
    fn data_limits_need_both_numbers() {
        let ok = Limits::from_mode_clocks(ModeClocks {
            week_limit: Some(86),
            hero_death_limit: Some(12),
        })
        .unwrap();
        assert_eq!(ok.source, LimitSource::GameData);
        assert_eq!(
            Limits::from_mode_clocks(ModeClocks {
                week_limit: Some(86),
                hero_death_limit: None
            }),
            Err(Unresolved::MissingInput("hero_death_limit"))
        );
        assert_eq!(
            Limits::from_mode_clocks(ModeClocks::default()),
            Err(Unresolved::MissingInput("week_limit"))
        );
    }

    #[test]
    fn clock_status_boundaries() {
        let l = Limits::wiki_unverified(Mode::Stygian);
        assert_eq!(
            clock(85, 11).status(&l),
            Ok(ClockStatus::Within {
                weeks_left: 1,
                deaths_left: 1
            })
        );
        assert_eq!(
            clock(86, 0).status(&l),
            Ok(ClockStatus::Failed(FailReason::WeekLimit))
        );
        assert_eq!(
            clock(1, 12).status(&l),
            Ok(ClockStatus::Failed(FailReason::DeathLimit))
        );
        // Switch: failing only when exceeding.
        let l2 = Limits {
            fail_on_reaching: false,
            ..l
        };
        assert!(matches!(
            clock(86, 12).status(&l2),
            Ok(ClockStatus::Within { .. })
        ));
        assert_eq!(
            clock(87, 0).status(&l2),
            Ok(ClockStatus::Failed(FailReason::WeekLimit))
        );
        let b = Limits::wiki_unverified(Mode::Bloodmoon);
        assert!(matches!(
            clock(99, 15).status(&b),
            Ok(ClockStatus::Within { .. })
        ));
        assert_eq!(
            clock(100, 0).status(&b),
            Ok(ClockStatus::Failed(FailReason::WeekLimit))
        );
    }

    #[test]
    fn unknown_counters_are_unresolved_unless_a_breach_is_known() {
        let l = Limits::wiki_unverified(Mode::Stygian);
        let only_week = Clock {
            week: Some(10),
            hero_deaths: None,
        };
        assert_eq!(
            only_week.status(&l),
            Err(Unresolved::MissingInput("clock.hero_deaths"))
        );
        assert_eq!(
            Clock::default().status(&l),
            Err(Unresolved::MissingInput("clock.week"))
        );
        let breach = Clock {
            week: None,
            hero_deaths: Some(13),
        };
        assert_eq!(
            breach.status(&l),
            Ok(ClockStatus::Failed(FailReason::DeathLimit))
        );
    }

    #[test]
    fn expedition_classes() {
        let e = |alive, goal, back| ExpeditionEnd {
            heroes_alive: alive,
            goal_met: goal,
            party_returned: back,
        };
        use ExpeditionOutcome::*;
        assert_eq!(
            expedition_outcome(&e(Some(2), Some(true), Some(true))),
            Ok(Clear)
        );
        // Heroes may have died; still a clear under the proposed definition.
        assert_eq!(
            is_clear_expedition(&e(Some(1), Some(true), Some(true))),
            Ok(true)
        );
        assert_eq!(
            expedition_outcome(&e(Some(3), Some(false), Some(true))),
            Ok(Retreat)
        );
        assert_eq!(
            is_clear_expedition(&e(Some(3), Some(false), Some(true))),
            Ok(false)
        );
        assert_eq!(expedition_outcome(&e(Some(0), None, None)), Ok(Wipe));
        assert_eq!(
            is_clear_expedition(&e(Some(0), Some(true), Some(false))),
            Ok(false)
        );
        assert_eq!(
            expedition_outcome(&e(Some(4), Some(true), Some(false))),
            Ok(InProgress)
        );
        assert_eq!(
            is_clear_expedition(&e(Some(4), Some(true), Some(false))),
            Err(Unresolved::Pending("expedition not ended"))
        );
    }

    #[test]
    fn expedition_missing_inputs_are_never_guessed() {
        let e = ExpeditionEnd::default();
        assert_eq!(
            expedition_outcome(&e),
            Err(Unresolved::MissingInput("party_returned"))
        );
        let back = ExpeditionEnd {
            party_returned: Some(true),
            ..e
        };
        assert_eq!(
            expedition_outcome(&back),
            Err(Unresolved::MissingInput("goal_met"))
        );
        let odd = ExpeditionEnd {
            heroes_alive: Some(0),
            goal_met: Some(true),
            party_returned: Some(true),
        };
        assert!(matches!(
            expedition_outcome(&odd),
            Err(Unresolved::Unsupported(_))
        ));
    }

    #[test]
    fn campaign_clear_and_fail() {
        let l = Limits::wiki_unverified(Mode::Stygian);
        let s = |fq, c| CampaignState {
            final_quest: fq,
            clock: c,
        };
        assert_eq!(
            is_clear_campaign(&s(Some(FinalQuest::DoneAt(clock(60, 5))), clock(61, 5)), &l),
            Ok(true)
        );
        // Done, but its own clock was already past the limit.
        assert_eq!(
            campaign_outcome(&s(Some(FinalQuest::DoneAt(clock(90, 5))), clock(90, 5)), &l),
            Ok(CampaignOutcome::Failed(FailReason::WeekLimit))
        );
        assert_eq!(
            is_clear_campaign(&s(Some(FinalQuest::NotDone), clock(86, 3)), &l),
            Ok(false)
        );
        assert_eq!(
            is_clear_campaign(&s(Some(FinalQuest::NotDone), clock(10, 3)), &l),
            Err(Unresolved::Pending("campaign not ended"))
        );
        // The current clock cannot stand in for the completion clock.
        let no_stamp = FinalQuest::DoneAt(Clock::default());
        assert_eq!(
            campaign_outcome(&s(Some(no_stamp), clock(10, 3)), &l),
            Err(Unresolved::MissingInput("clock.week"))
        );
        assert_eq!(
            campaign_outcome(&s(None, clock(10, 3)), &l),
            Err(Unresolved::MissingInput("final_quest"))
        );
    }

    #[test]
    fn module_stub_never_guesses() {
        let mut w = WorldView::default();
        assert_eq!(
            CampaignModule.rank(&w, &[]),
            Err(Unresolved::MissingInput("mode"))
        );
        w.mode = Some(Mode::Stygian);
        w.clock = clock(1, 0);
        assert_eq!(
            CampaignModule.rank(&w, &[]),
            Err(Unresolved::MissingInput("data_loaded"))
        );
        w.data_loaded = Some(Default::default());
        assert_eq!(
            CampaignModule.rank(&w, &[]),
            Err(Unresolved::MissingData(OocDomain::Campaign))
        );
        w.data_loaded = Some([OocDomain::Campaign].into());
        assert_eq!(
            CampaignModule.rank(&w, &[]),
            Err(Unresolved::NotImplemented(ModuleId::Campaign))
        );
    }
}
