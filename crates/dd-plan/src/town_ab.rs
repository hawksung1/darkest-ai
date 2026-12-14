//! The two town arms of the campaign A/B (sprint 2 A5 acceptance 3, A4 on the
//! campaign plan): the planner's town module ([`crate::town::plan`], A4) as a
//! [`TownPolicy`], and a rules-only baseline that pays from the same wallet.
//!
//! Why a wallet at all: the planner town trades gold against value, so it
//! needs a price list and an income, and the campaign simulator has neither
//! (ledger row `economy` is `Omitted`). Both arms therefore pay from one
//! **synthetic** economy ([`EconomyRules`]) kept in their own per-run
//! [`TownState`]; the simulator never reads it. Giving only one arm a wallet
//! would make the A/B a statement about the wallet, not the town logic.
//!
//! Everything numeric here is **[unverified]**: the treatment price and
//! relief are the wiki Abbey rows (second-hand, `economy::wiki`), the slot
//! count, the income, the starting gold, the upgrade's price and worth, the
//! hero worth and the recruit worth are invented placeholders, and the
//! utility weights are [`TownWeights::placeholder`]. Nothing is read from a
//! save or from game data. A result from these arms is a statement about the
//! model with those inputs (`docs/research/planner-ab-001.md`).
//!
//! What differs between the arms (and nothing else):
//! - **Rules-only** ([`GoldRulesTown`]): treats the most stressed heroes
//!   (stress above 0) while a slot is free and the wallet covers the price;
//!   never buys an upgrade; recruits the first missing class.
//! - **Planner** ([`PlannerTown`]): asks [`town::plan`] what to press next,
//!   applies the top entry, and asks again until the top entry is "done in
//!   town" (the loop a live driver would run, one confirmed step at a time).
//!   It may skip a treatment that costs more than it is worth, buy the relief
//!   upgrade, recruit, or dismiss.
//!
//! Both arms choose the party with the same rule ([`RulesOnlyTown`]'s), so
//! the A/B isolates the town module. Same-week dispatch of a treated hero and
//! free repeated visits are `Omitted` in the campaign ledger for both arms.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};

use dd_core::{Action, ActionKind, ParamValue};
use dd_sim::rng::Pcg32;

use crate::campaign_sim::{
    CampaignMechanic, CampaignNa, CampaignNaWhy, HeroSlot, RulesOnlyTown, TownCtx, TownPolicy,
    TownRules, TownState, recruit_missing,
};
use crate::economy::{Cost, CostBracket, UpgradeOffer, UpgradeTree, wiki};
use crate::town::{
    self, Activity, ActivityKind, Building, HeroStatus, RecruitOffer, SlotPool, TownConfig,
    TownHero, TownInput,
};
use crate::world::WorldView;
use crate::{Unresolved, quirks};

/// Id of the single stress-relief activity (an Abbey "cloister").
pub const ACTIVITY_ID: &str = "cloister";
/// Id of the single treatment building.
pub const BUILDING_ID: &str = "abbey";
/// Id of the one building upgrade (raises the relief one level).
pub const UPGRADE_ID: &str = "abbey_relief_1";
/// Most town steps one visit may take before the planner arm reports n/a
/// instead of looping (a visit consumes a hero, an offer or the upgrade per
/// step, so a settled town needs far fewer).
pub const MAX_STEPS_PER_VISIT: u32 = 32;

/// The synthetic economy both arms pay from. **Every number is [unverified]**
/// (see the module docs for which are wiki-second-hand and which invented).
#[derive(Debug, Clone, PartialEq)]
pub struct EconomyRules {
    /// Gold at the first visit (invented).
    pub start_gold: u64,
    /// Gold per week since the previous visit (invented; the real income is
    /// loot, which the campaign model does not produce).
    pub weekly_income: u64,
    /// Price column used for every hero (not sourced per hero).
    pub bracket: CostBracket,
    /// Price of one treatment (wiki Abbey tier 0, no discount, for
    /// `bracket`).
    pub price: u64,
    /// Stress removed by one treatment before the upgrade (wiki Abbey tier 0
    /// level 0).
    pub relief_base: u16,
    /// Stress removed after the upgrade (wiki tier 0 level 1).
    pub relief_upgraded: u16,
    /// Treatment slots per visit (invented; the rules-only baseline of the
    /// campaign simulator also uses 2).
    pub slots: u32,
    /// Price of the relief upgrade (invented).
    pub upgrade_cost: u64,
    /// Worth of owning the upgrade in the planner's utility unit (invented).
    pub upgrade_value: f64,
    /// Worth of a hero to the campaign plan in the planner's utility unit
    /// (invented, the same for every hero).
    pub hero_worth: f64,
    /// Worth of a recruit (invented).
    pub recruit_worth: f64,
}

