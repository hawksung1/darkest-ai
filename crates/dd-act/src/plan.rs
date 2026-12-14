//! The trusted mapping from a legalized action to clicks.
//!
//! [`build_plan`] is the only way to make a [`ClickPlan`]. It takes a
//! [`LegalAction`] (proof that `enforce_legal` ran for an observation) and a
//! [`PlanContext`] (facts the screen reader supplied: the coarse screen, the
//! sub-screen, where ids sit on the current lists). Nothing a planning
//! module says about clicks is read: the mapping from kind and parameters to
//! registry targets is in this file, parameters outside the kind's
//! vocabulary make the plan empty, ids become positions only through the
//! context's lookups, and anything unmapped, unread or inconsistent gives an
//! **empty plan = no click**.
//!
//! Invariants checked by [`ClickPlan::validate`] on every plan:
//! - at most [`MAX_STEPS`] clicks, the first on the screen the context says;
//! - a plan with a `Commit` click is of a kind that no phase runs without
//!   the user's confirm (`ActionKind::auto_eligible` is false everywhere);
//! - a plan of an auto-eligible kind (combat skill, move, pass) has only
//!   combat clicks and no `Commit`;
//! - a `navigate` plan has only pure-UI clicks.

use std::collections::BTreeMap;

use dd_core::{Action, ActionKind, LegalAction, ParamValue, Phase, Screen};
use dd_ui::AnchorId;
use dd_ui::clickables::ScreenContext;

use crate::target::{Effect, Own, SubScreen, TargetId};

/// Longest plan. A longer one (a purchase of many units) is refused, never
/// truncated.
pub const MAX_STEPS: usize = 12;

/// One click of a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClickStep {
    pub target: TargetId,
}

/// Ordered clicks that carry out one legal action. Empty = no click.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ClickPlan {
    kind: Option<ActionKind>,
    steps: Vec<ClickStep>,
}

impl ClickPlan {
    /// No click.
    pub fn empty() -> ClickPlan {
        ClickPlan::default()
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    pub fn steps(&self) -> &[ClickStep] {
        &self.steps
    }

    pub fn kind(&self) -> Option<ActionKind> {
        self.kind
    }

    /// Checks the invariants listed in the module docs.
    pub fn validate(&self, screen: Screen) -> Result<(), &'static str> {
        let kind = self.kind.ok_or("plan without a kind")?;
        if self.steps.is_empty() {
            return Err("empty plan");
        }
        if self.steps.len() > MAX_STEPS {
            return Err("plan too long");
        }
        let phases = [Phase::Town, Phase::Dungeon, Phase::Combat];
        let auto = phases.iter().any(|&p| kind.auto_eligible(p));
        for (i, s) in self.steps.iter().enumerate() {
            let sc = s.target.screen().ok_or("target without a screen")?;
            if i == 0 && sc != screen {
                return Err("first click is not on the current screen");
            }
            let effect = s.target.effect();
            if effect == Effect::Commit && auto {
                return Err("a commit click in an auto-eligible kind");
            }
            if auto && sc != Screen::Combat {
                return Err("an auto-eligible kind must click on the combat screen only");
            }
            if kind == ActionKind::Navigate && effect != Effect::Ui {
                return Err("navigate must click pure UI only");
            }
        }
        Ok(())
    }
}

/// How a skill picks its target on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillSide {
    /// Click an enemy rank (1-4).
    Enemy,
    /// Click an ally rank (1-4).
    Ally,
    /// Self or area: no second click.
    SelfOrArea,
}

/// Where a combat skill sits on the skill bar and what it targets, read
/// from the screen/save by the reader (never from the action).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkillInfo {
    /// Skill bar slot 1-4.
    pub slot: u8,
    pub side: SkillSide,
}

/// Positions of ids on the current lists, supplied by the reader. A missing
/// entry means "not read": the plan is empty. All positions are 1-based.
#[derive(Debug, Clone, Default)]
pub struct Lookups {
    /// Combat skill id -> skill bar slot and target side.
    pub skills: BTreeMap<String, SkillInfo>,
    /// Hero id -> row on the current roster / picker list.
    pub hero_rows: BTreeMap<String, u8>,
    /// Hero id -> portrait rank 1-4 (party in the dungeon, camp, prep).
    pub party_ranks: BTreeMap<String, u8>,
    /// Quest id -> card on the embark map.
    pub quests: BTreeMap<String, u8>,
    /// Trinket id -> position in the stash.
    pub trinkets: BTreeMap<String, u8>,
    /// Provision item id -> row of the shop.
    pub provisions: BTreeMap<String, u8>,
    /// (building, node id) -> upgrade tree position.
    pub upgrade_nodes: BTreeMap<(String, String), u8>,
    /// (building, activity id) -> position in the building's list.
    pub activities: BTreeMap<(String, String), u8>,
    /// (hero id, camp skill id) -> camp skill bar position.
    pub camp_skills: BTreeMap<(String, String), u8>,
    /// Meal tier id (`meals_table` type) -> button position.
    pub meals: BTreeMap<String, u8>,
    /// Recruit offer id -> stage coach card.
    pub offers: BTreeMap<String, u8>,
    /// (hero id, guild skill id) -> guild skill position.
    pub guild_skills: BTreeMap<(String, String), u8>,
}

/// What the screen reader says right now, for building a plan.
#[derive(Debug, Clone)]
pub struct PlanContext {
    /// The recognized coarse screen.
    pub screen: Screen,
    /// The recognized sub-screen, if the reader knows it.
    pub sub: Option<SubScreen>,
    pub lookups: Lookups,
}

impl PlanContext {
    pub fn new(screen: Screen) -> Self {
        PlanContext {
            screen,
            sub: None,
            lookups: Lookups::default(),
        }
    }

    pub fn with_sub(mut self, sub: SubScreen) -> Self {
        self.sub = Some(sub);
        self
    }
}

/// The plan for `legal`, or the empty plan (no click) when it cannot be
/// built. The single entry from an action to clicks.
pub fn build_plan(legal: &LegalAction, ctx: &PlanContext) -> ClickPlan {
    try_build(legal, ctx).unwrap_or_default()
}

type Why = &'static str;

