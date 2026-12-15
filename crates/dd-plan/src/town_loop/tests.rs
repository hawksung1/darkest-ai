//! Tests of the town loop. Every number in the fixtures is invented (the
//! demo kernel and the toy economy below say nothing about the game).

use std::collections::{BTreeMap, BTreeSet};

use dd_core::{Action, ActionKind, ParamValue, Screen};
use dd_data::outofcombat::OocDomain;
use dd_sim::camp::{MealRow, MealTable};

use super::*;
use crate::campaign::Mode;
use crate::economy::{Cost, CostBracket, UpgradeOffer, UpgradeTree, wiki};
use crate::exped::sim::ExpedSim;
use crate::exped::{
    AmbushSpec, ExpedKind, ExpedRules, ExpedSpec, HeroSnap, Step as RouteStep, Supplies,
};
use crate::kernel::demo::{self, CLASSES, ENCOUNTER};
use crate::party::{HeroInfo, LevelBracket, QuestInfo, TrinketBook, TrinketFact};
use crate::prep::Selection;
use crate::provision::{QuestLength, fixtures as pfx};
use crate::quirks::{QuirkRules, fixtures::book};
use crate::town::{
    Activity, ActivityKind, Building, RecruitOffer, SlotPool, TownHero, done_action,
    recruit_action, treat_action, upgrade_action,
};

// ---------------------------------------------------------------------------
// A toy game: the state behind the snapshots, executed op by op.

const BUTTONS: [&str; 6] = ["close", "next", "ok", "take_all", "yes", "no"];

#[derive(Debug, Clone)]
struct SimHero {
    id: String,
    level: u8,
    stress: u16,
    status: HeroStatus,
    equipped: Vec<String>,
    pending_relief: u16,
    worth: f64,
}

#[derive(Debug, Clone)]
struct Game {
    screen: Screen,
    popups: Vec<PopupKind>,
    arrival: Arrival,
    week: u32,
    gold: u64,
    heirlooms: BTreeMap<String, u64>,
    heroes: Vec<SimHero>,
    stash: Vec<String>,
    purchased: BTreeSet<String>,
    offers: Vec<RecruitOffer>,
    abbey_used: u32,
    selection: Selection,
    next_id: u32,
    upgrades: Vec<UpgradeOffer>,
    cap: u32,
    /// Gold that must still be in the wallet after every spend and at embark
    /// (the reserve under test; 0 = no floor).
    min_left: u64,
}

fn hero(id: &str, stress: u16, worth: f64) -> SimHero {
    SimHero {
        id: id.into(),
        level: 1,
        stress,
        status: HeroStatus::Idle,
        equipped: vec![],
        pending_relief: 0,
        worth,
    }
}

fn offer(id: &str, need: f64) -> RecruitOffer {
    RecruitOffer {
        id: id.into(),
        class_need: Some(need),
        quirks: Some(vec![]),
    }
}

fn upgrade(id: &str, building: &str, cost: Cost, value: f64) -> UpgradeOffer {
    UpgradeOffer {
        id: id.into(),
        building: building.into(),
        cost: Some(cost),
        value: Some(value),
        requires: Some(vec![]),
    }
}

fn str_of<'a>(a: &'a Action, k: &str) -> &'a str {
    str_param(a, k).unwrap_or_default()
}

impl Game {
    /// Five veterans back from an expedition, popups pending.
    fn after_expedition() -> Self {
        let mut heirlooms = BTreeMap::new();
        heirlooms.insert("deed".to_string(), 4);
        heirlooms.insert("crest".to_string(), 6);
        Game {
            screen: Screen::Popup,
            popups: vec![PopupKind::Result, PopupKind::Loot],
            arrival: Arrival::AfterExpedition(ExpeditionEnd::Cleared),
            week: 3,
            gold: 6000,
            heirlooms,
            heroes: vec![
                hero("h0", 70, 1.0),
                hero("h1", 20, 1.0),
                hero("h2", 10, 1.0),
                hero("h3", 5, 1.0),
                hero("h4", 0, 1.0),
            ],
            stash: vec!["any_ring".into(), "any_ring".into()],
            purchased: BTreeSet::new(),
            offers: vec![offer("o_a", 1.0), offer("o_b", 2.0)],
            abbey_used: 0,
            selection: Selection::default(),
            next_id: 100,
            upgrades: vec![
                upgrade(
                    "stage_coach_1",
                    "stage_coach",
                    Cost::gold(0)
                        .with_heirloom("deed", 3)
                        .with_heirloom("crest", 4),
                    2.0,
                ),
                upgrade("abbey_2", "abbey", Cost::gold(700), 1.0),
            ],
            cap: 6,
            min_left: 0,
        }
    }

    /// The first town of a new campaign (invented start: two heroes, some
    /// gold, a tutorial popup).
    fn new_game() -> Self {
        let mut g = Game::after_expedition();
        g.arrival = Arrival::NewGame;
        g.popups = vec![PopupKind::Tutorial];
        g.week = 0;
        g.gold = 2500;
        g.heirlooms = BTreeMap::new();
        g.heroes = vec![hero("h0", 0, 1.0), hero("h1", 0, 1.0)];
        g.stash = vec![];
        g.offers = vec![offer("o_a", 1.0), offer("o_b", 3.0), offer("o_c", 2.0)];
        g
    }

    fn cart_cost(&self, shop: &crate::provision::Shop) -> u64 {
        self.selection
            .provisions
            .iter()
            .map(|(i, n)| shop.items[i].unit_price * u64::from(*n))
            .sum()
    }

    fn snapshot(&self) -> TownSnapshot {
        let abbey = Building {
            id: "abbey".into(),
            pools: vec![SlotPool {
                id: "cloister".into(),
                total: Some(1),
                used: Some(self.abbey_used),
            }],
            activities: vec![Activity {
                id: "cloister".into(),
                pool: "cloister".into(),
                kind: ActivityKind::Stress,
                relief: Some(45),
                prices: wiki::abbey_prices(0, 0),
            }],
        };
        let world = WorldView {
            mode: Some(Mode::Stygian),
            gold: Some(self.gold),
            roster_size: Some(self.heroes.len() as u32),
            quests_on_offer: Some(vec!["short".into(), "medium".into()]),
            data_loaded: Some(
                [
                    OocDomain::Campaign,
                    OocDomain::Upgrades,
                    OocDomain::Inventory,
                ]
                .into_iter()
                .collect(),
            ),
            ..WorldView::default()
        };
        let town = TownInput {
            heroes: self
                .heroes
                .iter()
                .map(|h| TownHero {
                    id: h.id.clone(),
                    status: Some(h.status),
                    bracket: Some(CostBracket::Veteran),
                    stress: Some(h.stress),
                    worth: Some(h.worth),
                    diseases: Some(vec![]),
                    quirks: Some(vec![]),
                })
                .collect(),
            buildings: Some(vec![abbey]),
            tree: Some(UpgradeTree {
                offers: self.upgrades.clone(),
                purchased: self.purchased.clone(),
            }),
            offers: Some(self.offers.clone()),
            quirk_book: book(),
            quirk_rules: Some(QuirkRules::wiki_unverified()),
            heirlooms: Some(self.heirlooms.clone()),
            roster_cap: Some(self.cap),
        };
        let mut trinkets = TrinketBook::new();
        trinkets.insert(
            "any_ring".into(),
            TrinketFact {
                classes: vec![],
                rating: Some(1.0),
            },
        );
        let quest = |id: &str, length, value| QuestInfo {
            id: id.into(),
            length: Some(length),
            bracket: Some(LevelBracket {
                min_level: 0,
                max_level: 2,
            }),
            required_trinket_classes: Some(vec![]),
            value: Some(value),
        };
        let prep = PrepInput {
            heroes: self
                .heroes
                .iter()
                .map(|h| HeroInfo {
                    id: h.id.clone(),
                    class: Some("demo".into()),
                    level: Some(h.level),
                    in_treatment: Some(h.status == HeroStatus::InTreatment),
                    stress: Some(h.stress),
                    equipped: Some(h.equipped.clone()),
                    skill_launch_masks: Some(vec![0b1111]),
                })
                .collect(),
            quests: vec![
                quest("short", QuestLength::Short, 1.0),
                quest("medium", QuestLength::Medium, 1.5),
            ],
            book: trinkets,
            trinket_stash: Some(self.stash.clone()),
            shop: Some(pfx::shop()),
            policy: Some(pfx::policy()),
            profiles: Some(pfx::profiles()),
            selection: Some(self.selection.clone()),
        };
        TownSnapshot {
            arrival: Some(self.arrival),
            screen: Some(self.screen),
            popup: Some(match self.popups.first() {
                Some(k) => PopupState::Open(*k),
                None => PopupState::Clear,
            }),
            world,
            town,
            prep,
            wallet_before: None,
        }
    }