impl EconomyRules {
    /// Wiki Abbey tier-0 price and relief for the Veteran column, 2 slots,
    /// and the invented numbers named in the field docs; `weekly_income` and
    /// `start_gold` are the caller's.
    pub fn placeholder(start_gold: u64, weekly_income: u64) -> Self {
        let bracket = CostBracket::Veteran;
        Self {
            start_gold,
            weekly_income,
            bracket,
            price: wiki::abbey_price(0, 0, bracket).map_or(0, |c| c.gold),
            relief_base: wiki::stress_relief(0, 0).unwrap_or(0),
            relief_upgraded: wiki::stress_relief(0, 1).unwrap_or(0),
            slots: 2,
            upgrade_cost: 3000,
            upgrade_value: 1.0,
            hero_worth: 1.0,
            recruit_worth: 1.0,
        }
    }

    /// Stress one treatment removes now (the upgrade is in `state`).
    pub fn relief(&self, state: &TownState) -> u16 {
        if state.purchased.contains(UPGRADE_ID) {
            self.relief_upgraded
        } else {
            self.relief_base
        }
    }

    /// Credits the wallet for the weeks since the previous visit (the first
    /// visit starts from `start_gold`) and stamps the visit week.
    pub fn credit(&self, state: &mut TownState, week: u32) -> Result<(), CampaignNa> {
        match state.last_visit_week {
            None => state.gold = self.start_gold,
            Some(prev) => {
                let weeks = week
                    .checked_sub(prev)
                    .ok_or(town_na(CampaignNaWhy::Invalid(
                        "the week went backwards between visits",
                    )))?;
                state.gold = state
                    .gold
                    .saturating_add(self.weekly_income.saturating_mul(u64::from(weeks)));
            }
        }
        state.last_visit_week = Some(week);
        Ok(())
    }
}

fn town_na(why: CampaignNaWhy) -> CampaignNa {
    CampaignNa {
        mechanic: CampaignMechanic::TownVisit,
        why,
    }
}

/// Counts of what a policy did over all the runs it played (totals commute,
/// so they do not depend on the thread count). Use a fresh policy per
/// measurement: a second batch on the same policy adds to the first.
#[derive(Debug, Default)]
pub struct TownTally {
    visits: AtomicU64,
    treatments: AtomicU64,
    upgrades: AtomicU64,
    recruits: AtomicU64,
    dismissals: AtomicU64,
    gold_spent: AtomicU64,
    plan_calls: AtomicU64,
}

/// A copy of [`TownTally`] at one moment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TallySnapshot {
    /// Town visits.
    pub visits: u64,
    /// Treatments paid for.
    pub treatments: u64,
    /// Upgrades bought.
    pub upgrades: u64,
    /// Recruits taken.
    pub recruits: u64,
    /// Heroes dismissed.
    pub dismissals: u64,
    /// Gold spent.
    pub gold_spent: u64,
    /// Calls of the planner town module (0 for the rules-only arm).
    pub plan_calls: u64,
}

impl TownTally {
    /// The counts now.
    pub fn snapshot(&self) -> TallySnapshot {
        let g = |a: &AtomicU64| a.load(Ordering::Relaxed);
        TallySnapshot {
            visits: g(&self.visits),
            treatments: g(&self.treatments),
            upgrades: g(&self.upgrades),
            recruits: g(&self.recruits),
            dismissals: g(&self.dismissals),
            gold_spent: g(&self.gold_spent),
            plan_calls: g(&self.plan_calls),
        }
    }

    fn add(a: &AtomicU64, n: u64) {
        a.fetch_add(n, Ordering::Relaxed);
    }
}

/// Spends `price` from the wallet; n/a (never a negative wallet) when it is
/// not covered.
fn pay(state: &mut TownState, price: u64, tally: &TownTally) -> Result<(), CampaignNa> {
    state.gold = state
        .gold
        .checked_sub(price)
        .ok_or(town_na(CampaignNaWhy::Invalid(
            "a town step costs more than the wallet",
        )))?;
    TownTally::add(&tally.gold_spent, price);
    Ok(())
}

fn stress_of(h: &HeroSlot) -> Result<i16, CampaignNa> {
    h.stress
        .ok_or(town_na(CampaignNaWhy::MissingInput("hero.stress")))
}

// ---------------------------------------------------------------------------
// Rules-only arm

/// The rules-only baseline that pays: the most stressed heroes with stress
/// above 0 are treated while a slot is free and the wallet covers the price;
/// no upgrade, no lookahead; recruiting and party choice as
/// [`RulesOnlyTown`].
#[derive(Debug)]
pub struct GoldRulesTown {
    base: RulesOnlyTown,
    /// The synthetic economy.
    pub econ: EconomyRules,
    tally: TownTally,
}