/// Like [`build_plan`], with the reason for an empty plan.
pub fn try_build(legal: &LegalAction, ctx: &PlanContext) -> Result<ClickPlan, Why> {
    let a = legal.action();
    let kind = a.typed_kind().ok_or("unknown action kind")?;
    match (ctx.screen, legal.phase()) {
        (Screen::Combat, Phase::Combat) => {}
        (Screen::Combat, _) | (_, Phase::Combat) => {
            return Err("screen and phase disagree about combat");
        }
        _ => {}
    }
    let steps = steps_for(kind, a, ctx)?;
    let plan = ClickPlan {
        kind: Some(kind),
        steps: steps
            .into_iter()
            .map(|target| ClickStep { target })
            .collect(),
    };
    plan.validate(ctx.screen)?;
    Ok(plan)
}

/// Parameter reader that refuses names outside the kind's vocabulary.
struct P<'a>(&'a Action);

impl<'a> P<'a> {
    fn new(a: &'a Action, allowed: &[&str]) -> Result<Self, Why> {
        if a.params.keys().all(|k| allowed.contains(&k.as_str())) {
            Ok(P(a))
        } else {
            Err("parameter outside the kind's vocabulary")
        }
    }

    fn has(&self, k: &str) -> bool {
        self.0.params.contains_key(k)
    }

    fn s(&self, k: &str) -> Result<&'a str, Why> {
        match self.0.params.get(k) {
            Some(ParamValue::Str(v)) if !v.is_empty() => Ok(v.as_str()),
            _ => Err("missing or non-string parameter"),
        }
    }

    fn so(&self, k: &str) -> Result<Option<&'a str>, Why> {
        if self.has(k) {
            self.s(k).map(Some)
        } else {
            Ok(None)
        }
    }

    fn i(&self, k: &str) -> Result<i64, Why> {
        match self.0.params.get(k) {
            Some(ParamValue::Int(v)) => Ok(*v),
            _ => Err("missing or non-integer parameter"),
        }
    }

    fn io(&self, k: &str) -> Result<Option<i64>, Why> {
        if self.has(k) {
            self.i(k).map(Some)
        } else {
            Ok(None)
        }
    }
}

fn idx(n: i64, max: u8) -> Result<u8, Why> {
    u8::try_from(n)
        .ok()
        .filter(|v| (1..=max).contains(v))
        .ok_or("index out of range")
}

fn look(m: Option<&u8>) -> Result<u8, Why> {
    m.copied().ok_or("id not found on the current list")
}

fn need(ctx: &PlanContext, screens: &[Screen]) -> Result<(), Why> {
    if screens.contains(&ctx.screen) {
        Ok(())
    } else {
        Err("action not available on this screen")
    }
}

fn combat(id: AnchorId) -> TargetId {
    TargetId::Ui(ScreenContext::Combat, id)
}

fn dungeon(id: AnchorId) -> TargetId {
    TargetId::Ui(ScreenContext::DungeonExplore, id)
}

fn popup(id: AnchorId) -> TargetId {
    TargetId::Ui(ScreenContext::Popup, id)
}

fn building(name: &str) -> Result<(Own, SubScreen), Why> {
    Ok(match name {
        "abbey" => (Own::TownAbbey, SubScreen::Abbey),
        "tavern" => (Own::TownTavern, SubScreen::Tavern),
        "sanitarium" => (Own::TownSanitarium, SubScreen::Sanitarium),
        "blacksmith" => (Own::TownBlacksmith, SubScreen::Blacksmith),
        "guild" => (Own::TownGuild, SubScreen::Guild),
        "nomad_wagon" => (Own::TownNomadWagon, SubScreen::NomadWagon),
        "stage_coach" => (Own::TownStageCoach, SubScreen::StageCoach),
        "survivalist" => (Own::TownSurvivalist, SubScreen::Survivalist),
        "graveyard" => (Own::TownGraveyard, SubScreen::Graveyard),
        _ => return Err("unknown building"),
    })
}

/// The click that gets into a building: none when already inside it, the
/// hamlet hotspot from the hamlet, otherwise no plan (the plan never
/// guesses where the player is).
fn enter(ctx: &PlanContext, b: (Own, SubScreen)) -> Result<Option<TargetId>, Why> {
    match ctx.sub {
        Some(s) if s == b.1 => Ok(None),
        Some(SubScreen::Hamlet) => Ok(Some(TargetId::own(b.0))),
        _ => Err("start from the hamlet or inside the building"),
    }
}