    /// Carries out one op in the toy game. Panics on anything the real game
    /// would refuse (a negative wallet, a missing hero, ...): the loop must
    /// never cause that.
    fn apply(&mut self, op: &TownOp) {
        let a = &op.action;
        let s = |k: &str| str_of(a, k).to_string();
        match op.kind {
            ActionKind::DialogChoice => {
                let b = s("button");
                assert!(BUTTONS.contains(&b.as_str()));
                self.popups.remove(0);
                if self.popups.is_empty() {
                    self.screen = Screen::Town;
                }
            }
            ActionKind::Treat => {
                assert_eq!(self.screen, Screen::Town);
                let price = 1400; // Veteran column of the first Abbey row.
                self.gold = self
                    .gold
                    .checked_sub(price)
                    .expect("treatment above wallet");
                assert!(self.gold >= self.min_left, "treatment ate the reserve");
                self.abbey_used += 1;
                let h = self.heroes.iter_mut().find(|h| h.id == s("hero")).unwrap();
                assert_eq!(h.status, HeroStatus::Idle);
                h.status = HeroStatus::InTreatment;
                h.pending_relief = 45;
            }
            ActionKind::Upgrade => {
                let up = self
                    .upgrades
                    .iter()
                    .find(|u| u.id == s("node"))
                    .unwrap()
                    .clone();
                let cost = up.cost.unwrap();
                self.gold = self
                    .gold
                    .checked_sub(cost.gold)
                    .expect("upgrade above wallet");
                assert!(self.gold >= self.min_left, "upgrade ate the reserve");
                for (k, n) in cost.heirlooms {
                    let have = self.heirlooms.get_mut(&k).expect("heirloom kind held");
                    *have = have.checked_sub(n).expect("upgrade above heirlooms");
                }
                assert!(self.purchased.insert(up.id));
            }
            ActionKind::Recruit => {
                assert!(
                    (self.heroes.len() as u32) < self.cap,
                    "recruit above the cap"
                );
                let id = s("offer");
                let pos = self.offers.iter().position(|o| o.id == id).unwrap();
                self.offers.remove(pos);
                self.next_id += 1;
                self.heroes
                    .push(hero(&format!("h{}", self.next_id), 0, 1.0));
            }
            ActionKind::DismissHero => {
                let id = s("hero");
                self.heroes.retain(|h| h.id != id);
            }
            ActionKind::Equip => {
                let pos = self.stash.iter().position(|t| *t == s("trinket")).unwrap();
                let t = self.stash.remove(pos);
                let h = self.heroes.iter_mut().find(|h| h.id == s("hero")).unwrap();
                assert!(h.equipped.len() < 2);
                h.equipped.push(t);
            }
            ActionKind::Navigate => {
                assert_eq!(s("screen"), "prep");
                self.screen = Screen::Prep;
            }
            ActionKind::ChooseQuest => self.selection.quest = Some(s("quest")),
            ActionKind::SetParty => {
                let slot = int_param_test(a, "slot") as usize;
                self.selection.party[slot - 1] = Some(s("hero"));
            }
            ActionKind::Provision => {
                *self.selection.provisions.entry(s("item")).or_insert(0) +=
                    int_param_test(a, "count") as u32;
                assert!(
                    self.cart_cost(&pfx::shop()) <= self.gold.saturating_sub(self.min_left),
                    "the cart must stay within the wallet less the reserve"
                );
            }
            ActionKind::Embark => self.embark(),
            other => panic!("the toy game does not know {other:?}"),
        }
    }

    fn embark(&mut self) {
        let cart = self.cart_cost(&pfx::shop());
        self.gold = self.gold.checked_sub(cart).expect("cart above wallet");
        assert!(
            self.gold >= self.min_left,
            "embarked with the reserve spent"
        );
        let party: Vec<String> = self.selection.party.iter().flatten().cloned().collect();
        assert!(!party.is_empty());
        let kernel = demo::table();
        let sim = ExpedSim::new(&kernel, meals(), ExpedRules::default());
        let spec = ExpedSpec {
            party: party
                .iter()
                .enumerate()
                .map(|(slot, id)| {
                    let h = self.heroes.iter().find(|h| h.id == *id).unwrap();
                    HeroSnap {
                        class: CLASSES[slot].into(),
                        hp: Some(40),
                        max_hp: Some(40),
                        stress: Some(h.stress as i16),
                    }
                })
                .collect(),
            supplies: Supplies {
                food: Some(*self.selection.provisions.get("food").unwrap_or(&0)),
                torches: Some(*self.selection.provisions.get("torch").unwrap_or(&0)),
                firewood: Some(1),
            },
            route: route(),
        };
        let out = sim
            .run(&spec, u64::from(self.week) + 1)
            .expect("expedition result");
        let survivors = party.len() - usize::from(out.deaths).min(party.len());
        for id in party.iter().skip(survivors) {
            self.heroes.retain(|h| h.id != *id);
        }
        let gain = if survivors > 0 {
            (out.stress_sum.max(0) as u16) / survivors as u16
        } else {
            0
        };
        for id in party.iter().take(survivors) {
            let h = self.heroes.iter_mut().find(|h| h.id == *id).unwrap();
            h.stress = (h.stress + gain).min(100);
        }
        // Treated heroes were away for the week.
        for h in &mut self.heroes {
            if h.status == HeroStatus::InTreatment {
                h.stress = h.stress.saturating_sub(h.pending_relief);
                h.pending_relief = 0;
                h.status = HeroStatus::Idle;
            }
        }
        self.abbey_used = 0;
        self.selection = Selection::default();
        self.week += 1;
        self.popups = vec![PopupKind::Result];
        let end = match out.kind {
            ExpedKind::Clear => {
                self.gold += 3000;
                *self.heirlooms.entry("deed".into()).or_insert(0) += 2;
                *self.heirlooms.entry("crest".into()).or_insert(0) += 2;
                self.popups.push(PopupKind::Loot);
                ExpeditionEnd::Cleared
            }
            ExpedKind::Retreat => ExpeditionEnd::Retreated,
            ExpedKind::Wipe => ExpeditionEnd::PartyWiped,
        };
        self.arrival = Arrival::AfterExpedition(end);
        self.screen = Screen::Popup;
        self.offers = vec![
            offer(&format!("o_w{}a", self.week), 1.0),
            offer(&format!("o_w{}b", self.week), 2.0),
        ];
    }
}