impl GoldRulesTown {
    /// A baseline over `rules` (class order, recruit values, send cap,
    /// recruits per visit; its `treat_*` fields are not used) and `econ`.
    pub fn new(rules: TownRules, econ: EconomyRules) -> Self {
        Self {
            base: RulesOnlyTown { rules },
            econ,
            tally: TownTally::default(),
        }
    }

    /// What it did so far.
    pub fn tally(&self) -> TallySnapshot {
        self.tally.snapshot()
    }
}

impl TownPolicy for GoldRulesTown {
    fn id(&self) -> &str {
        "rules-gold-town-v0"
    }

    fn visit(
        &self,
        ctx: &TownCtx<'_>,
        roster: &mut Vec<HeroSlot>,
        state: &mut TownState,
        _rng: &mut Pcg32,
    ) -> Result<(), CampaignNa> {
        let econ = &self.econ;
        econ.credit(state, ctx.week)?;
        TownTally::add(&self.tally.visits, 1);
        let mut order: Vec<usize> = Vec::with_capacity(roster.len());
        for (i, h) in roster.iter().enumerate() {
            stress_of(h)?;
            order.push(i);
        }
        // Most stressed first, roster order breaks ties.
        order.sort_by(|&a, &b| roster[b].stress.cmp(&roster[a].stress).then(a.cmp(&b)));
        let relief = i16::try_from(econ.relief(state)).unwrap_or(i16::MAX);
        for &i in order.iter().take(econ.slots as usize) {
            let stress = stress_of(&roster[i])?;
            if stress <= 0 {
                // Sorted by stress: everyone after this one is at 0 too.
                break;
            }
            if state.gold < econ.price {
                break;
            }
            pay(state, econ.price, &self.tally)?;
            roster[i].stress = Some((stress - relief).max(0));
            TownTally::add(&self.tally.treatments, 1);
        }
        let added = recruit_missing(&self.base.rules, roster);
        TownTally::add(&self.tally.recruits, added as u64);
        Ok(())
    }

    fn choose_party(
        &self,
        ctx: &TownCtx<'_>,
        roster: &[HeroSlot],
    ) -> Result<Option<Vec<usize>>, CampaignNa> {
        self.base.choose_party(ctx, roster)
    }
}

// ---------------------------------------------------------------------------
// Planner arm

/// The planner's town (A4) as a campaign town policy.
#[derive(Debug)]
pub struct PlannerTown {
    base: RulesOnlyTown,
    /// The synthetic economy.
    pub econ: EconomyRules,
    /// The planner town's ranking configuration (its `seed` is replaced per
    /// visit by a draw from the visit's stream, so runs differ but stay
    /// reproducible).
    pub config: TownConfig,
    tally: TownTally,
}

impl PlannerTown {
    /// A planner town over `rules` (class order, recruit values, send cap,
    /// recruits per visit; party choice is the rules-only one) and `econ`.
    pub fn new(rules: TownRules, econ: EconomyRules, config: TownConfig) -> Self {
        Self {
            base: RulesOnlyTown { rules },
            econ,
            config,
            tally: TownTally::default(),
        }
    }

    /// What it did so far.
    pub fn tally(&self) -> TallySnapshot {
        self.tally.snapshot()
    }

    /// The town module's input for the current roster and wallet.
    fn input(
        &self,
        roster: &[HeroSlot],
        state: &TownState,
        treated: &BTreeSet<String>,
        slots_used: u32,
        offers: &[String],
    ) -> Result<TownInput, CampaignNa> {
        let econ = &self.econ;
        let mut heroes = Vec::with_capacity(roster.len());
        for h in roster {
            let stress = stress_of(h)?;
            heroes.push(TownHero {
                id: h.class.clone(),
                status: Some(if treated.contains(&h.class) {
                    HeroStatus::InTreatment
                } else {
                    HeroStatus::Idle
                }),
                bracket: Some(econ.bracket),
                stress: Some(u16::try_from(stress.max(0)).unwrap_or(0)),
                worth: Some(econ.hero_worth),
                diseases: Some(Vec::new()),
                quirks: Some(Vec::new()),
            });
        }
        let prices = [
            CostBracket::Apprentice,
            CostBracket::Veteran,
            CostBracket::Champion,
        ]
        .into_iter()
        .map(|b| (b, Cost::gold(econ.price)))
        .collect();
        let building = Building {
            id: BUILDING_ID.into(),
            pools: vec![SlotPool {
                id: ACTIVITY_ID.into(),
                total: Some(econ.slots),
                used: Some(slots_used),
            }],
            activities: vec![Activity {
                id: ACTIVITY_ID.into(),
                pool: ACTIVITY_ID.into(),
                kind: ActivityKind::Stress,
                relief: Some(econ.relief(state)),
                prices: Some(prices),
            }],
        };
        Ok(TownInput {
            heroes,
            buildings: Some(vec![building]),
            tree: Some(UpgradeTree {
                offers: vec![UpgradeOffer {
                    id: UPGRADE_ID.into(),
                    building: BUILDING_ID.into(),
                    cost: Some(Cost::gold(econ.upgrade_cost)),
                    value: Some(econ.upgrade_value),
                    requires: Some(Vec::new()),
                }],
                purchased: state.purchased.clone(),
            }),
            offers: Some(
                offers
                    .iter()
                    .map(|c| RecruitOffer {
                        id: c.clone(),
                        class_need: Some(econ.recruit_worth),
                        quirks: Some(Vec::new()),
                    })
                    .collect(),
            ),
            quirk_book: quirks::QuirkBook::new(),
            quirk_rules: Some(quirks::QuirkRules::wiki_unverified()),
            heirlooms: Some(Default::default()),
            roster_cap: Some(self.base.rules.class_order.len() as u32),
        })
    }
}