fn steps_for(kind: ActionKind, a: &Action, ctx: &PlanContext) -> Result<Vec<TargetId>, Why> {
    use ActionKind as K;
    let l = &ctx.lookups;
    let mut v: Vec<TargetId> = Vec::new();
    match kind {
        // ---- combat -------------------------------------------------
        K::Skill => {
            need(ctx, &[Screen::Combat])?;
            let p = P::new(a, &["id", "level", "target"])?;
            let info = l.skills.get(p.s("id")?).ok_or("skill not on the bar")?;
            let t = p.i("target")?;
            v.push(combat(AnchorId::SkillSlot(idx(i64::from(info.slot), 4)?)));
            match (info.side, t > 0) {
                (SkillSide::Enemy, true) => v.push(combat(AnchorId::EnemyRank(idx(t, 4)?))),
                (SkillSide::Ally, true) => v.push(combat(AnchorId::HeroRank(idx(t, 4)?))),
                (SkillSide::SelfOrArea, false) => {}
                _ => return Err("skill target does not match the skill's side"),
            }
        }
        K::Move => {
            need(ctx, &[Screen::Combat])?;
            let p = P::new(a, &["target"])?;
            v.push(combat(AnchorId::MoveButton));
            v.push(combat(AnchorId::HeroRank(idx(p.i("target")?, 4)?)));
        }
        K::Pass => {
            need(ctx, &[Screen::Combat])?;
            P::new(a, &[])?;
            v.push(combat(AnchorId::PassButton));
        }
        K::Retreat => {
            need(ctx, &[Screen::Combat])?;
            P::new(a, &[])?;
            v.push(combat(AnchorId::RetreatButton));
        }
        K::UseItem => {
            need(ctx, &[Screen::Combat, Screen::DungeonExplore])?;
            P::new(a, &["id", "slot", "target"])?;
            let slot = a.item_slot().ok_or("item slot missing")?;
            let n = idx(i64::from(slot) + 1, 16)?;
            let target = a.item_target();
            if a.params.contains_key("target") && target.is_none() {
                return Err("bad item target");
            }
            if ctx.screen == Screen::Combat {
                v.push(combat(AnchorId::InventorySlot(n)));
                if let Some(r) = target {
                    v.push(combat(AnchorId::HeroRank(r)));
                }
            } else {
                v.push(dungeon(AnchorId::InventorySlot(n)));
                if let Some(r) = target {
                    v.push(TargetId::nth(Own::DungeonHero, r));
                }
            }
        }
        // ---- dungeon ------------------------------------------------
        K::Walk => {
            need(ctx, &[Screen::DungeonExplore])?;
            let p = P::new(a, &["dir", "to", "rank"])?;
            let given = [p.has("dir"), p.has("to"), p.has("rank")];
            if given.iter().filter(|g| **g).count() != 1 {
                return Err("walk needs exactly one of dir, to, rank");
            }
            if let Some(d) = p.so("dir")? {
                v.push(TargetId::own(match d {
                    "ahead" => Own::HallwayAhead,
                    "back" => Own::HallwayBack,
                    _ => return Err("unknown walk direction"),
                }));
            } else if let Some(t) = p.so("to")? {
                if t != "door" {
                    return Err("unknown walk destination");
                }
                v.push(TargetId::own(Own::Door));
            } else {
                v.push(dungeon(AnchorId::WalkMapTarget(idx(p.i("rank")?, 3)?)));
            }
        }
        K::Interact => {
            let p = P::new(a, &["object", "with", "slot"])?;
            match p.s("object")? {
                obj @ ("curio" | "trap" | "obstacle") => {
                    need(ctx, &[Screen::DungeonExplore])?;
                    let target = TargetId::own(match obj {
                        "curio" => Own::Curio,
                        "trap" => Own::Trap,
                        _ => Own::Obstacle,
                    });
                    match p.s("with")? {
                        "hand" if !p.has("slot") => {}
                        "item" => {
                            let n = idx(p.i("slot")? + 1, 16)?;
                            v.push(dungeon(AnchorId::InventorySlot(n)));
                        }
                        _ => return Err("bad interaction mode"),
                    }
                    v.push(target);
                }
                "loot" => {
                    need(ctx, &[Screen::Popup])?;
                    if p.s("with")? != "item" {
                        return Err("loot is taken by item or with dialog_choice take_all");
                    }
                    v.push(TargetId::nth(Own::LootItem, idx(p.i("slot")? + 1, 8)?));
                }
                _ => return Err("unknown interaction object"),
            }
        }
        K::Camp => {
            need(ctx, &[Screen::DungeonExplore])?;
            P::new(a, &[])?;
            v.push(TargetId::own(Own::DungeonCamp));
        }
        K::Abandon => {
            need(ctx, &[Screen::DungeonExplore])?;
            P::new(a, &[])?;
            v.push(TargetId::own(Own::DungeonRetreat));
            v.push(TargetId::own(Own::DungeonRetreatConfirm));
        }
        K::EnterBoss => {
            need(ctx, &[Screen::DungeonExplore])?;
            P::new(a, &[])?;
            v.push(TargetId::own(Own::BossDoor));
        }
        // ---- camp ---------------------------------------------------
        K::Meal => {
            need(ctx, &[Screen::Camp])?;
            let p = P::new(a, &["tier"])?;
            let n = idx(i64::from(look(l.meals.get(p.s("tier")?))?), 4)?;
            v.push(TargetId::nth(Own::CampMeal, n));
        }
        K::CampSkill => {
            need(ctx, &[Screen::Camp])?;
            let p = P::new(a, &["hero", "skill", "target"])?;
            let hero = p.s("hero")?;
            let rank = look(l.party_ranks.get(hero))?;
            let skill = look(
                l.camp_skills
                    .get(&(hero.to_string(), p.s("skill")?.to_string())),
            )?;
            v.push(TargetId::nth(Own::CampHero, idx(i64::from(rank), 4)?));
            v.push(TargetId::nth(Own::CampSkill, idx(i64::from(skill), 7)?));
            if let Some(t) = p.so("target")? {
                let r = look(l.party_ranks.get(t))?;
                v.push(TargetId::nth(Own::CampTarget, idx(i64::from(r), 4)?));
            }
        }
        K::EndCamp => {
            need(ctx, &[Screen::Camp])?;
            P::new(a, &[])?;
            v.push(TargetId::own(Own::CampEnd));
        }
        // ---- popups -------------------------------------------------
        K::DialogChoice => {
            need(ctx, &[Screen::Popup])?;
            let p = P::new(a, &["button", "index"])?;
            let b = p.s("button")?;
            let t = match b {
                "close" => popup(AnchorId::PopupDismissClose),
                "continue" => popup(AnchorId::PopupDismissContinue),
                "next" => popup(AnchorId::BottomCenterButton),
                "take_all" => popup(AnchorId::LootTakeAll),
                "ok" => TargetId::own(Own::PopupOk),
                "yes" => TargetId::own(Own::PopupConfirmYes),
                "no" => TargetId::own(Own::PopupConfirmNo),
                "choice" => TargetId::nth(Own::PopupChoice, idx(p.i("index")?, 4)?),
                _ => return Err("unknown popup button"),
            };
            if b != "choice" && p.has("index") {
                return Err("index only for a choice");
            }
            v.push(t);
        }
        // ---- navigation ---------------------------------------------
        K::Navigate => {
            let p = P::new(a, &["screen", "panel"])?;
            match ctx.screen {
                Screen::Town => {
                    let s = p.s("screen")?;
                    match (s, ctx.sub) {
                        ("prep", Some(SubScreen::Hamlet)) => {
                            v.push(TargetId::Ui(
                                ScreenContext::Town,
                                AnchorId::BottomCenterButton,
                            ));
                        }
                        ("roster", Some(SubScreen::Hamlet)) => {
                            v.push(TargetId::own(Own::TownRosterOpen))
                        }
                        ("town", Some(sub)) if sub != SubScreen::Hamlet => {
                            v.push(TargetId::own(Own::TownBuildingClose));
                        }
                        (b, Some(SubScreen::Hamlet)) => v.push(TargetId::own(building(b)?.0)),
                        _ => return Err("navigation not available from this sub-screen"),
                    }
                }
                Screen::Popup => {
                    if !matches!(p.s("screen")?, "town" | "next") {
                        return Err("unknown popup navigation");
                    }
                    v.push(popup(AnchorId::BottomCenterButton));
                }
                Screen::DungeonExplore => match (p.s("panel")?, ctx.sub) {
                    ("map", Some(SubScreen::InventoryPanel)) => {
                        v.push(TargetId::own(Own::PanelMap))
                    }
                    ("inventory", Some(SubScreen::MapPanel)) => {
                        v.push(TargetId::own(Own::PanelInventory));
                    }
                    _ => return Err("panel switch not available"),
                },
                Screen::Prep => match (p.s("screen")?, ctx.sub) {
                    ("party", Some(SubScreen::PrepQuest))
                    | ("provision", Some(SubScreen::PrepParty)) => {
                        v.push(TargetId::own(Own::PrepProceed));
                    }
                    _ => return Err("prep stage change not available"),
                },
                _ => return Err("navigation not available on this screen"),
            }
            if ctx.screen != Screen::DungeonExplore && p.has("panel") {
                return Err("panel only in the dungeon");
            }
        }
        // ---- town ---------------------------------------------------
        K::Recruit => {
            need(ctx, &[Screen::Town])?;
            let p = P::new(a, &["offer"])?;
            let card = look(l.offers.get(p.s("offer")?))?;
            v.extend(enter(ctx, building("stage_coach")?)?);
            v.push(TargetId::nth(
                Own::TownRecruitCard,
                idx(i64::from(card), 9)?,
            ));
            v.push(TargetId::own(Own::TownRecruitConfirm));
        }
        K::DismissHero => {
            need(ctx, &[Screen::Town])?;
            let p = P::new(a, &["hero"])?;
            let row = look(l.hero_rows.get(p.s("hero")?))?;
            match ctx.sub {
                Some(SubScreen::Hamlet) => v.push(TargetId::own(Own::TownRosterOpen)),
                Some(SubScreen::Roster) => {}
                _ => return Err("start from the hamlet or the roster"),
            }
            v.push(TargetId::nth(Own::TownRosterHero, idx(i64::from(row), 24)?));
            v.push(TargetId::own(Own::TownHeroDismiss));
            v.push(TargetId::own(Own::TownDismissConfirm));
        }
        K::Treat => {
            need(ctx, &[Screen::Town])?;
            let p = P::new(
                a,
                &["building", "activity", "hero", "slot", "disease", "quirk"],
            )?;
            if p.has("disease") || p.has("quirk") {
                return Err("disease and quirk picks are not mapped yet");
            }
            let bname = p.s("building")?;
            let b = building(bname)?;
            if !matches!(
                b.1,
                SubScreen::Abbey | SubScreen::Tavern | SubScreen::Sanitarium
            ) {
                return Err("not a treatment building");
            }
            let row = look(l.hero_rows.get(p.s("hero")?))?;
            let act = look(
                l.activities
                    .get(&(bname.to_string(), p.s("activity")?.to_string())),
            )?;
            v.extend(enter(ctx, b)?);
            v.push(TargetId::nth(Own::TownTreatSlot, idx(p.i("slot")?, 3)?));
            v.push(TargetId::nth(Own::TownTreatHero, idx(i64::from(row), 24)?));
            v.push(TargetId::nth(
                Own::TownTreatActivity,
                idx(i64::from(act), 4)?,
            ));
            v.push(TargetId::own(Own::TownTreatConfirm));
        }
        K::Upgrade => {
            need(ctx, &[Screen::Town])?;
            let p = P::new(a, &["building", "node"])?;
            let bname = p.s("building")?;
            let b = building(bname)?;
            if matches!(
                b.1,
                SubScreen::Graveyard
                    | SubScreen::Survivalist
                    | SubScreen::NomadWagon
                    | SubScreen::StageCoach
            ) {
                return Err("upgrade tree of this building is not mapped");
            }
            let node = look(
                l.upgrade_nodes
                    .get(&(bname.to_string(), p.s("node")?.to_string())),
            )?;
            v.extend(enter(ctx, b)?);
            v.push(TargetId::nth(
                Own::TownUpgradeNode,
                idx(i64::from(node), 40)?,
            ));
            v.push(TargetId::own(Own::TownUpgradeConfirm));
        }
        K::Spend => {
            need(ctx, &[Screen::Town])?;
            let p = P::new(a, &["kind", "hero", "level", "skill"])?;
            let hero = p.s("hero")?;
            let row = idx(i64::from(look(l.hero_rows.get(hero))?), 24)?;
            match p.s("kind")? {
                k @ ("weapon" | "armour") => {
                    if p.has("skill") {
                        return Err("skill only for a guild purchase");
                    }
                    idx(p.i("level")?, 5)?;
                    v.extend(enter(ctx, building("blacksmith")?)?);
                    v.push(TargetId::nth(Own::TownBuildingHero, row));
                    v.push(TargetId::own(if k == "weapon" {
                        Own::TownSmithWeapon
                    } else {
                        Own::TownSmithArmour
                    }));
                }
                "skill" => {
                    let pos = look(
                        l.guild_skills
                            .get(&(hero.to_string(), p.s("skill")?.to_string())),
                    )?;
                    v.extend(enter(ctx, building("guild")?)?);
                    v.push(TargetId::nth(Own::TownBuildingHero, row));
                    v.push(TargetId::nth(Own::TownGuildSkill, idx(i64::from(pos), 7)?));
                }
                _ => return Err("unknown purchase kind"),
            }
            v.push(TargetId::own(Own::TownSpendConfirm));
        }
        K::SellItem => {
            need(ctx, &[Screen::Town])?;
            let p = P::new(a, &["slot"])?;
            v.extend(enter(ctx, building("nomad_wagon")?)?);
            v.push(TargetId::nth(Own::TownStashItem, idx(p.i("slot")?, 16)?));
            v.push(TargetId::own(Own::TownSellConfirm));
        }
        // ---- prep ---------------------------------------------------
        K::ChooseQuest => {
            need(ctx, &[Screen::Prep])?;
            let p = P::new(a, &["quest"])?;
            let n = look(l.quests.get(p.s("quest")?))?;
            v.push(TargetId::nth(Own::PrepQuest, idx(i64::from(n), 9)?));
        }
        K::SetParty => {
            need(ctx, &[Screen::Prep])?;
            let p = P::new(a, &["hero", "slot"])?;
            let row = look(l.hero_rows.get(p.s("hero")?))?;
            v.push(TargetId::nth(Own::PrepRosterCard, idx(i64::from(row), 24)?));
            v.push(TargetId::nth(Own::PrepPartySlot, idx(p.i("slot")?, 4)?));
        }
        K::Equip => {
            need(ctx, &[Screen::Prep])?;
            let p = P::new(a, &["hero", "trinket", "slot"])?;
            let rank = look(l.party_ranks.get(p.s("hero")?))?;
            let from = look(l.trinkets.get(p.s("trinket")?))?;
            // Two trinket slots per hero; the first when none is named
            // [unverified assumption, M-ACT-12].
            let slot = idx(p.io("slot")?.unwrap_or(1), 2)?;
            let pos = (idx(i64::from(rank), 4)? - 1) * 2 + slot;
            v.push(TargetId::nth(
                Own::PrepTrinketStash,
                idx(i64::from(from), 16)?,
            ));
            v.push(TargetId::nth(Own::PrepTrinketSlot, pos));
        }
        K::Provision => {
            need(ctx, &[Screen::Prep])?;
            let p = P::new(a, &["item", "count", "mode"])?;
            let row = idx(i64::from(look(l.provisions.get(p.s("item")?))?), 12)?;
            let n = idx(p.i("count")?, MAX_STEPS as u8)?;
            let own = match p.so("mode")? {
                None | Some("buy") => Own::PrepProvisionBuy,
                Some("sell") => Own::PrepProvisionSell,
                Some(_) => return Err("unknown provision mode"),
            };
            for _ in 0..n {
                v.push(TargetId::nth(own, row));
            }
        }
        K::Embark => {
            need(ctx, &[Screen::Prep])?;
            P::new(a, &[])?;
            v.push(TargetId::own(Own::PrepEmbark));
        }
        // Not mapped: no click.
        K::DiscardItem => return Err("discarding items is not mapped"),
        _ => return Err("kind has no click mapping"),
    }
    Ok(v)
}