fn int_param_test(a: &Action, k: &str) -> i64 {
    match a.params.get(k) {
        Some(ParamValue::Int(n)) => *n,
        _ => panic!("missing int param {k}"),
    }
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

fn route() -> Vec<RouteStep> {
    let fight = || RouteStep::Fight {
        encounter: ENCOUNTER.into(),
        hallway: false,
    };
    let walk = |n, e| RouteStep::Walk {
        new_areas: n,
        explored_areas: e,
    };
    vec![
        walk(4, 2),
        fight(),
        walk(2, 1),
        fight(),
        walk(2, 1),
        RouteStep::Camp {
            meal: "feast".into(),
            ambush: AmbushSpec::Prevented,
            skills: false,
        },
        fight(),
    ]
}

/// The union of the actions a caller could reach in one visit (what the
/// legal-action builders would offer on the hamlet and the prep screens).
fn legal_union(s: &TownSnapshot) -> Vec<Action> {
    let mut v: Vec<Action> = Vec::new();
    for b in BUTTONS {
        v.push(Action::new("dialog_choice").with("button", b));
    }
    v.push(done_action());
    v.push(Action::new("embark"));
    if let Some(bs) = &s.town.buildings {
        for b in bs {
            for act in &b.activities {
                let used = b
                    .pools
                    .iter()
                    .find(|p| p.id == act.pool)
                    .and_then(|p| p.used)
                    .unwrap_or(0);
                for h in &s.town.heroes {
                    v.push(treat_action(&b.id, &act.id, &h.id, used + 1, None));
                }
            }
        }
    }
    if let Some(t) = &s.town.tree {
        for (i, o) in t.offers.iter().enumerate() {
            if t.buyable_now(i) == Some(true) {
                v.push(upgrade_action(&o.building, &o.id));
            }
        }
    }
    for o in s.town.offers.iter().flatten() {
        v.push(recruit_action(&o.id));
    }
    for h in &s.town.heroes {
        v.push(town::dismiss_action(&h.id));
    }
    for q in s.world.quests_on_offer.iter().flatten() {
        v.push(Action::new("choose_quest").with("quest", q.as_str()));
    }
    for h in &s.prep.heroes {
        for slot in 1..=4i64 {
            v.push(
                Action::new("set_party")
                    .with("hero", h.id.as_str())
                    .with("slot", slot),
            );
        }
        for t in s.prep.trinket_stash.iter().flatten() {
            v.push(
                Action::new("equip")
                    .with("hero", h.id.as_str())
                    .with("trinket", t.as_str()),
            );
        }
    }
    if let Some(shop) = &s.prep.shop {
        for item in shop.items.keys() {
            for n in 1..=40i64 {
                v.push(
                    Action::new("provision")
                        .with("item", item.as_str())
                        .with("count", n),
                );
            }
        }
    }
    v
}

fn cfg() -> TownLoopConfig {
    TownLoopConfig::default()
}

fn drive(game: &mut Game, cfg: &TownLoopConfig) -> VisitLog {
    let start = game.snapshot();
    let cell = std::cell::RefCell::new(game.clone());
    let log = drive_visit(
        cfg,
        start,
        legal_union,
        |op, snap| {
            // Independent check of the choke point: the op is legal.
            assert!(
                legal_union(snap).contains(&op.action),
                "op outside the legal list: {op:?}"
            );
            let mut g = cell.borrow_mut();
            g.apply(op);
            *snap = g.snapshot();
        },
        64,
    );
    *game = cell.into_inner();
    log
}

fn kinds(log: &VisitLog) -> Vec<&str> {
    log.ops.iter().map(|o| o.action.kind.as_str()).collect()
}

fn state_of(snap: &TownSnapshot, step: Step) -> StepState {
    evaluate_step(snap, &cfg(), &legal_union(snap), step).state
}

/// A snapshot in the hamlet, popups gone, after a cleared expedition.
fn hamlet() -> TownSnapshot {
    let mut g = Game::after_expedition();
    g.popups.clear();
    g.screen = Screen::Town;
    g.snapshot()
}

/// The same, on the prep screen, nothing chosen yet.
fn prep_screen() -> TownSnapshot {
    let mut g = Game::after_expedition();
    g.popups.clear();
    g.screen = Screen::Prep;
    g.snapshot()
}

// ---------------------------------------------------------------------------
// The whole loop

#[test]
fn a_town_visit_runs_in_step_order_and_ends_in_embark() {
    let mut g = Game::after_expedition();
    let log = drive(&mut g, &cfg());
    assert_eq!(log.end, VisitEnd::Embarked, "{log:#?}");
    let steps: Vec<u8> = log.ops.iter().map(|o| o.step.number()).collect();
    assert!(
        steps.windows(2).all(|w| w[0] <= w[1]),
        "step order {steps:?}"
    );
    // Popups and loot first, then the hamlet, then prep, embark last.
    let k = kinds(&log);
    assert_eq!(&k[..2], ["dialog_choice", "dialog_choice"]);
    assert_eq!(log.ops[0].action.params["button"], ParamValue::from("next"));
    assert_eq!(
        log.ops[1].action.params["button"],
        ParamValue::from("take_all")
    );
    assert_eq!(*k.last().unwrap(), "embark");
    assert!(k.contains(&"treat"), "stressed hero is treated: {k:?}");
    assert!(
        k.contains(&"upgrade"),
        "an affordable upgrade is bought: {k:?}"
    );
    for want in ["navigate", "choose_quest", "set_party", "provision"] {
        assert!(k.contains(&want), "{want} missing in {k:?}");
    }
    assert_eq!(k.iter().filter(|x| **x == "set_party").count(), 4);
    // Hamlet work happens in the hamlet, prep work on the prep screen.
    for o in &log.ops {
        let want = match o.kind {
            ActionKind::DialogChoice => Screen::Popup,
            ActionKind::Treat | ActionKind::Upgrade | ActionKind::Recruit => Screen::Town,
            ActionKind::ChooseQuest
            | ActionKind::SetParty
            | ActionKind::Provision
            | ActionKind::Embark => Screen::Prep,
            _ => o.requires_screen,
        };
        assert_eq!(o.requires_screen, want, "{o:?}");
        assert!(o.percent <= 100);
    }
}

#[test]
fn confirm_flags_follow_dd_core_d083() {
    let mut g = Game::after_expedition();
    let log = drive(&mut g, &cfg());
    for o in &log.ops {
        let eligible = matches!(
            o.kind,
            ActionKind::ChooseQuest | ActionKind::SetParty | ActionKind::Equip
        );
        assert_eq!(o.auto_tier_eligible, eligible, "{:?}", o.kind);
    }
    // Spending, removing and committing kinds are among those that confirm.
    for k in [
        ActionKind::Treat,
        ActionKind::Upgrade,
        ActionKind::Recruit,
        ActionKind::DismissHero,
        ActionKind::Provision,
        ActionKind::Embark,
        ActionKind::DialogChoice,
    ] {
        assert!(
            !Action::new(k.name()).reversible_auto_eligible(Phase::Town),
            "{k:?}"
        );
    }
}

#[test]
fn several_town_cycles_expedition_to_embark_keep_every_invariant() {
    let mut g = Game::new_game();
    let mut arrivals = Vec::new();
    for cycle in 0..4 {
        arrivals.push(g.arrival);
        let log = drive(&mut g, &cfg());
        assert_eq!(log.end, VisitEnd::Embarked, "cycle {cycle}: {log:#?}");
        // Nothing is spent before the popups are gone.
        let first_spend = log.ops.iter().position(|o| {
            matches!(
                o.kind,
                ActionKind::Treat
                    | ActionKind::Upgrade
                    | ActionKind::Recruit
                    | ActionKind::Provision
            )
        });
        let last_popup = log
            .ops
            .iter()
            .rposition(|o| o.kind == ActionKind::DialogChoice);
        if let (Some(s), Some(p)) = (first_spend, last_popup) {
            assert!(p < s, "cycle {cycle}: popup after a spend");
        }
        // Step order never goes back, and embark is the last op.
        let steps: Vec<u8> = log.ops.iter().map(|o| o.step.number()).collect();
        assert!(
            steps.windows(2).all(|w| w[0] <= w[1]),
            "cycle {cycle}: {steps:?}"
        );
        assert_eq!(log.ops.last().unwrap().kind, ActionKind::Embark);
        // Embarked with a party in place (the toy game asserted the wallet,
        // the heirlooms and the cart on every op).
        assert!(g.arrival != Arrival::NewGame);
    }
    assert_eq!(arrivals[0], Arrival::NewGame);
    assert!(
        arrivals[1..]
            .iter()
            .all(|a| matches!(a, Arrival::AfterExpedition(_)))
    );
}

#[test]
fn new_game_first_town_recruits_to_a_full_party_then_embarks() {
    let mut g = Game::new_game();
    let log = drive(&mut g, &cfg());
    assert_eq!(log.end, VisitEnd::Embarked, "{log:#?}");
    let k = kinds(&log);
    // Tutorial popup closed first; no loot step on a new game.
    assert_eq!(
        log.ops[0].action.params["button"],
        ParamValue::from("close")
    );
    assert!(!log.ops.iter().any(|o| o.reason == reason::LOOT));
    // Two heroes at the start, four needed: two recruits, best class first.
    let recruits: Vec<&TownOp> = log
        .ops
        .iter()
        .filter(|o| o.kind == ActionKind::Recruit)
        .collect();
    assert!(recruits.len() >= 2, "{k:?}");
    assert_eq!(recruits[0].action.params["offer"], ParamValue::from("o_b"));
    assert_eq!(recruits[1].action.params["offer"], ParamValue::from("o_c"));
    for r in &recruits[..2] {
        assert_eq!(r.reason, reason::FILL_PARTY);
        // Which class is a rule ranking, not a sequencing fact.
        assert_eq!(r.percent_kind, PercentKind::RuleUncalibrated);
    }
    // Free recruits beyond the minimum come from the rule ranking, and the
    // roster cap (6) is never passed (the toy game asserts it).
    for r in &recruits[2..] {
        assert_eq!(r.reason, reason::RECRUIT);
        assert_eq!(r.percent_kind, PercentKind::RuleUncalibrated);
    }
    assert!(recruits.iter().all(|o| !o.auto_tier_eligible));
    assert_eq!(k.iter().filter(|x| **x == "set_party").count(), 4);
    // The step table says why step 2 was skipped on a new game.
    let mut snap = Game::new_game().snapshot();
    snap.popup = Some(PopupState::Clear);
    snap.screen = Some(Screen::Town);
    assert!(matches!(
        state_of(&snap, Step::CollectLoot),
        StepState::NotApplicable(_)
    ));
}

#[test]
fn a_wiped_party_town_with_few_heroes_recruits_before_embarking() {
    let mut g = Game::after_expedition();
    g.arrival = Arrival::AfterExpedition(ExpeditionEnd::PartyWiped);
    g.popups = vec![PopupKind::Result];
    g.heroes = vec![hero("h0", 0, 1.0)];
    g.offers = vec![offer("o_a", 1.0), offer("o_b", 2.0), offer("o_c", 0.5)];
    let log = drive(&mut g, &cfg());
    assert_eq!(log.end, VisitEnd::Embarked, "{log:#?}");
    assert_eq!(
        log.ops
            .iter()
            .filter(|o| o.kind == ActionKind::Recruit)
            .count(),
        3
    );
}

// ---------------------------------------------------------------------------
// Step 1: popups

#[test]
fn popup_table_maps_kinds_to_buttons_or_refuses() {
    for (kind, want) in [
        (PopupKind::Tutorial, Some("close")),
        (PopupKind::Result, Some("next")),
        (PopupKind::LevelUp, Some("ok")),
        (PopupKind::Info, Some("ok")),
        (PopupKind::Confirm, None),
        (PopupKind::Choice, None),
        (PopupKind::Unknown, None),
    ] {
        let mut s = hamlet();
        s.screen = Some(Screen::Popup);
        s.popup = Some(PopupState::Open(kind));
        match (state_of(&s, Step::DismissPopups), want) {
            (StepState::Ready(op), Some(b)) => {
                assert_eq!(op.action.params["button"], ParamValue::from(b), "{kind:?}");
                assert_eq!(op.percent, 100);
                assert_eq!(op.percent_kind, PercentKind::Forced);
                assert!(!op.auto_tier_eligible);
            }
            (StepState::Refused(r), None) => {
                assert!(matches!(r.reason, Unresolved::Unsupported(_)), "{kind:?}");
            }
            other => panic!("{kind:?}: {other:?}"),
        }
    }
    // The loot window is step 2's.
    let mut s = hamlet();
    s.screen = Some(Screen::Popup);
    s.popup = Some(PopupState::Open(PopupKind::Loot));
    assert!(matches!(
        state_of(&s, Step::DismissPopups),
        StepState::Complete(_)
    ));
    match state_of(&s, Step::CollectLoot) {
        StepState::Ready(op) => {
            assert_eq!(op.action.params["button"], ParamValue::from("take_all"));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_popup_blocks_every_later_step() {
    let mut g = Game::after_expedition();
    g.popups = vec![PopupKind::Result];
    let s = g.snapshot();
    let v = plan_visit(&s, &cfg(), &legal_union(&s));
    assert_eq!(v.current, Step::DismissPopups);
    assert!(
        v.steps[1..]
            .iter()
            .all(|p| p.state == StepState::Waiting(Step::DismissPopups))
    );
}

// ---------------------------------------------------------------------------
// Refusals: every missing input has a case.

type Mutate = fn(&mut TownSnapshot);

fn expect_refused(label: &str, snap: &TownSnapshot, step: Step, reason: Unresolved) {
    match state_of(snap, step) {
        StepState::Refused(r) => {
            assert_eq!(r.reason, reason, "{label}");
            assert_eq!(r.step, step, "{label}");
            assert!(!r.precondition.is_empty(), "{label}");
        }
        other => panic!("{label}: expected a refusal, got {other:?}"),
    }
}

#[test]
fn refusal_table_one_case_per_missing_input_on_the_hamlet() {
    use Unresolved::{MissingData, MissingInput, Pending, WrongPhase};
    let cases: Vec<(&str, Mutate, Step, Unresolved)> = vec![
        // Step 1.
        (
            "arrival",
            |s| s.arrival = None,
            Step::DismissPopups,
            MissingInput("arrival"),
        ),
        (
            "screen",
            |s| s.screen = None,
            Step::DismissPopups,
            MissingInput("screen"),
        ),
        (
            "popup state",
            |s| s.popup = None,
            Step::DismissPopups,
            MissingInput("popup_state"),
        ),
        (
            "screen not a hamlet screen",
            |s| s.screen = Some(Screen::Combat),
            Step::DismissPopups,
            WrongPhase("screen is not a hamlet screen"),
        ),
        (
            "screen popup but none open",
            |s| s.screen = Some(Screen::Popup),
            Step::DismissPopups,
            Pending("screen reads popup but no popup is open"),
        ),
        (
            "popup open but screen town",
            |s| s.popup = Some(PopupState::Open(PopupKind::Result)),
            Step::DismissPopups,
            Pending("a popup is open but the screen is not popup"),
        ),
        // Step 2.
        (
            "gold (loot)",
            |s| s.world.gold = None,
            Step::CollectLoot,
            MissingInput("gold"),
        ),
        (
            "heirlooms (loot)",
            |s| s.town.heirlooms = None,
            Step::CollectLoot,
            MissingInput("heirlooms"),
        ),
        // Steps 3 and 4: the provisions reserve needs the prep inputs ...
        (
            "gold (heal)",
            |s| s.world.gold = None,
            Step::Heal,
            MissingInput("gold"),
        ),
        (
            "roster_size (heal)",
            |s| s.world.roster_size = None,
            Step::Heal,
            MissingInput("roster_size"),
        ),
        (
            "data_loaded (heal)",
            |s| s.world.data_loaded = None,
            Step::Heal,
            MissingInput("data_loaded"),
        ),
        (
            "data domain (heal)",
            |s| s.world.data_loaded = Some(BTreeSet::new()),
            Step::Heal,
            MissingData(OocDomain::Campaign),
        ),
        (
            "quests_on_offer (heal)",
            |s| s.world.quests_on_offer = None,
            Step::Heal,
            MissingInput("quests_on_offer"),
        ),
        (
            "selection (heal)",
            |s| s.prep.selection = None,
            Step::Heal,
            MissingInput("selection"),
        ),
        (
            "shop (heal)",
            |s| s.prep.shop = None,
            Step::Heal,
            MissingInput("shop"),
        ),
        (
            "mode (upgrade)",
            |s| s.world.mode = None,
            Step::Upgrades,
            MissingInput("mode"),
        ),
        // ... and the town tables.
        (
            "buildings",
            |s| s.town.buildings = None,
            Step::Heal,
            MissingInput("buildings"),
        ),
        (
            "upgrade tree",
            |s| s.town.tree = None,
            Step::Heal,
            MissingInput("upgrade_tree"),
        ),
        (
            "recruit offers (heal)",
            |s| s.town.offers = None,
            Step::Heal,
            MissingInput("recruit_offers"),
        ),
        (
            "quirk rules",
            |s| s.town.quirk_rules = None,
            Step::Upgrades,
            MissingInput("quirk_rules"),
        ),
        (
            "roster cap (upgrade)",
            |s| s.town.roster_cap = None,
            Step::Upgrades,
            MissingInput("roster_cap"),
        ),
        (
            "roster disagrees with hero list",
            |s| s.world.roster_size = Some(99),
            Step::Upgrades,
            Pending("roster_size and the hero list disagree"),
        ),
        (
            "screen (heal)",
            |s| s.screen = Some(Screen::Combat),
            Step::Heal,
            WrongPhase("screen is not the hamlet"),
        ),
        // Step 5.
        (
            "hero status",
            |s| s.town.heroes[0].status = None,
            Step::Roster,
            MissingInput("hero.status"),
        ),
        (
            "recruit offers",
            |s| s.town.offers = None,
            Step::Roster,
            MissingInput("recruit_offers"),
        ),
        (
            "roster cap",
            |s| s.town.roster_cap = None,
            Step::Roster,
            MissingInput("roster_cap"),
        ),
        (
            "offer class need",
            |s| {
                s.town.heroes.truncate(1);
                s.prep.heroes.truncate(1);
                s.world.roster_size = Some(1);
                for o in s.town.offers.iter_mut().flatten() {
                    o.class_need = None;
                }
            },
            Step::Roster,
            MissingInput("offer.class_need"),
        ),
        // Step 6.
        (
            "trinket stash",
            |s| {
                s.prep.trinket_stash = None;
                s.prep.heroes[0].equipped = Some(vec!["a".into(), "b".into()]);
            },
            Step::Trinkets,
            MissingInput("trinket_stash"),
        ),
        (
            "screen (trinkets)",
            |s| s.screen = None,
            Step::Trinkets,
            MissingInput("screen"),
        ),
        (
            "quest length (trinkets)",
            |s| {
                for q in &mut s.prep.quests {
                    q.length = None;
                }
            },
            Step::Trinkets,
            MissingInput("quest.length"),
        ),
    ];
    for (label, m, step, reason) in cases {
        let mut s = hamlet();
        m(&mut s);
        expect_refused(label, &s, step, reason);
    }
}

#[test]
fn refusal_table_one_case_per_missing_input_on_the_prep_screen() {
    use Unresolved::{MissingInput, WrongPhase};
    let cases: Vec<(&str, Mutate, Step, Unresolved)> = vec![
        (
            "screen not prep (quest)",
            |s| s.screen = Some(Screen::Camp),
            Step::ChooseQuest,
            WrongPhase("screen is not the prep screen"),
        ),
        (
            "screen unread (quest)",
            |s| s.screen = None,
            Step::ChooseQuest,
            MissingInput("screen"),
        ),
        (
            "selection",
            |s| s.prep.selection = None,
            Step::ChooseQuest,
            MissingInput("selection"),
        ),
        (
            "quests_on_offer",
            |s| s.world.quests_on_offer = None,
            Step::ChooseQuest,
            MissingInput("quests_on_offer"),
        ),
        (
            "quest value",
            |s| {
                for q in &mut s.prep.quests {
                    q.value = None;
                }
            },
            Step::ChooseQuest,
            MissingInput("quest.value"),
        ),
        (
            "quest bracket",
            |s| {
                for q in &mut s.prep.quests {
                    q.bracket = None;
                }
            },
            Step::ChooseQuest,
            MissingInput("quest.bracket"),
        ),
        (
            "quest trinket classes",
            |s| {
                for q in &mut s.prep.quests {
                    q.required_trinket_classes = None;
                }
            },
            Step::ChooseQuest,
            MissingInput("quest.required_trinket_classes"),
        ),
        (
            "policy",
            |s| s.prep.policy = None,
            Step::ChooseQuest,
            MissingInput("policy"),
        ),
        (
            "profiles",
            |s| s.prep.profiles = None,
            Step::ChooseQuest,
            MissingInput("provision.profile"),
        ),
        (
            "mode",
            |s| s.world.mode = None,
            Step::ChooseQuest,
            MissingInput("mode"),
        ),
        (
            "gold",
            |s| s.world.gold = None,
            Step::ChooseQuest,
            MissingInput("gold"),
        ),
        (
            "hero level (every hero)",
            |s| {
                for h in &mut s.prep.heroes {
                    h.level = None;
                }
            },
            Step::ChooseQuest,
            MissingInput("hero.level"),
        ),
        (
            "hero skills (every hero)",
            |s| {
                for h in &mut s.prep.heroes {
                    h.skill_launch_masks = None;
                }
            },
            Step::ChooseParty,
            MissingInput("hero.skill_launch_masks"),
        ),
        (
            "hero stress (every hero)",
            |s| {
                for h in &mut s.prep.heroes {
                    h.stress = None;
                }
            },
            Step::ChooseParty,
            MissingInput("hero.stress"),
        ),
        (
            "screen unread (party)",
            |s| s.screen = None,
            Step::ChooseParty,
            MissingInput("screen"),
        ),
        (
            "shop (provisions)",
            |s| s.prep.shop = None,
            Step::Provisions,
            MissingInput("shop"),
        ),
        (
            "gold (provisions)",
            |s| s.world.gold = None,
            Step::Provisions,
            MissingInput("gold"),
        ),
        (
            "screen (embark)",
            |s| s.screen = Some(Screen::Town),
            Step::Embark,
            WrongPhase("screen is not the prep screen"),
        ),
    ];
    for (label, m, step, reason) in cases {
        let mut s = prep_screen();
        m(&mut s);
        expect_refused(label, &s, step, reason);
    }
}

#[test]
fn guards_of_party_cart_and_provisions() {
    // Fewer heroes than the minimum party size: refused by name.
    let mut s = prep_screen();
    s.prep.heroes.truncate(3);
    s.town.heroes.truncate(3);
    s.world.roster_size = Some(3);
    match state_of(&s, Step::ChooseParty) {
        StepState::Refused(r) => assert_eq!(r.precondition, "party_size"),
        other => panic!("{other:?}"),
    }
    // A lower minimum lets a 3-hero party through, but a hero left in a
    // fourth slot (no clear-slot action exists) is refused by name.
    let c = TownLoopConfig {
        min_party_size: 3,
        ..cfg()
    };
    let mut sel = s.prep.selection.clone().unwrap();
    sel.quest = Some("medium".into());
    for (i, id) in ["h0", "h1", "h2"].iter().enumerate() {
        sel.party[i] = Some((*id).to_string());
    }
    sel.party[3] = Some("h4".into());
    s.prep.selection = Some(sel);
    let legal = legal_union(&s);
    match evaluate_step(&s, &c, &legal, Step::ChooseParty).state {
        StepState::Refused(r) => assert_eq!(r.precondition, "party_slots"),
        other => panic!("{other:?}"),
    }

    // Stress ceiling: the stressed hero h0 (70) is in the best party, so the
    // step refuses by name when the ceiling is 30.
    let s = prep_screen();
    let c = TownLoopConfig {
        max_party_stress: Some(30),
        ..cfg()
    };
    match evaluate_step(&s, &c, &legal_union(&s), Step::ChooseParty).state {
        StepState::Refused(r) => assert_eq!(r.precondition, "party_stress"),
        // The plan may leave h0 out; then it must not press a hero above the
        // ceiling.
        StepState::Ready(op) => {
            let hero = str_of(&op.action, "hero");
            let stress = s.prep.heroes.iter().find(|h| h.id == hero).unwrap().stress;
            assert!(stress.unwrap() <= 30);
        }
        other => panic!("{other:?}"),
    }

    // Cart above the wallet.
    let mut s = prep_screen();
    s.world.gold = Some(100);
    let mut sel = s.prep.selection.clone().unwrap();
    sel.provisions.insert("torch".into(), 5);
    s.prep.selection = Some(sel);
    match state_of(&s, Step::Provisions) {
        StepState::Refused(r) => {
            assert_eq!(r.precondition, "cart_cost");
            assert!(matches!(r.reason, Unresolved::Unsupported(_)));
        }
        other => panic!("{other:?}"),
    }
    // A cart item the shop does not list has no price.
    let mut s = prep_screen();
    let mut sel = s.prep.selection.clone().unwrap();
    sel.provisions.insert("mystery".into(), 1);
    s.prep.selection = Some(sel);
    expect_refused(
        "cart item the shop does not list",
        &s,
        Step::Provisions,
        Unresolved::MissingInput("shop.stack"),
    );
}

#[test]
fn torches_and_food_short_of_the_plan_stop_the_loop_before_embark() {
    // Little gold: the cart cannot meet the plan. The loop buys what it can
    // and then refuses (a required step); it never embarks under-supplied.
    let mut g = Game::after_expedition();
    g.popups.clear();
    g.screen = Screen::Town;
    g.gold = 60;
    g.heirlooms.clear();
    g.upgrades.clear();
    let log = drive(&mut g, &cfg());
    match &log.end {
        VisitEnd::Halted(r) => {
            assert_eq!(r.step, Step::Provisions);
            assert_eq!(r.precondition, "provisions_short");
        }
        other => panic!("{other:?} {log:#?}"),
    }
    assert!(!kinds(&log).contains(&"embark"));
}

// ---------------------------------------------------------------------------
// Rules of single steps

#[test]
fn an_unreadable_prep_blocks_spending_steps_not_the_inspection() {
    let mut s = hamlet();
    s.world.quests_on_offer = None;
    // No recruit on offer, so the roster step has nothing to do either.
    s.town.offers = Some(vec![]);
    assert!(matches!(
        state_of(&s, Step::CollectLoot),
        StepState::Complete(_)
    ));
    for step in [Step::Heal, Step::Upgrades] {
        match state_of(&s, step) {
            StepState::Refused(r) => {
                assert_eq!(r.reason, Unresolved::MissingInput("quests_on_offer"));
                assert_eq!(r.precondition, "provision_reserve");
            }
            other => panic!("{step:?}: {other:?}"),
        }
    }
    // Optional refusals are skipped and listed; the required quest step then
    // halts the visit by name.
    let v = plan_visit(&s, &cfg(), &legal_union(&s));
    assert_eq!(v.current, Step::ChooseQuest);
    assert!(matches!(v.next(), Next::Halted(_)));
    assert!(v.degraded.iter().any(|r| r.step == Step::Heal));
    // With skipping off, the first refused optional step halts.
    let c = TownLoopConfig {
        skip_refused_optional: false,
        ..cfg()
    };
    let v = plan_visit(&s, &c, &legal_union(&s));
    assert_eq!(v.current, Step::Heal);
}

/// The cost of the provisions the committed plan wants, at a rich wallet.
fn provisions_reserve(s: &TownSnapshot) -> u64 {
    let eval = Eval {
        snap: s,
        cfg: &cfg(),
        legal: &legal_union(s),
        committed: OnceCell::new(),
    };
    eval.provision_reserve().expect("a prep plan exists")
}

#[test]
fn the_provisions_reserve_is_never_spent_on_treatment() {
    let s = hamlet();
    let reserve = provisions_reserve(&s);
    assert!(reserve > 0);
    // Plenty of gold: a treatment is offered.
    assert!(matches!(state_of(&s, Step::Heal), StepState::Ready(_)));
    // One gold short of reserve + the 1400 treatment: refused. Exactly enough
    // for both: pressed. (Mutant M01, heal reserve 0, passes the first and
    // fails here.)
    let mut short = s.clone();
    short.world.gold = Some(reserve + 1399);
    assert!(
        !matches!(state_of(&short, Step::Heal), StepState::Ready(_)),
        "treatment must not eat the provisions"
    );
    let mut enough = s;
    enough.world.gold = Some(reserve + 1400);
    assert!(matches!(state_of(&enough, Step::Heal), StepState::Ready(_)));
}

#[test]
fn the_provisions_reserve_is_never_spent_on_an_upgrade() {
    // Only the 700-gold abbey upgrade (no gold-free stage coach upgrade).
    let mut g = Game::after_expedition();
    g.popups.clear();
    g.screen = Screen::Town;
    g.upgrades.remove(0);
    let s = g.snapshot();
    let reserve = provisions_reserve(&s);
    let mut short = s.clone();
    short.world.gold = Some(reserve + 699);
    assert!(
        !matches!(state_of(&short, Step::Upgrades), StepState::Ready(_)),
        "upgrade must not eat the provisions"
    );
    let mut enough = s;
    enough.world.gold = Some(reserve + 700);
    match state_of(&enough, Step::Upgrades) {
        StepState::Ready(op) => assert_eq!(op.action.params["node"], ParamValue::from("abbey_2")),
        other => panic!("{other:?}"),
    }
}

#[test]
fn steps_3_and_4_also_keep_the_prep_reserve() {
    // PrepConfig::gold_reserve is held back from provisioning, so a
    // treatment or an upgrade may not take it either.
    let c = TownLoopConfig {
        prep: PrepConfig {
            gold_reserve: 200,
            ..PrepConfig::default()
        },
        ..cfg()
    };
    let s = hamlet();
    let reserve = provisions_reserve(&s);
    let mut at = s.clone();
    at.world.gold = Some(reserve + 200 + 1400);
    let legal = legal_union(&at);
    assert!(matches!(
        evaluate_step(&at, &c, &legal, Step::Heal).state,
        StepState::Ready(_)
    ));
    at.world.gold = Some(reserve + 200 + 1399);
    assert!(!matches!(
        evaluate_step(&at, &c, &legal, Step::Heal).state,
        StepState::Ready(_)
    ));
}

#[test]
fn a_visit_never_embarks_with_the_prep_reserve_spent() {
    // Reserve 200, wallets from 300 to 3000: the cart plus every spend must
    // leave 200 in the wallet at embark (the toy game asserts it on every op).
    let c = TownLoopConfig {
        prep: PrepConfig {
            gold_reserve: 200,
            ..PrepConfig::default()
        },
        ..cfg()
    };
    let (mut embarked, mut halted) = (0, 0);
    for gold in (300..=3000u64).step_by(25) {
        let mut g = Game::after_expedition();
        g.popups.clear();
        g.screen = Screen::Town;
        g.gold = gold;
        g.min_left = 200;
        let log = drive(&mut g, &c);
        match log.end {
            VisitEnd::Embarked => embarked += 1,
            VisitEnd::Halted(_) => halted += 1,
            other => panic!("gold {gold}: {other:?}"),
        }
    }
    assert!(
        embarked > 0 && halted > 0,
        "{embarked} embarked, {halted} halted"
    );
}

#[test]
fn the_extra_reserve_of_the_config_is_kept_too() {
    let s = hamlet();
    let legal = legal_union(&s);
    let c = TownLoopConfig {
        gold_reserve: 100_000,
        ..cfg()
    };
    assert!(!matches!(
        evaluate_step(&s, &c, &legal, Step::Heal).state,
        StepState::Ready(_)
    ));
}

#[test]
fn upgrade_tiers_save_for_the_first_tier_and_never_buy_below_it() {
    let mut g = Game::after_expedition();
    g.popups.clear();
    g.screen = Screen::Town;
    // The tier-1 upgrade needs 3 deeds and 4 crests; the wallet has none.
    g.heirlooms.clear();
    let s = g.snapshot();
    // No tiers: the affordable abbey upgrade is bought.
    match state_of(&s, Step::Upgrades) {
        StepState::Ready(op) => assert_eq!(op.action.params["node"], ParamValue::from("abbey_2")),
        other => panic!("{other:?}"),
    }
    // Tier 1 = stage coach (legal, unaffordable): the loop saves.
    let c = TownLoopConfig {
        upgrade_priority: vec![vec!["stage_coach".into()], vec!["abbey".into()]],
        ..cfg()
    };
    let legal = legal_union(&s);
    assert!(matches!(
        evaluate_step(&s, &c, &legal, Step::Upgrades).state,
        StepState::Complete(_)
    ));
    // Once the heirlooms are there, the first tier is bought.
    let mut g2 = g.clone();
    g2.heirlooms.insert("deed".into(), 3);
    g2.heirlooms.insert("crest".into(), 4);
    let s2 = g2.snapshot();
    match evaluate_step(&s2, &c, &legal_union(&s2), Step::Upgrades).state {
        StepState::Ready(op) => {
            assert_eq!(op.action.params["node"], ParamValue::from("stage_coach_1"));
            assert!(!op.auto_tier_eligible);
            assert_eq!(op.percent_kind, PercentKind::RuleUncalibrated);
        }
        other => panic!("{other:?}"),
    }
    // A tier list that names no legal building falls back to all upgrades.
    let c = TownLoopConfig {
        upgrade_priority: vec![vec!["nowhere".into()]],
        ..cfg()
    };
    assert!(matches!(
        evaluate_step(&s, &c, &legal, Step::Upgrades).state,
        StepState::Ready(_)
    ));
}

#[test]
fn dismissal_is_off_by_default_and_only_paired_with_a_recruit() {
    // A full roster of idle heroes, one nearly worthless, a strong recruit.
    let mut g = Game::after_expedition();
    g.popups.clear();
    g.screen = Screen::Town;
    g.cap = 5;
    g.heroes.iter_mut().for_each(|h| h.worth = 5.0);
    g.heroes[4].worth = 0.01;
    g.offers = vec![offer("o_strong", 9.0)];
    let s = g.snapshot();
    // Default: no dismissal; at the cap the recruit cannot be added either.
    assert!(!matches!(
        state_of(&s, Step::Roster),
        StepState::Ready(ref op) if op.kind == ActionKind::DismissHero
    ));
    let c = TownLoopConfig {
        allow_dismiss: true,
        ..cfg()
    };
    match evaluate_step(&s, &c, &legal_union(&s), Step::Roster).state {
        StepState::Ready(op) => {
            assert_eq!(op.kind, ActionKind::DismissHero);
            assert_eq!(op.reason, reason::DISMISS_PAIR);
            assert_eq!(op.action.params["hero"], ParamValue::from("h4"));
            assert!(!op.auto_tier_eligible);
        }
        other => panic!("{other:?}"),
    }
    // Without any recruit on offer, nothing is dismissed even when allowed.
    let mut g2 = g.clone();
    g2.offers.clear();
    let s2 = g2.snapshot();
    assert!(!matches!(
        evaluate_step(&s2, &c, &legal_union(&s2), Step::Roster).state,
        StepState::Ready(_)
    ));
}

#[test]
fn recruiting_stops_at_the_roster_cap() {
    let mut g = Game::after_expedition();
    g.popups.clear();
    g.screen = Screen::Town;
    g.heroes.truncate(2);
    g.cap = 2;
    let s = g.snapshot();
    // Fewer than 4 idle but the roster is at the cap: no forced recruit.
    assert!(!matches!(state_of(&s, Step::Roster), StepState::Ready(_)));
}

#[test]
fn loot_inspection_reports_what_came_back() {
    let mut s = hamlet();
    s.wallet_before = Some(WalletBefore {
        gold: 1000,
        heirlooms: [("deed".to_string(), 1)].into_iter().collect(),
    });
    let v = plan_visit(&s, &cfg(), &legal_union(&s));
    let r = v.returned.expect("delta reported");
    assert_eq!(r.gold, 5000);
    assert_eq!(r.heirlooms["deed"], 3);
    assert_eq!(r.heirlooms["crest"], 6);
    // No snapshot before: no report, and no step depends on it.
    let h = hamlet();
    let v = plan_visit(&h, &cfg(), &legal_union(&h));
    assert!(v.returned.is_none());
}

#[test]
fn trinkets_come_before_the_quest_and_buying_is_a_standing_refusal() {
    let s = hamlet();
    let legal = legal_union(&s);
    let sp = evaluate_step(&s, &cfg(), &legal, Step::Trinkets);
    match &sp.state {
        StepState::Ready(op) => {
            assert_eq!(op.kind, ActionKind::Equip);
            assert!(op.auto_tier_eligible);
            assert_eq!(op.percent_kind, PercentKind::PlanUncalibrated);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(sp.also_refused.len(), 1);
    assert!(matches!(
        sp.also_refused[0].reason,
        Unresolved::Unsupported(_)
    ));
    // Heal also names the HP gap.
    let h = evaluate_step(&s, &cfg(), &legal, Step::Heal);
    assert_eq!(h.also_refused[0].precondition, "hero.hp");
}

#[test]
fn the_hamlet_opens_the_prep_screen_before_choosing_a_quest() {
    let mut g = Game::after_expedition();
    g.popups.clear();
    g.screen = Screen::Town;
    g.stash.clear();
    g.gold = 1000;
    g.heirlooms.clear();
    g.upgrades.clear();
    let log = drive(&mut g, &cfg());
    let nav_i = log
        .ops
        .iter()
        .position(|o| o.kind == ActionKind::Navigate)
        .expect("navigate");
    let quest_i = log
        .ops
        .iter()
        .position(|o| o.kind == ActionKind::ChooseQuest)
        .unwrap();
    assert!(nav_i < quest_i);
    let nav = &log.ops[nav_i];
    assert_eq!(nav.reason, reason::OPEN_PREP);
    // The prep button shares a pixel with embark: never auto-tier eligible.
    assert!(!nav.auto_tier_eligible);
}

// ---------------------------------------------------------------------------
// Legality (rule 2) and determinism

#[test]
fn an_op_outside_the_legal_list_is_refused_never_emitted() {
    let s = hamlet();
    // Only the done entry is legal: no step may emit an op of its own.
    let legal = vec![done_action()];
    let v = plan_visit(&s, &cfg(), &legal);
    for sp in &v.steps {
        assert!(
            !matches!(sp.state, StepState::Ready(ref op) if op.kind != ActionKind::Navigate),
            "{sp:?}"
        );
    }
    // A popup button that is not offered is refused as not legal.
    let mut p = hamlet();
    p.screen = Some(Screen::Popup);
    p.popup = Some(PopupState::Open(PopupKind::Result));
    let st = evaluate_step(&p, &cfg(), &[], Step::DismissPopups).state;
    assert_eq!(
        st,
        StepState::Refused(Refusal {
            step: Step::DismissPopups,
            reason: Unresolved::NoLegalAction,
            precondition: "action_legal"
        })
    );
}

#[test]
fn the_same_snapshot_gives_the_same_visit() {
    let s = hamlet();
    let legal = legal_union(&s);
    let a = plan_visit(&s, &cfg(), &legal);
    let b = plan_visit(&s, &cfg(), &legal);
    assert_eq!(a, b);
}

#[test]
fn the_machine_stalls_instead_of_repeating_an_op_that_changed_nothing() {
    let g = Game::after_expedition();
    let log = drive_visit(
        &cfg(),
        g.snapshot(),
        legal_union,
        |_op, _snap| {}, // the press had no effect
        10,
    );
    assert!(matches!(log.end, VisitEnd::Stalled(_)), "{:?}", log.end);
    assert_eq!(log.ops.len(), 1);
}

#[test]
fn step_table_is_complete_and_every_op_kind_is_known_to_the_router() {
    let numbers: Vec<u8> = Step::ALL.iter().map(|s| s.number()).collect();
    assert_eq!(numbers, (1..=10).collect::<Vec<u8>>());
    let names: BTreeSet<&str> = Step::ALL.iter().map(|s| s.name()).collect();
    assert_eq!(names.len(), 10);
    let req: Vec<Step> = Step::ALL.iter().copied().filter(|s| s.required()).collect();
    assert_eq!(
        req,
        [
            Step::DismissPopups,
            Step::ChooseQuest,
            Step::ChooseParty,
            Step::Provisions,
            Step::Embark
        ]
    );
    // Every op kind the loop emits is on a town or prep allowlist of the
    // router (or is a popup choice).
    let town = crate::router::allowed_kinds(crate::ModuleId::Town);
    let prep = crate::router::allowed_kinds(crate::ModuleId::Prep);
    let mut g = Game::new_game();
    let log = drive(&mut g, &cfg());
    for o in &log.ops {
        assert!(
            o.kind == ActionKind::DialogChoice || town.contains(&o.kind) || prep.contains(&o.kind),
            "{:?}",
            o.kind
        );
    }
}

#[test]
fn recruit_ops_use_the_town_modules_action_schema() {
    let mut g = Game::new_game();
    let log = drive(&mut g, &cfg());
    let r = log
        .ops
        .iter()
        .find(|o| o.kind == ActionKind::Recruit)
        .unwrap();
    assert_eq!(r.action, recruit_action("o_b"));
    assert_eq!(r.target, "offer=o_b");
}

#[test]
fn every_way_an_expedition_can_end_leads_back_to_an_embark() {
    for end in [
        ExpeditionEnd::Cleared,
        ExpeditionEnd::Retreated,
        ExpeditionEnd::Abandoned,
        ExpeditionEnd::PartyWiped,
    ] {
        let mut g = Game::after_expedition();
        g.arrival = Arrival::AfterExpedition(end);
        // A retreat, an abandon or a wipe pays no quest reward: no loot
        // window; only the result screen.
        g.popups = if end == ExpeditionEnd::Cleared {
            vec![PopupKind::Result, PopupKind::Loot]
        } else {
            vec![PopupKind::Result]
        };
        if end == ExpeditionEnd::PartyWiped {
            // One survivor and three recruits on offer: a full party again.
            g.heroes.truncate(1);
            g.offers = vec![offer("o_a", 1.0), offer("o_b", 2.0), offer("o_c", 3.0)];
        }
        let log = drive(&mut g, &cfg());
        assert_eq!(log.end, VisitEnd::Embarked, "{end:?}: {log:#?}");
        let takes = log.ops.iter().filter(|o| o.reason == reason::LOOT).count();
        assert_eq!(takes, usize::from(end == ExpeditionEnd::Cleared), "{end:?}");
    }
}

#[test]
fn treatment_never_shrinks_the_party_below_the_minimum() {
    // Four idle heroes, no recruit on offer: treating one would leave three.
    let mut g = Game::after_expedition();
    g.popups.clear();
    g.screen = Screen::Town;
    g.heroes.truncate(4);
    g.offers.clear();
    let s = g.snapshot();
    assert!(matches!(
        state_of(&s, Step::Heal),
        StepState::Complete(why) if why.contains("minimum party size")
    ));
    // A recruit on offer makes room for the treatment.
    let mut g2 = g.clone();
    g2.offers = vec![offer("o_a", 1.0)];
    let s2 = g2.snapshot();
    assert!(matches!(state_of(&s2, Step::Heal), StepState::Ready(_)));
    // An unread status makes the count unknown: refused by name.
    let mut s3 = s2.clone();
    s3.town.heroes[0].status = None;
    expect_refused(
        "hero status (heal)",
        &s3,
        Step::Heal,
        Unresolved::MissingInput("hero.status"),
    );
}

// ---------------------------------------------------------------------------
// QA review fixes (2026-12-15): guards, boundaries, mutation survivors

/// The same list without the actions `drop` matches.
fn legal_without(s: &TownSnapshot, drop: impl Fn(&Action) -> bool) -> Vec<Action> {
    legal_union(s).into_iter().filter(|a| !drop(a)).collect()
}

fn is_recruit(a: &Action) -> bool {
    a.typed_kind() == Some(ActionKind::Recruit)
}

/// Four idle heroes in the hamlet, `cap` roster slots, these offers.
fn four_idle(cap: u32, offers: Vec<RecruitOffer>) -> TownSnapshot {
    let mut g = Game::after_expedition();
    g.popups.clear();
    g.screen = Screen::Town;
    g.heroes.truncate(4);
    g.cap = cap;
    g.offers = offers;
    g.snapshot()
}

#[test]
fn the_heal_guard_counts_only_recruits_that_are_legal() {
    // Four idle heroes and one offer. With the recruit legal, a treatment may
    // go ahead (the recruit refills the party); with it not legal the offer
    // cannot refill anything, so no hero is treated.
    let s = four_idle(6, vec![offer("o_a", 1.0)]);
    assert!(matches!(state_of(&s, Step::Heal), StepState::Ready(_)));
    let legal = legal_without(&s, is_recruit);
    match evaluate_step(&s, &cfg(), &legal, Step::Heal).state {
        StepState::Complete(why) => assert!(why.contains("minimum party size"), "{why}"),
        other => panic!("{other:?}"),
    }
    // An offer whose class need is not read cannot be taken by the fill rule
    // either, so it does not count.
    let mut unread = s.clone();
    for o in unread.town.offers.iter_mut().flatten() {
        o.class_need = None;
    }
    assert!(matches!(
        state_of(&unread, Step::Heal),
        StepState::Complete(_)
    ));
}

#[test]
fn the_heal_guard_counts_recruits_only_up_to_the_roster_cap() {
    let offers = vec![offer("o_a", 1.0), offer("o_b", 2.0), offer("o_c", 3.0)];
    // Roster full (cap 4): no recruit can be added, so no treatment.
    let full = four_idle(4, offers.clone());
    assert!(matches!(
        state_of(&full, Step::Heal),
        StepState::Complete(_)
    ));
    // One free slot: one recruit counts (3 idle after treating + 1 = 4).
    let one = four_idle(5, offers.clone());
    assert!(matches!(state_of(&one, Step::Heal), StepState::Ready(_)));
    // Room for the offers, none needed beyond the first: ready as well.
    let many = four_idle(8, offers);
    assert!(matches!(state_of(&many, Step::Heal), StepState::Ready(_)));
}

#[test]
fn fill_party_takes_the_next_legal_offer_when_the_best_is_not_legal() {
    let mut g = Game::new_game();
    g.popups.clear();
    g.screen = Screen::Town;
    g.offers = vec![
        offer("o_low", 1.0),
        offer("o_best", 9.0),
        offer("o_mid", 3.0),
    ];
    let s = g.snapshot();
    let legal = legal_without(&s, |a| *a == recruit_action("o_best"));
    match evaluate_step(&s, &cfg(), &legal, Step::Roster).state {
        StepState::Ready(op) => {
            assert_eq!(op.action, recruit_action("o_mid"));
            assert_eq!(op.reason, reason::FILL_PARTY);
            assert_eq!(op.percent_kind, PercentKind::RuleUncalibrated);
        }
        other => panic!("{other:?}"),
    }
    // No legal offer at all: refused as not legal, never an illegal press.
    let none = legal_without(&s, is_recruit);
    assert_eq!(
        evaluate_step(&s, &cfg(), &none, Step::Roster).state,
        StepState::Refused(Refusal {
            step: Step::Roster,
            reason: Unresolved::NoLegalAction,
            precondition: "action_legal"
        })
    );
}

#[test]
fn fill_party_refuses_when_a_legal_offer_cannot_be_ranked() {
    let mut g = Game::new_game();
    g.popups.clear();
    g.screen = Screen::Town;
    let mut s = g.snapshot();
    // One legal offer has no class need: choosing among the others is a guess.
    s.town.offers.as_mut().unwrap()[0].class_need = None;
    expect_refused(
        "legal offer unread",
        &s,
        Step::Roster,
        Unresolved::MissingInput("offer.class_need"),
    );
    // The same offer, not legal: it cannot be pressed, so it does not matter.
    let legal = legal_without(&s, |a| *a == recruit_action("o_a"));
    assert!(matches!(
        evaluate_step(&s, &cfg(), &legal, Step::Roster).state,
        StepState::Ready(_)
    ));
}

/// Four heroes (stress 70, 20, 10, 5), prep screen, nothing selected.
fn four_hero_prep() -> TownSnapshot {
    let mut g = Game::after_expedition();
    g.popups.clear();
    g.screen = Screen::Prep;
    g.heroes.truncate(4);
    g.snapshot()
}

#[test]
fn the_stress_ceiling_is_inclusive() {
    let s = four_hero_prep();
    let legal = legal_union(&s);
    let at = |max: u16| TownLoopConfig {
        max_party_stress: Some(max),
        ..cfg()
    };
    // Exactly at the ceiling is allowed (the 70 stress hero is in the party).
    match evaluate_step(&s, &at(70), &legal, Step::ChooseParty).state {
        StepState::Ready(op) => assert_eq!(op.kind, ActionKind::SetParty),
        other => panic!("{other:?}"),
    }
    // One above the ceiling is refused by name.
    match evaluate_step(&s, &at(69), &legal, Step::ChooseParty).state {
        StepState::Refused(r) => assert_eq!(r.precondition, "party_stress"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_quest_already_chosen_is_kept_even_when_another_ranks_higher() {
    // Enough candidate plans that both quests are among them (with the default
    // 40 the better quest fills the whole list and the other has no plan).
    let c = TownLoopConfig {
        prep: PrepConfig {
            max_candidates: 400,
            ..PrepConfig::default()
        },
        ..cfg()
    };
    let s = prep_screen();
    let legal = legal_union(&s);
    let state = |s: &TownSnapshot| evaluate_step(s, &c, &legal, Step::ChooseQuest).state;
    // The quest the plan would pick on its own.
    let best = match state(&s) {
        StepState::Ready(op) => str_of(&op.action, "quest").to_string(),
        other => panic!("{other:?}"),
    };
    let other = ["short", "medium"]
        .into_iter()
        .find(|q| *q != best)
        .unwrap();
    let mut kept = s.clone();
    let mut sel = kept.prep.selection.clone().unwrap();
    sel.quest = Some(other.to_string());
    kept.prep.selection = Some(sel);
    // Complete, not a switch back to the better one; the later steps then
    // plan for the kept quest.
    assert!(matches!(state(&kept), StepState::Complete(_)));
    let eval = Eval {
        snap: &kept,
        cfg: &c,
        legal: &legal,
        committed: OnceCell::new(),
    };
    assert_eq!(eval.committed().as_ref().unwrap().plan.quest, other);
    // The quest the plan picked stays picked too.
    let mut same = s.clone();
    let mut sel = same.prep.selection.clone().unwrap();
    sel.quest = Some(best.clone());
    same.prep.selection = Some(sel);
    assert!(matches!(state(&same), StepState::Complete(_)));
}

#[test]
fn the_chosen_party_does_not_flip_during_a_visit() {
    // Every prep-screen snapshot of a visit commits to the same quest and
    // party, whatever the trinkets and the cart do in between.
    let mut game = Game::after_expedition();
    game.popups.clear();
    game.screen = Screen::Town;
    let c = cfg();
    let start = game.snapshot();
    let cell = std::cell::RefCell::new(game);
    let mut seen: Vec<(String, Vec<String>)> = Vec::new();
    let log = drive_visit(
        &c,
        start,
        legal_union,
        |op, snap| {
            let mut g = cell.borrow_mut();
            g.apply(op);
            *snap = g.snapshot();
            if snap.screen == Some(Screen::Prep) {
                let legal = legal_union(snap);
                let eval = Eval {
                    snap,
                    cfg: &c,
                    legal: &legal,
                    committed: OnceCell::new(),
                };
                if let Ok(cm) = eval.committed() {
                    seen.push((cm.plan.quest.clone(), cm.plan.party.clone()));
                }
            }
        },
        64,
    );
    assert_eq!(log.end, VisitEnd::Embarked);
    assert!(seen.len() >= 6, "{} prep snapshots", seen.len());
    assert!(seen.windows(2).all(|w| w[0] == w[1]), "{seen:?}");
    // Each party slot was pressed exactly once.
    let sets: Vec<&TownOp> = log
        .ops
        .iter()
        .filter(|o| o.kind == ActionKind::SetParty)
        .collect();
    assert_eq!(sets.len(), seen[0].1.len());
}

#[test]
fn a_dismissal_is_never_pressed_when_its_recruit_is_not_legal() {
    let mut g = Game::after_expedition();
    g.popups.clear();
    g.screen = Screen::Town;
    g.cap = 5;
    g.heroes.iter_mut().for_each(|h| h.worth = 5.0);
    g.heroes[4].worth = 0.01;
    g.offers = vec![offer("o_strong", 9.0)];
    let s = g.snapshot();
    let c = TownLoopConfig {
        allow_dismiss: true,
        ..cfg()
    };
    // Legal with its recruit: the pair starts with the dismissal ...
    assert!(matches!(
        evaluate_step(&s, &c, &legal_union(&s), Step::Roster).state,
        StepState::Ready(ref op) if op.kind == ActionKind::DismissHero
    ));
    // ... without the recruit, the dismissal alone is never pressed (the loop
    // relies on `town::plan` for this; the test fails if that guarantee goes).
    let legal = legal_without(&s, is_recruit);
    assert!(!matches!(
        evaluate_step(&s, &c, &legal, Step::Roster).state,
        StepState::Ready(_)
    ));
}

#[test]
fn a_loot_window_is_taken_only_after_a_cleared_expedition() {
    for arrival in [
        Arrival::NewGame,
        Arrival::AfterExpedition(ExpeditionEnd::Cleared),
        Arrival::AfterExpedition(ExpeditionEnd::Retreated),
        Arrival::AfterExpedition(ExpeditionEnd::Abandoned),
        Arrival::AfterExpedition(ExpeditionEnd::PartyWiped),
    ] {
        let mut s = hamlet();
        s.arrival = Some(arrival);
        s.screen = Some(Screen::Popup);
        s.popup = Some(PopupState::Open(PopupKind::Loot));
        match (arrival, state_of(&s, Step::CollectLoot)) {
            (Arrival::AfterExpedition(ExpeditionEnd::Cleared), StepState::Ready(op)) => {
                assert_eq!(op.action.params["button"], ParamValue::from("take_all"));
            }
            (Arrival::AfterExpedition(ExpeditionEnd::Cleared), other) => panic!("{other:?}"),
            (_, StepState::Refused(r)) => {
                assert!(
                    matches!(r.reason, Unresolved::Unsupported(_)),
                    "{arrival:?}"
                );
                assert_eq!(r.precondition, "arrival");
            }
            (_, other) => panic!("{arrival:?}: {other:?}"),
        }
        // The whole visit never presses take_all outside a cleared quest.
        let v = plan_visit(&s, &cfg(), &legal_union(&s));
        let takes = v
            .steps
            .iter()
            .any(|p| matches!(&p.state, StepState::Ready(op) if op.reason == reason::LOOT));
        assert_eq!(
            takes,
            arrival == Arrival::AfterExpedition(ExpeditionEnd::Cleared),
            "{arrival:?}"
        );
    }
    // Arrival unread: refused by name.
    let mut s = hamlet();
    s.arrival = None;
    s.screen = Some(Screen::Popup);
    s.popup = Some(PopupState::Open(PopupKind::Loot));
    expect_refused(
        "arrival (loot)",
        &s,
        Step::CollectLoot,
        Unresolved::MissingInput("arrival"),
    );
}

/// The snapshot just before the embark press of a driven visit.
fn before_embark() -> TownSnapshot {
    let mut game = Game::after_expedition();
    game.popups.clear();
    game.screen = Screen::Town;
    let start = game.snapshot();
    let cell = std::cell::RefCell::new(game);
    let mut last = None;
    let log = drive_visit(
        &cfg(),
        start,
        legal_union,
        |op, snap| {
            if op.kind == ActionKind::Embark {
                last = Some(snap.clone());
            }
            let mut g = cell.borrow_mut();
            g.apply(op);
            *snap = g.snapshot();
        },
        64,
    );
    assert_eq!(log.end, VisitEnd::Embarked);
    last.expect("the visit embarked")
}

#[test]
fn embark_rechecks_quest_party_and_cart_itself() {
    let ready = before_embark();
    assert!(matches!(
        state_of(&ready, Step::Embark),
        StepState::Ready(_)
    ));
    // Nothing selected at all.
    let empty = prep_screen();
    assert!(!matches!(
        state_of(&empty, Step::Embark),
        StepState::Ready(_)
    ));
    // Each part missing on its own.
    let mutations: Vec<(&str, Mutate)> = vec![
        ("quest", |s| {
            s.prep.selection.as_mut().unwrap().quest = None;
        }),
        ("party", |s| {
            s.prep.selection.as_mut().unwrap().party[0] = None;
        }),
        ("cart", |s| {
            s.prep.selection.as_mut().unwrap().provisions.clear();
        }),
    ];
    for (label, m) in mutations {
        let mut s = ready.clone();
        m(&mut s);
        match state_of(&s, Step::Embark) {
            StepState::Refused(r) => {
                assert_eq!(r.step, Step::Embark, "{label}");
                assert_eq!(r.precondition, "selection_matches_plan", "{label}");
            }
            other => panic!("{label}: {other:?}"),
        }
    }
    // The visit never reaches embark on a partial selection.
    let v = plan_visit(&empty, &cfg(), &legal_union(&empty));
    assert_ne!(v.current, Step::Embark);
}

#[test]
fn unread_policy_or_selection_is_named_in_the_provisions_refusal() {
    // (These are caught by the prep plan first; the names must not be "shop".)
    for (label, m, name) in [
        (
            "policy",
            (|s: &mut TownSnapshot| s.prep.policy = None) as Mutate,
            "policy",
        ),
        (
            "selection",
            (|s: &mut TownSnapshot| s.prep.selection = None) as Mutate,
            "selection",
        ),
    ] {
        let mut s = prep_screen();
        m(&mut s);
        expect_refused(label, &s, Step::Provisions, Unresolved::MissingInput(name));
    }
}

#[test]
fn the_games_dismiss_confirmation_halts_the_visit() {
    // allow_dismiss presses a dismissal; the game then asks yes/no, which no
    // rule answers: the visit halts at step 1 and a human decides.
    let mut s = hamlet();
    s.screen = Some(Screen::Popup);
    s.popup = Some(PopupState::Open(PopupKind::Confirm));
    let c = TownLoopConfig {
        allow_dismiss: true,
        ..cfg()
    };
    let v = plan_visit(&s, &c, &legal_union(&s));
    match v.next() {
        Next::Halted(r) => {
            assert_eq!(r.step, Step::DismissPopups);
            assert_eq!(r.precondition, "popup_kind");
        }
        other => panic!("{other:?}"),
    }
}