fn param_str<'a>(a: &'a Action, key: &str) -> Option<&'a str> {
    match a.params.get(key) {
        Some(ParamValue::Str(s)) => Some(s),
        _ => None,
    }
}

/// The campaign-level reading of a planner "no answer".
fn unresolved_na(u: Unresolved) -> CampaignNa {
    town_na(match u {
        Unresolved::MissingInput(f) => CampaignNaWhy::MissingInput(f),
        Unresolved::MissingData(_) => CampaignNaWhy::Unsupported("planner town: data not loaded"),
        Unresolved::WrongPhase(_) => CampaignNaWhy::Unsupported("planner town: wrong phase"),
        Unresolved::Unsupported(w) | Unresolved::Pending(w) => CampaignNaWhy::Unsupported(w),
        Unresolved::NotImplemented(_) => {
            CampaignNaWhy::Unsupported("planner town: module not implemented")
        }
        Unresolved::NoLegalAction => CampaignNaWhy::Unsupported("planner town: no legal action"),
        Unresolved::BadWeights => CampaignNaWhy::Unsupported("planner town: bad weights"),
    })
}

impl TownPolicy for PlannerTown {
    fn id(&self) -> &str {
        "planner-town-a4-v0"
    }

    fn visit(
        &self,
        ctx: &TownCtx<'_>,
        roster: &mut Vec<HeroSlot>,
        state: &mut TownState,
        rng: &mut Pcg32,
    ) -> Result<(), CampaignNa> {
        let econ = &self.econ;
        econ.credit(state, ctx.week)?;
        TownTally::add(&self.tally.visits, 1);
        // The stage coach offers the first missing classes, as many as the
        // rules-only arm may recruit (same supply for both arms).
        let rules = &self.base.rules;
        let mut offers: Vec<String> = rules
            .class_order
            .iter()
            .filter(|c| !roster.iter().any(|h| &h.class == *c))
            .take(rules.recruits_per_visit)
            .cloned()
            .collect();
        let mut treated: BTreeSet<String> = BTreeSet::new();
        let mut slots_used = 0u32;
        let mut cfg = self.config;
        cfg.seed = (u64::from(rng.next_u32()) << 32) | u64::from(rng.next_u32());
        let done = town::done_action();

        for _ in 0..MAX_STEPS_PER_VISIT {
            let input = self.input(roster, state, &treated, slots_used, &offers)?;
            let world = WorldView {
                gold: Some(state.gold),
                roster_size: Some(roster.len() as u32),
                data_loaded: Some(town::REQUIRED_DATA.iter().copied().collect()),
                ..WorldView::default()
            };
            let legal = town::legal_actions(&input, &cfg).map_err(unresolved_na)?;
            let out = town::plan(&world, &input, &cfg, &legal).map_err(unresolved_na)?;
            TownTally::add(&self.tally.plan_calls, 1);
            let top = out
                .entries
                .first()
                .ok_or(town_na(CampaignNaWhy::Unsupported(
                    "planner town: no entry in the decision",
                )))?;
            let action = &top.task.action;
            if *action == done {
                return Ok(());
            }
            match action.typed_kind() {
                Some(ActionKind::Treat) => {
                    let who = param_str(action, "hero").ok_or(town_na(CampaignNaWhy::Invalid(
                        "a treat step without a hero",
                    )))?;
                    let i = roster.iter().position(|h| h.class == who).ok_or(town_na(
                        CampaignNaWhy::Invalid("a treat step names a hero not in the roster"),
                    ))?;
                    let stress = stress_of(&roster[i])?;
                    pay(state, econ.price, &self.tally)?;
                    let relief = i16::try_from(econ.relief(state)).unwrap_or(i16::MAX);
                    roster[i].stress = Some((stress - relief).max(0));
                    treated.insert(who.to_owned());
                    slots_used += 1;
                    TownTally::add(&self.tally.treatments, 1);
                }
                Some(ActionKind::Upgrade) => {
                    let node = param_str(action, "node").ok_or(town_na(CampaignNaWhy::Invalid(
                        "an upgrade step without a node",
                    )))?;
                    if node != UPGRADE_ID {
                        return Err(town_na(CampaignNaWhy::Invalid("an unknown upgrade node")));
                    }
                    pay(state, econ.upgrade_cost, &self.tally)?;
                    state.purchased.insert(node.to_owned());
                    TownTally::add(&self.tally.upgrades, 1);
                }
                Some(ActionKind::Recruit) => {
                    let class = param_str(action, "offer").ok_or(town_na(
                        CampaignNaWhy::Invalid("a recruit step without an offer"),
                    ))?;
                    if !offers.iter().any(|o| o == class) {
                        return Err(town_na(CampaignNaWhy::Invalid(
                            "a recruit step names an offer that is not on the board",
                        )));
                    }
                    offers.retain(|o| o != class);
                    roster.push(HeroSlot {
                        class: class.to_owned(),
                        max_hp: Some(rules.recruit_max_hp),
                        stress: Some(rules.recruit_stress),
                    });
                    TownTally::add(&self.tally.recruits, 1);
                }
                Some(ActionKind::DismissHero) => {
                    let who = param_str(action, "hero").ok_or(town_na(CampaignNaWhy::Invalid(
                        "a dismiss step without a hero",
                    )))?;
                    let i = roster.iter().position(|h| h.class == who).ok_or(town_na(
                        CampaignNaWhy::Invalid("a dismiss step names a hero not in the roster"),
                    ))?;
                    roster.remove(i);
                    TownTally::add(&self.tally.dismissals, 1);
                }
                _ => {
                    return Err(town_na(CampaignNaWhy::Unsupported(
                        "planner town: a step kind the campaign model cannot apply",
                    )));
                }
            }
        }
        Err(town_na(CampaignNaWhy::Invalid(
            "the planner town did not settle within MAX_STEPS_PER_VISIT",
        )))
    }