#[cfg(test)]
pub(crate) mod testing {
    use dd_core::{
        Action, LegalAction, Observation, Phase, RankedAction, StateClock, enforce_legal_at,
    };

    /// A legalized action in a fresh observation of `phase`.
    pub(crate) fn legal(a: Action, phase: Phase) -> (LegalAction, StateClock) {
        let clock = StateClock::new();
        let v = clock.observe();
        let obs = Observation::empty(phase);
        let mut out = enforce_legal_at(vec![RankedAction::new(a.clone(), 1.0)], &[a], &obs, v);
        (out.pop().expect("legal").legal, clock)
    }
}

#[cfg(test)]
mod tests {
    use super::testing::legal;
    use super::*;

    fn combat_ctx() -> PlanContext {
        let mut c = PlanContext::new(Screen::Combat);
        c.lookups.skills.insert(
            "smite".into(),
            SkillInfo {
                slot: 2,
                side: SkillSide::Enemy,
            },
        );
        c.lookups.skills.insert(
            "heal".into(),
            SkillInfo {
                slot: 3,
                side: SkillSide::Ally,
            },
        );
        c.lookups.skills.insert(
            "bulwark".into(),
            SkillInfo {
                slot: 4,
                side: SkillSide::SelfOrArea,
            },
        );
        c
    }

    fn plan(a: Action, phase: Phase, ctx: &PlanContext) -> Result<Vec<TargetId>, Why> {
        let (l, _c) = legal(a, phase);
        try_build(&l, ctx).map(|p| p.steps().iter().map(|s| s.target).collect())
    }

    fn cb(id: AnchorId) -> TargetId {
        combat(id)
    }

    #[test]
    fn combat_actions_map_to_slot_then_target() {
        let c = combat_ctx();
        let skill = |id: &str, t: i64| Action::new("skill").with("id", id).with("target", t);
        assert_eq!(
            plan(skill("smite", 2), Phase::Combat, &c),
            Ok(vec![cb(AnchorId::SkillSlot(2)), cb(AnchorId::EnemyRank(2))])
        );
        assert_eq!(
            plan(skill("heal", 3), Phase::Combat, &c),
            Ok(vec![cb(AnchorId::SkillSlot(3)), cb(AnchorId::HeroRank(3))])
        );
        assert_eq!(
            plan(skill("bulwark", 0), Phase::Combat, &c),
            Ok(vec![cb(AnchorId::SkillSlot(4))])
        );
        assert_eq!(
            plan(skill("bulwark", -2), Phase::Combat, &c),
            Ok(vec![cb(AnchorId::SkillSlot(4))])
        );
        assert_eq!(
            plan(Action::new("move").with("target", 3), Phase::Combat, &c),
            Ok(vec![cb(AnchorId::MoveButton), cb(AnchorId::HeroRank(3))])
        );
        assert_eq!(
            plan(Action::new("pass"), Phase::Combat, &c),
            Ok(vec![cb(AnchorId::PassButton)])
        );
        assert_eq!(
            plan(Action::new("retreat"), Phase::Combat, &c),
            Ok(vec![cb(AnchorId::RetreatButton)])
        );
        assert_eq!(
            plan(Action::use_item_on("holy_water", 2, 1), Phase::Combat, &c),
            Ok(vec![
                cb(AnchorId::InventorySlot(3)),
                cb(AnchorId::HeroRank(1))
            ])
        );
        assert_eq!(
            plan(Action::use_item("torch", 0), Phase::Combat, &c),
            Ok(vec![cb(AnchorId::InventorySlot(1))])
        );
    }

    #[test]
    fn skill_side_and_target_must_agree_and_skill_must_be_on_the_bar() {
        let c = combat_ctx();
        let skill = |id: &str, t: i64| Action::new("skill").with("id", id).with("target", t);
        assert!(plan(skill("smite", 0), Phase::Combat, &c).is_err());
        assert!(plan(skill("smite", 5), Phase::Combat, &c).is_err());
        assert!(plan(skill("bulwark", 2), Phase::Combat, &c).is_err());
        assert!(plan(skill("unknown", 1), Phase::Combat, &c).is_err());
        let no_target = Action::new("skill").with("id", "smite");
        assert!(plan(no_target, Phase::Combat, &c).is_err());
    }

    #[test]
    fn unexpected_parameters_make_the_plan_empty() {
        let c = combat_ctx();
        let a = Action::new("pass").with("click", "ui.skill_1");
        assert!(plan(a, Phase::Combat, &c).is_err());
        let a = Action::new("skill")
            .with("id", "smite")
            .with("target", 1)
            .with("x", 5);
        assert!(plan(a, Phase::Combat, &c).is_err());
    }

    #[test]
    fn wrong_screen_unknown_kind_and_phase_mismatch_give_nothing() {
        let c = combat_ctx();
        assert!(plan(Action::new("pass"), Phase::Dungeon, &c).is_err());
        let mut town = combat_ctx();
        town.screen = Screen::Town;
        assert!(plan(Action::new("pass"), Phase::Town, &town).is_err());
        assert!(plan(Action::new("teleport"), Phase::Combat, &c).is_err());
        assert!(plan(Action::new("Pass"), Phase::Combat, &c).is_err());
        let other = PlanContext::new(Screen::Other);
        assert!(plan(Action::new("embark"), Phase::Town, &other).is_err());
        // build_plan returns the empty plan, not an error
        let (l, _c) = legal(Action::new("pass"), Phase::Dungeon);
        assert!(build_plan(&l, &c).is_empty());
    }