    fn choose_party(
        &self,
        ctx: &TownCtx<'_>,
        roster: &[HeroSlot],
    ) -> Result<Option<Vec<usize>>, CampaignNa> {
        self.base.choose_party(ctx, roster)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campaign::{Clock, Limits, Mode};
    use crate::campaign_sim::{CampaignSim, CampaignSpec, Stage, compare};
    use crate::exped::sim::ExpedSim;
    use crate::exped::{AmbushSpec, ExpedRules, Step, Supplies};
    use crate::kernel::demo::{self, CLASSES, ENCOUNTER};
    use dd_sim::camp::{MealRow, MealTable};

    fn rules() -> TownRules {
        TownRules::placeholder(CLASSES.iter().map(|c| (*c).to_owned()).collect(), 40)
    }

    fn econ(start: u64, income: u64) -> EconomyRules {
        EconomyRules::placeholder(start, income)
    }

    fn gold_town(e: EconomyRules) -> GoldRulesTown {
        GoldRulesTown::new(rules(), e)
    }

    fn planner(e: EconomyRules) -> PlannerTown {
        PlannerTown::new(rules(), e, TownConfig::default())
    }

    fn slot(class: &str, stress: i16) -> HeroSlot {
        HeroSlot {
            class: class.into(),
            max_hp: Some(40),
            stress: Some(stress),
        }
    }

    fn roster(stress: [i16; 4]) -> Vec<HeroSlot> {
        CLASSES
            .iter()
            .zip(stress)
            .map(|(c, s)| slot(c, s))
            .collect()
    }

    fn one_stage() -> Stage {
        Stage {
            id: "s".into(),
            route: vec![Step::Walk {
                new_areas: 1,
                explored_areas: 0,
            }],
            supplies: Supplies {
                food: Some(1),
                torches: Some(1),
                firewood: Some(1),
            },
            party_size: 4,
            weeks: 1,
            boss: false,
            is_final: true,
        }
    }

    /// One visit of `p` at `week` on a fresh state (or the given one).
    fn visit(
        p: &dyn TownPolicy,
        week: u32,
        roster: &mut Vec<HeroSlot>,
        state: &mut TownState,
    ) -> Result<(), CampaignNa> {
        let limits = Limits::wiki_unverified(Mode::Stygian);
        let stage = one_stage();
        let ctx = TownCtx {
            week,
            deaths: 0,
            limits: &limits,
            stage: &stage,
            stage_index: 0,
        };
        p.visit(&ctx, roster, state, &mut Pcg32::new(7, 11))
    }

    fn stresses(r: &[HeroSlot]) -> Vec<i16> {
        r.iter().map(|h| h.stress.unwrap()).collect()
    }

    #[test]
    fn placeholder_economy_uses_the_wiki_abbey_rows() {
        let e = econ(1, 2);
        assert_eq!((e.price, e.relief_base, e.relief_upgraded), (1400, 45, 56));
        assert_eq!((e.start_gold, e.weekly_income, e.slots), (1, 2, 2));
        let mut s = TownState::default();
        assert_eq!(e.relief(&s), 45);
        s.purchased.insert(UPGRADE_ID.into());
        assert_eq!(e.relief(&s), 56);
    }

    #[test]
    fn credit_starts_from_start_gold_then_adds_income_per_week_elapsed() {
        let e = econ(1000, 300);
        let mut s = TownState::default();
        e.credit(&mut s, 5).unwrap();
        assert_eq!((s.gold, s.last_visit_week), (1000, Some(5)));
        s.gold = 400;
        e.credit(&mut s, 8).unwrap();
        assert_eq!((s.gold, s.last_visit_week), (400 + 900, Some(8)));
        // The same week again adds nothing.
        e.credit(&mut s, 8).unwrap();
        assert_eq!(s.gold, 1300);
        let err = e.credit(&mut s, 7).unwrap_err();
        assert_eq!(err.mechanic, CampaignMechanic::TownVisit);
        assert!(matches!(err.why, CampaignNaWhy::Invalid(_)));
    }

    #[test]
    fn rules_arm_pays_the_price_and_treats_the_most_stressed_first() {
        let p = gold_town(econ(5000, 0));
        let mut r = roster([40, 70, 0, 55]);
        let mut s = TownState::default();
        visit(&p, 1, &mut r, &mut s).unwrap();
        // Two slots: the 70 and the 55 heroes, 45 relief each; 5000 - 2 * 1400.
        assert_eq!(stresses(&r), vec![40, 25, 0, 10]);
        assert_eq!(s.gold, 2200);
        let t = p.tally();
        assert_eq!((t.treatments, t.gold_spent, t.visits), (2, 2800, 1));
    }

    #[test]
    fn rules_arm_stops_when_the_wallet_does_not_cover_a_price() {
        let p = gold_town(econ(1500, 0));
        let mut r = roster([40, 70, 0, 55]);
        let mut s = TownState::default();
        visit(&p, 1, &mut r, &mut s).unwrap();
        assert_eq!(stresses(&r), vec![40, 25, 0, 55]);
        assert_eq!(s.gold, 100);
        // Nobody is treated at stress 0, however rich the wallet.
        let p = gold_town(econ(99_999, 0));
        let mut r = roster([0, 0, 0, 0]);
        visit(&p, 1, &mut r, &mut TownState::default()).unwrap();
        assert_eq!(p.tally().treatments, 0);
    }

    #[test]
    fn planner_arm_skips_a_treatment_that_costs_more_than_it_is_worth() {
        // A 3-stress hero is worth at most 0.03 * 1.5 = 0.045 while 1400
        // gold costs at least 1.4 * 0.05 = 0.07 under every weight draw.
        let mut e = econ(5000, 0);
        e.upgrade_value = 0.0; // keep the upgrade out of this comparison
        let mut r_plan = roster([70, 3, 0, 0]);
        let p = planner(e.clone());
        let mut s = TownState::default();
        visit(&p, 1, &mut r_plan, &mut s).unwrap();
        assert_eq!(stresses(&r_plan), vec![25, 3, 0, 0], "only the 70 hero");
        assert_eq!(s.gold, 3600);
        // The rules arm treats the 3-stress hero too.
        let g = gold_town(e);
        let mut r_rules = roster([70, 3, 0, 0]);
        let mut s = TownState::default();
        visit(&g, 1, &mut r_rules, &mut s).unwrap();
        assert_eq!(stresses(&r_rules), vec![25, 0, 0, 0]);
        assert_eq!(s.gold, 2200);
        assert_eq!(p.tally().treatments, 1);
        assert_eq!(g.tally().treatments, 2);
    }

    #[test]
    fn a_wallet_that_exactly_covers_the_price_pays_it() {
        let g = gold_town(econ(1400, 0));
        let mut r = roster([70, 0, 0, 0]);
        let mut s = TownState::default();
        visit(&g, 1, &mut r, &mut s).unwrap();
        assert_eq!((stresses(&r)[0], s.gold), (25, 0));
    }

    #[test]
    fn the_planner_treats_a_hero_once_per_visit_and_fills_no_more_than_the_slots() {
        let mut e = econ(50_000, 0);
        e.upgrade_value = 0.0;
        // One very stressed hero stays stressed after one treatment, but a
        // hero in treatment is not offered again.
        let p = planner(e.clone());
        let mut r = roster([100, 0, 0, 0]);
        visit(&p, 1, &mut r, &mut TownState::default()).unwrap();
        assert_eq!((stresses(&r)[0], p.tally().treatments), (55, 1));
        // Three stressed heroes, two slots.
        let p = planner(e);
        let mut r = roster([100, 90, 80, 0]);
        visit(&p, 1, &mut r, &mut TownState::default()).unwrap();
        assert_eq!(p.tally().treatments, 2);
        assert_eq!(stresses(&r).iter().filter(|&&x| x >= 80).count(), 1);
    }

    #[test]
    fn planner_arm_does_nothing_when_nothing_is_worth_it() {
        let p = planner(econ(0, 0));
        let mut r = roster([60, 60, 60, 60]);
        let mut s = TownState::default();
        visit(&p, 1, &mut r, &mut s).unwrap();
        assert_eq!(stresses(&r), vec![60; 4]);
        assert_eq!(s.gold, 0);
        assert_eq!(p.tally().plan_calls, 1, "one question, answer: done");
    }

    #[test]
    fn planner_arm_buys_the_upgrade_when_it_is_worth_more_than_it_costs() {
        let mut e = econ(10_000, 0);
        e.upgrade_value = 8.0;
        let p = planner(e);
        let mut r = roster([0, 0, 0, 0]);
        let mut s = TownState::default();
        visit(&p, 1, &mut r, &mut s).unwrap();
        assert!(s.purchased.contains(UPGRADE_ID));
        assert_eq!(s.gold, 7000);
        assert_eq!(p.tally().upgrades, 1);
        // Bought once: the next visit does not buy it again and treatments
        // now relieve 56.
        let mut r = roster([80, 0, 0, 0]);
        visit(&p, 2, &mut r, &mut s).unwrap();
        assert_eq!(p.tally().upgrades, 1);
        assert_eq!(stresses(&r)[0], 24, "80 - 56 after the upgrade");
    }

    /// Plays visits at weeks 1, 2, 4, 5 and returns the final state and the
    /// tally.
    fn four_visits(
        p: &dyn TownPolicy,
        tally: impl Fn() -> TallySnapshot,
        stress: [i16; 4],
    ) -> (TownState, TallySnapshot, Vec<HeroSlot>) {
        let mut r = roster(stress);
        let mut s = TownState::default();
        for week in [1u32, 2, 4, 5] {
            visit(p, week, &mut r, &mut s).unwrap();
        }
        (s, tally(), r)
    }

    #[test]
    fn neither_arm_spends_more_than_it_has_and_the_books_balance() {
        for (start, income) in [(0, 0), (900, 0), (1500, 700), (5000, 1200), (20_000, 3000)] {
            for stress in [[0, 0, 0, 0], [90, 80, 70, 60], [20, 3, 0, 55]] {
                let e = econ(start, income);
                let g = gold_town(e.clone());
                let (s, t, _) = four_visits(&g, || g.tally(), stress);
                // Income accrues for the 4 weeks after the first visit.
                assert_eq!(
                    start + income * 4 - t.gold_spent,
                    s.gold,
                    "rules arm {start} {income} {stress:?}"
                );
                let p = planner(e);
                let (s, t, _) = four_visits(&p, || p.tally(), stress);
                assert_eq!(
                    start + income * 4 - t.gold_spent,
                    s.gold,
                    "planner arm {start} {income} {stress:?}"
                );
            }
        }
    }

    #[test]
    fn both_arms_recruit_the_same_first_missing_class_and_no_more() {
        let e = econ(0, 0);
        for arm in [
            Box::new(gold_town(e.clone())) as Box<dyn TownPolicy>,
            Box::new(planner(e.clone())),
        ] {
            let mut r = vec![slot(CLASSES[0], 0), slot(CLASSES[2], 0)];
            visit(arm.as_ref(), 1, &mut r, &mut TownState::default()).unwrap();
            let classes: Vec<&str> = r.iter().map(|h| h.class.as_str()).collect();
            assert_eq!(
                classes,
                vec![CLASSES[0], CLASSES[2], CLASSES[1]],
                "{}",
                arm.id()
            );
            assert_eq!(r[2].max_hp, Some(40));
            assert_eq!(r[2].stress, Some(0));
            // A full roster recruits nobody.
            let mut full = roster([0; 4]);
            visit(arm.as_ref(), 1, &mut full, &mut TownState::default()).unwrap();
            assert_eq!(full.len(), 4);
        }
    }

    #[test]
    fn an_unread_stress_is_na_in_both_arms_never_a_default() {
        let e = econ(5000, 0);
        for arm in [
            Box::new(gold_town(e.clone())) as Box<dyn TownPolicy>,
            Box::new(planner(e.clone())),
        ] {
            let mut r = roster([10, 10, 10, 10]);
            r[2].stress = None;
            let err = visit(arm.as_ref(), 1, &mut r, &mut TownState::default()).unwrap_err();
            assert_eq!(err.mechanic, CampaignMechanic::TownVisit, "{}", arm.id());
            assert_eq!(err.why, CampaignNaWhy::MissingInput("hero.stress"));
        }
    }

    #[test]
    fn planner_nos_map_to_named_campaign_na() {
        use dd_data::outofcombat::OocDomain;
        let m = |u| unresolved_na(u).why;
        assert_eq!(
            m(Unresolved::MissingInput("gold")),
            CampaignNaWhy::MissingInput("gold")
        );
        assert_eq!(
            m(Unresolved::Unsupported("x")),
            CampaignNaWhy::Unsupported("x")
        );
        assert_eq!(m(Unresolved::Pending("y")), CampaignNaWhy::Unsupported("y"));
        for u in [
            Unresolved::MissingData(OocDomain::Campaign),
            Unresolved::WrongPhase("p"),
            Unresolved::NotImplemented(crate::ModuleId::Town),
            Unresolved::NoLegalAction,
            Unresolved::BadWeights,
        ] {
            let na = unresolved_na(u);
            assert_eq!(na.mechanic, CampaignMechanic::TownVisit);
            assert!(
                matches!(na.why, CampaignNaWhy::Unsupported(w) if w.starts_with("planner town")),
                "{u:?}"
            );
        }
    }

    #[test]
    fn paying_more_than_the_wallet_is_na_and_leaves_it_untouched() {
        let t = TownTally::default();
        let mut s = TownState {
            gold: 100,
            ..TownState::default()
        };
        assert!(pay(&mut s, 101, &t).is_err());
        assert_eq!((s.gold, t.snapshot().gold_spent), (100, 0));
        pay(&mut s, 100, &t).unwrap();
        assert_eq!((s.gold, t.snapshot().gold_spent), (0, 100));
    }

    fn meals() -> MealTable {
        MealTable {
            rows: vec![
                MealRow {
                    kind: "none".into(),
                    rations: 0.0,
                    healing: -0.20,
                    stress: 15.0,
                },
                MealRow {
                    kind: "feast".into(),
                    rations: 8.0,
                    healing: 0.25,
                    stress: -10.0,
                },
            ],
            rejected: vec![],
        }
    }

    /// A stress-heavy ladder on the demo kernel: no camp, long walks.
    fn spec() -> CampaignSpec {
        let route = || {
            let mut v = vec![Step::Walk {
                new_areas: 6,
                explored_areas: 0,
            }];
            for _ in 0..2 {
                v.push(Step::Fight {
                    encounter: ENCOUNTER.into(),
                    hallway: false,
                });
                v.push(Step::Walk {
                    new_areas: 6,
                    explored_areas: 2,
                });
            }
            v.push(Step::Camp {
                meal: "none".into(),
                ambush: AmbushSpec::Prevented,
                skills: false,
            });
            v.push(Step::Fight {
                encounter: ENCOUNTER.into(),
                hallway: false,
            });
            v
        };
        CampaignSpec {
            limits: Limits::wiki_unverified(Mode::Stygian),
            clock: Clock {
                week: Some(1),
                hero_deaths: Some(0),
            },
            roster: Some(roster([0; 4])),
            done_stages: Some(0),
            ladder: (0..4)
                .map(|i| Stage {
                    id: format!("s{i}"),
                    route: route(),
                    supplies: Supplies {
                        food: Some(14),
                        torches: Some(3),
                        firewood: Some(1),
                    },
                    party_size: 4,
                    weeks: 1,
                    boss: false,
                    is_final: i == 3,
                })
                .collect(),
        }
    }

    #[test]
    fn the_ab_report_and_the_tallies_do_not_depend_on_the_thread_count() {
        let kernel = demo::table();
        let exped = ExpedSim::new(&kernel, meals(), ExpedRules::default());
        let sim = CampaignSim::new(&exped, kernel.stamp().clone());
        let run = |threads: usize| {
            let e = econ(3000, 1200);
            let a = planner(e.clone());
            let b = gold_town(e);
            let rep = compare(&sim, &spec(), &a, &b, 0..40, threads, 10).unwrap();
            (rep, a.tally(), b.tally())
        };
        let one = run(1);
        assert!(one.1.visits > 0 && one.2.visits > 0);
        assert!(
            one.1.plan_calls >= one.1.visits,
            "at least one ask per visit"
        );
        assert_eq!(one.2.plan_calls, 0);
        assert_eq!(one, run(3));
        assert_eq!(one, run(4));
    }

    #[test]
    fn the_planner_arm_is_a_real_town_policy_with_its_own_id() {
        let e = econ(0, 0);
        assert_eq!(planner(e.clone()).id(), "planner-town-a4-v0");
        assert_eq!(gold_town(e).id(), "rules-gold-town-v0");
    }
}