    #[test]
    fn dungeon_actions() {
        let c = PlanContext::new(Screen::DungeonExplore);
        let d = |a: Action| plan(a, Phase::Dungeon, &c);
        assert_eq!(
            d(Action::new("walk").with("dir", "ahead")),
            Ok(vec![TargetId::own(Own::HallwayAhead)])
        );
        assert_eq!(
            d(Action::new("walk").with("dir", "back")),
            Ok(vec![TargetId::own(Own::HallwayBack)])
        );
        assert_eq!(
            d(Action::new("walk").with("to", "door")),
            Ok(vec![TargetId::own(Own::Door)])
        );
        assert_eq!(
            d(Action::new("walk").with("rank", 2)),
            Ok(vec![dungeon(AnchorId::WalkMapTarget(2))])
        );
        assert!(d(Action::new("walk")).is_err());
        assert!(d(Action::new("walk").with("dir", "ahead").with("to", "door")).is_err());
        assert!(d(Action::new("walk").with("dir", "sideways")).is_err());
        assert_eq!(
            d(Action::new("interact")
                .with("object", "curio")
                .with("with", "hand")),
            Ok(vec![TargetId::own(Own::Curio)])
        );
        assert_eq!(
            d(Action::new("interact")
                .with("object", "obstacle")
                .with("with", "item")
                .with("slot", 4)),
            Ok(vec![
                dungeon(AnchorId::InventorySlot(5)),
                TargetId::own(Own::Obstacle)
            ])
        );
        assert!(
            d(Action::new("interact")
                .with("object", "trap")
                .with("with", "hand")
                .with("slot", 1))
            .is_err()
        );
        assert_eq!(
            d(Action::new("camp")),
            Ok(vec![TargetId::own(Own::DungeonCamp)])
        );
        assert_eq!(
            d(Action::new("abandon")),
            Ok(vec![
                TargetId::own(Own::DungeonRetreat),
                TargetId::own(Own::DungeonRetreatConfirm)
            ])
        );
        assert_eq!(
            d(Action::new("enter_boss")),
            Ok(vec![TargetId::own(Own::BossDoor)])
        );
        assert_eq!(
            d(Action::use_item_on("bandage", 1, 3)),
            Ok(vec![
                dungeon(AnchorId::InventorySlot(2)),
                TargetId::nth(Own::DungeonHero, 3)
            ])
        );
        assert!(d(Action::new("discard_item").with("slot", 1)).is_err());
    }

    #[test]
    fn popup_buttons_and_loot() {
        let c = PlanContext::new(Screen::Popup);
        let p = |a: Action| plan(a, Phase::Dungeon, &c);
        let dc = |b: &str| Action::new("dialog_choice").with("button", b);
        assert_eq!(p(dc("close")), Ok(vec![popup(AnchorId::PopupDismissClose)]));
        assert_eq!(
            p(dc("continue")),
            Ok(vec![popup(AnchorId::PopupDismissContinue)])
        );
        assert_eq!(p(dc("next")), Ok(vec![popup(AnchorId::BottomCenterButton)]));
        assert_eq!(p(dc("take_all")), Ok(vec![popup(AnchorId::LootTakeAll)]));
        assert_eq!(p(dc("yes")), Ok(vec![TargetId::own(Own::PopupConfirmYes)]));
        assert_eq!(
            p(dc("choice").with("index", 2)),
            Ok(vec![TargetId::nth(Own::PopupChoice, 2)])
        );
        assert!(p(dc("choice")).is_err());
        assert!(p(dc("close").with("index", 1)).is_err());
        assert!(p(dc("explode")).is_err());
        assert_eq!(
            p(Action::new("interact")
                .with("object", "loot")
                .with("with", "item")
                .with("slot", 0)),
            Ok(vec![TargetId::nth(Own::LootItem, 1)])
        );
        assert_eq!(
            p(Action::new("navigate").with("screen", "town")),
            Ok(vec![popup(AnchorId::BottomCenterButton)])
        );
    }

    #[test]
    fn camp_actions_need_lookups() {
        let mut c = PlanContext::new(Screen::Camp);
        let skill = Action::new("camp_skill")
            .with("hero", "h1")
            .with("skill", "encourage")
            .with("target", "h2");
        assert!(plan(skill.clone(), Phase::Dungeon, &c).is_err());
        c.lookups.party_ranks.insert("h1".into(), 1);
        c.lookups.party_ranks.insert("h2".into(), 3);
        c.lookups
            .camp_skills
            .insert(("h1".into(), "encourage".into()), 2);
        c.lookups.meals.insert("feast".into(), 4);
        assert_eq!(
            plan(skill, Phase::Dungeon, &c),
            Ok(vec![
                TargetId::nth(Own::CampHero, 1),
                TargetId::nth(Own::CampSkill, 2),
                TargetId::nth(Own::CampTarget, 3)
            ])
        );
        assert_eq!(
            plan(
                Action::new("meal").with("tier", "feast"),
                Phase::Dungeon,
                &c
            ),
            Ok(vec![TargetId::nth(Own::CampMeal, 4)])
        );
        assert!(plan(Action::new("meal").with("tier", "none"), Phase::Dungeon, &c).is_err());
        assert_eq!(
            plan(Action::new("end_camp"), Phase::Dungeon, &c),
            Ok(vec![TargetId::own(Own::CampEnd)])
        );
    }

    #[test]
    fn town_plans_start_from_the_hamlet_or_inside_the_building() {
        let mut hamlet = PlanContext::new(Screen::Town).with_sub(SubScreen::Hamlet);
        hamlet.lookups.offers.insert("o1".into(), 2);
        hamlet.lookups.hero_rows.insert("h1".into(), 5);
        hamlet
            .lookups
            .activities
            .insert(("abbey".into(), "prayer".into()), 2);
        hamlet
            .lookups
            .upgrade_nodes
            .insert(("blacksmith".into(), "n1".into()), 7);
        let t = |a: Action, c: &PlanContext| plan(a, Phase::Town, c);
        let recruit = Action::new("recruit").with("offer", "o1");
        assert_eq!(
            t(recruit.clone(), &hamlet),
            Ok(vec![
                TargetId::own(Own::TownStageCoach),
                TargetId::nth(Own::TownRecruitCard, 2),
                TargetId::own(Own::TownRecruitConfirm)
            ])
        );
        let mut inside = hamlet.clone();
        inside.sub = Some(SubScreen::StageCoach);
        assert_eq!(
            t(recruit.clone(), &inside),
            Ok(vec![
                TargetId::nth(Own::TownRecruitCard, 2),
                TargetId::own(Own::TownRecruitConfirm)
            ])
        );
        let mut elsewhere = hamlet.clone();
        elsewhere.sub = Some(SubScreen::Abbey);
        assert!(t(recruit.clone(), &elsewhere).is_err());
        let mut unknown = hamlet.clone();
        unknown.sub = None;
        assert!(t(recruit, &unknown).is_err());

        let treat = Action::new("treat")
            .with("building", "abbey")
            .with("activity", "prayer")
            .with("hero", "h1")
            .with("slot", 1);
        assert_eq!(
            t(treat.clone(), &hamlet),
            Ok(vec![
                TargetId::own(Own::TownAbbey),
                TargetId::nth(Own::TownTreatSlot, 1),
                TargetId::nth(Own::TownTreatHero, 5),
                TargetId::nth(Own::TownTreatActivity, 2),
                TargetId::own(Own::TownTreatConfirm)
            ])
        );
        assert!(t(treat.clone().with("quirk", "q"), &hamlet).is_err());
        assert!(
            t(
                Action::new("treat")
                    .with("building", "blacksmith")
                    .with("activity", "prayer")
                    .with("hero", "h1")
                    .with("slot", 1),
                &hamlet
            )
            .is_err()
        );
        assert_eq!(
            t(
                Action::new("upgrade")
                    .with("building", "blacksmith")
                    .with("node", "n1"),
                &hamlet
            ),
            Ok(vec![
                TargetId::own(Own::TownBlacksmith),
                TargetId::nth(Own::TownUpgradeNode, 7),
                TargetId::own(Own::TownUpgradeConfirm)
            ])
        );
        assert_eq!(
            t(Action::new("dismiss_hero").with("hero", "h1"), &hamlet),
            Ok(vec![
                TargetId::own(Own::TownRosterOpen),
                TargetId::nth(Own::TownRosterHero, 5),
                TargetId::own(Own::TownHeroDismiss),
                TargetId::own(Own::TownDismissConfirm)
            ])
        );
        assert_eq!(
            t(
                Action::new("spend")
                    .with("kind", "weapon")
                    .with("hero", "h1")
                    .with("level", 2),
                &hamlet
            ),
            Ok(vec![
                TargetId::own(Own::TownBlacksmith),
                TargetId::nth(Own::TownBuildingHero, 5),
                TargetId::own(Own::TownSmithWeapon),
                TargetId::own(Own::TownSpendConfirm)
            ])
        );
        assert!(
            t(
                Action::new("spend")
                    .with("kind", "skill")
                    .with("hero", "h1"),
                &hamlet
            )
            .is_err()
        );
        assert_eq!(
            t(Action::new("sell_item").with("slot", 3), &hamlet),
            Ok(vec![
                TargetId::own(Own::TownNomadWagon),
                TargetId::nth(Own::TownStashItem, 3),
                TargetId::own(Own::TownSellConfirm)
            ])
        );
    }

    #[test]
    fn town_navigation_is_pure_ui_and_needs_the_hamlet() {
        let hamlet = PlanContext::new(Screen::Town).with_sub(SubScreen::Hamlet);
        let nav = |s: &str| Action::new("navigate").with("screen", s);
        assert_eq!(
            plan(nav("prep"), Phase::Town, &hamlet),
            Ok(vec![TargetId::Ui(
                ScreenContext::Town,
                AnchorId::BottomCenterButton
            )])
        );
        assert_eq!(
            plan(nav("abbey"), Phase::Town, &hamlet),
            Ok(vec![TargetId::own(Own::TownAbbey)])
        );
        assert!(plan(nav("moon"), Phase::Town, &hamlet).is_err());
        let none = PlanContext::new(Screen::Town);
        assert!(plan(nav("prep"), Phase::Town, &none).is_err());
        let inside = PlanContext::new(Screen::Town).with_sub(SubScreen::Abbey);
        assert_eq!(
            plan(nav("town"), Phase::Town, &inside),
            Ok(vec![TargetId::own(Own::TownBuildingClose)])
        );
        assert!(plan(nav("prep"), Phase::Town, &inside).is_err());
    }

    #[test]
    fn prep_plans() {
        let mut c = PlanContext::new(Screen::Prep).with_sub(SubScreen::PrepParty);
        c.lookups.quests.insert("q1".into(), 2);
        c.lookups.hero_rows.insert("h1".into(), 4);
        c.lookups.party_ranks.insert("h1".into(), 2);
        c.lookups.trinkets.insert("t1".into(), 9);
        c.lookups.provisions.insert("torch".into(), 1);
        let t = |a: Action| plan(a, Phase::Town, &c);
        assert_eq!(
            t(Action::new("choose_quest").with("quest", "q1")),
            Ok(vec![TargetId::nth(Own::PrepQuest, 2)])
        );
        assert_eq!(
            t(Action::new("set_party").with("hero", "h1").with("slot", 3)),
            Ok(vec![
                TargetId::nth(Own::PrepRosterCard, 4),
                TargetId::nth(Own::PrepPartySlot, 3)
            ])
        );
        assert_eq!(
            t(Action::new("equip")
                .with("hero", "h1")
                .with("trinket", "t1")),
            Ok(vec![
                TargetId::nth(Own::PrepTrinketStash, 9),
                TargetId::nth(Own::PrepTrinketSlot, 3)
            ])
        );
        let prov = |n: i64| {
            Action::new("provision")
                .with("item", "torch")
                .with("count", n)
        };
        assert_eq!(t(prov(3)).map(|v| v.len()), Ok(3));
        assert!(t(prov(0)).is_err());
        assert!(t(prov(MAX_STEPS as i64 + 1)).is_err());
        assert_eq!(
            t(Action::new("embark")),
            Ok(vec![TargetId::own(Own::PrepEmbark)])
        );
        assert_eq!(
            t(Action::new("navigate").with("screen", "provision")),
            Ok(vec![TargetId::own(Own::PrepProceed)])
        );
        assert!(t(Action::new("navigate").with("screen", "party")).is_err());
    }

    /// Every plan any mapping can produce satisfies the invariants, over a
    /// broad corpus of parameters (kinds x screens x values).
    #[test]
    fn every_buildable_plan_validates() {
        let mut ctxs = Vec::new();
        for screen in Screen::ALL {
            for sub in [
                None,
                Some(SubScreen::Hamlet),
                Some(SubScreen::Abbey),
                Some(SubScreen::Blacksmith),
                Some(SubScreen::Guild),
                Some(SubScreen::NomadWagon),
                Some(SubScreen::StageCoach),
                Some(SubScreen::Roster),
                Some(SubScreen::PrepParty),
                Some(SubScreen::PrepQuest),
                Some(SubScreen::MapPanel),
                Some(SubScreen::InventoryPanel),
            ] {
                let mut c = PlanContext::new(*screen);
                c.sub = sub;
                for n in ["a", "b", "h1", "smite", "x"] {
                    c.lookups.skills.insert(
                        n.into(),
                        SkillInfo {
                            slot: 1,
                            side: SkillSide::Enemy,
                        },
                    );
                    c.lookups.hero_rows.insert(n.into(), 2);
                    c.lookups.party_ranks.insert(n.into(), 2);
                    c.lookups.quests.insert(n.into(), 2);
                    c.lookups.trinkets.insert(n.into(), 2);
                    c.lookups.provisions.insert(n.into(), 2);
                    c.lookups.meals.insert(n.into(), 2);
                    c.lookups.offers.insert(n.into(), 2);
                    for m in ["a", "b", "h1", "abbey", "blacksmith", "guild", "x"] {
                        c.lookups.upgrade_nodes.insert((m.into(), n.into()), 2);
                        c.lookups.activities.insert((m.into(), n.into()), 2);
                        c.lookups.camp_skills.insert((m.into(), n.into()), 2);
                        c.lookups.guild_skills.insert((m.into(), n.into()), 2);
                    }
                }
                ctxs.push(c);
            }
        }
        let strs = [
            "a",
            "h1",
            "ahead",
            "back",
            "door",
            "curio",
            "trap",
            "obstacle",
            "loot",
            "hand",
            "item",
            "close",
            "continue",
            "next",
            "take_all",
            "ok",
            "yes",
            "no",
            "choice",
            "prep",
            "roster",
            "town",
            "party",
            "provision",
            "map",
            "inventory",
            "abbey",
            "tavern",
            "sanitarium",
            "blacksmith",
            "guild",
            "nomad_wagon",
            "stage_coach",
            "weapon",
            "armour",
            "skill",
            "buy",
            "sell",
        ];
        let keys = [
            "id", "target", "level", "slot", "dir", "to", "rank", "object", "with", "tier", "hero",
            "button", "index", "screen", "panel", "building", "activity", "node", "offer", "kind",
            "quest", "trinket", "item", "count", "mode",
        ];
        // Deterministic pseudo-random corpus (no dependency).
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = move |n: usize| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((seed >> 33) as usize) % n
        };
        let mut built = 0usize;
        for _ in 0..120_000 {
            let kind = ActionKind::ALL[next(ActionKind::ALL.len())];
            let mut a = Action::new(kind.name());
            for _ in 0..next(5) {
                let k = keys[next(keys.len())];
                a = if next(2) == 0 {
                    a.with(k, strs[next(strs.len())])
                } else {
                    a.with(k, [-1i64, 0, 1, 2, 3, 4, 5, 13][next(8)])
                };
            }
            let c = &ctxs[next(ctxs.len())];
            let phase = if c.screen == Screen::Combat {
                Phase::Combat
            } else {
                Phase::Town
            };
            let (l, _clock) = legal(a, phase);
            if let Ok(p) = try_build(&l, c) {
                p.validate(c.screen).expect("built plan validates");
                built += 1;
                // The gate's own policy must make every plan with a commit
                // click (and every irreversible kind) confirm-only.
                let commits = p
                    .steps()
                    .iter()
                    .any(|s| s.target.effect() == Effect::Commit);
                for ph in [Phase::Town, Phase::Dungeon, Phase::Combat] {
                    let class = dd_ui::control::KindPolicy::default().classify(l.action(), ph);
                    if commits || kind.is_irreversible() {
                        assert_eq!(class, dd_ui::control::KindClass::AlwaysConfirm, "{kind:?}");
                    }
                }
            }
        }
        assert!(built > 300, "corpus too weak: {built}");
    }

    fn raw(kind: ActionKind, steps: &[TargetId]) -> ClickPlan {
        ClickPlan {
            kind: Some(kind),
            steps: steps.iter().map(|&target| ClickStep { target }).collect(),
        }
    }

    /// Mutation checks of `validate`: each invariant, broken by hand, is
    /// caught. (A mutated `validate` that skips one fails the matching
    /// assertion.)
    #[test]
    fn validate_catches_each_broken_invariant() {
        let commit = TargetId::own(Own::TownTreatConfirm);
        let ui = TargetId::own(Own::TownAbbey);
        // a commit click in an auto-eligible kind
        let p = raw(
            ActionKind::Pass,
            &[
                combat(AnchorId::PassButton),
                combat(AnchorId::RetreatButton),
            ],
        );
        assert!(p.validate(Screen::Combat).is_err());
        // an auto-eligible kind clicking outside combat
        let p = raw(ActionKind::Pass, &[TargetId::own(Own::Door)]);
        assert!(p.validate(Screen::DungeonExplore).is_err());
        // navigate with a play click, with a commit click
        let p = raw(ActionKind::Navigate, &[TargetId::own(Own::Door)]);
        assert!(p.validate(Screen::DungeonExplore).is_err());
        let p = raw(ActionKind::Navigate, &[commit]);
        assert!(p.validate(Screen::Town).is_err());
        // first click not on the current screen
        let p = raw(ActionKind::Navigate, &[ui]);
        assert!(p.validate(Screen::Prep).is_err());
        assert!(p.validate(Screen::Town).is_ok());
        // too long, empty, no kind
        let long = vec![ui; MAX_STEPS + 1];
        assert!(
            raw(ActionKind::Navigate, &long)
                .validate(Screen::Town)
                .is_err()
        );
        assert!(
            raw(ActionKind::Navigate, &[])
                .validate(Screen::Town)
                .is_err()
        );
        assert!(ClickPlan::empty().validate(Screen::Town).is_err());
        // a commit click is fine in a confirm-only kind
        let p = raw(ActionKind::Treat, &[ui, commit]);
        assert!(p.validate(Screen::Town).is_ok());
    }
}
