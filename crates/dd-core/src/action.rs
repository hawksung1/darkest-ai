//! Actions and ranked actions.

use std::collections::BTreeMap;

use crate::state::Phase;

/// A parameter value of an action (skill ID, target rank, ...).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ParamValue {
    /// An integer action parameter.
    Int(i64),
    /// A string action parameter.
    Str(String),
}

impl From<i64> for ParamValue {
    fn from(v: i64) -> Self {
        Self::Int(v)
    }
}

impl From<&str> for ParamValue {
    fn from(v: &str) -> Self {
        Self::Str(v.to_owned())
    }
}

/// One thing the player can do. Identity is `kind` + `params`; `label` is
/// display-only and is ignored when comparing actions.
#[derive(Debug, Clone)]
pub struct Action {
    /// e.g. "skill", "move", "item", "retreat".
    pub kind: String,
    /// Parameters that contribute to the action's identity.
    pub params: BTreeMap<String, ParamValue>,
    /// Display label (a message key, not free text).
    pub label: String,
}

/// Parameter name of the item id in a `use_item` action.
pub const ITEM_ID_PARAM: &str = "id";
/// Parameter name of the 0-based inventory slot in a `use_item` action.
pub const ITEM_SLOT_PARAM: &str = "slot";
/// Parameter name of the hero rank (1-4) an item is used on, in a
/// `use_item` action whose item needs a target (D-077).
pub const ITEM_TARGET_PARAM: &str = "target";

/// The identity of an action, used for legality checks.
pub type ActionKey<'a> = (&'a str, &'a BTreeMap<String, ParamValue>);

impl Action {
    /// Creates an action with the given kind and no parameters or label.
    pub fn new(kind: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            params: BTreeMap::new(),
            label: String::new(),
        }
    }

    /// Builder: add a parameter.
    pub fn with(mut self, key: impl Into<String>, value: impl Into<ParamValue>) -> Self {
        self.params.insert(key.into(), value.into());
        self
    }

    /// A combat item use (D-071, `docs/design/hud-scoring.md` 5a).
    ///
    /// Encoding: `kind = "use_item"`, `params = { id: Str, slot: Int }`.
    /// `id` is the item's internal game id (never displayed text), `slot`
    /// the 0-based inventory slot the stack sits in (HUD slot = `slot + 1`).
    /// An item that needs a hero target ([`Action::use_item_on`]) adds
    /// `target`, the hero's rank (1-4) as for ally skills. Identity is
    /// `kind` + `params`, so two stacks of the same item in different slots
    /// (or on different heroes) are different actions.
    pub fn use_item(id: &str, slot: u8) -> Self {
        Action::new(ActionKind::UseItem.name())
            .with(ITEM_ID_PARAM, id)
            .with(ITEM_SLOT_PARAM, i64::from(slot))
    }

    /// A combat item use on the hero at `target_rank` (1-4): the click on
    /// the inventory slot is followed by a click on that hero (D-077).
    pub fn use_item_on(id: &str, slot: u8, target_rank: u8) -> Self {
        Action::use_item(id, slot).with(ITEM_TARGET_PARAM, i64::from(target_rank))
    }

    /// The hero rank (1-4) of a `use_item` action that has a target step.
    pub fn item_target(&self) -> Option<u8> {
        if self.typed_kind() != Some(ActionKind::UseItem) {
            return None;
        }
        match self.params.get(ITEM_TARGET_PARAM) {
            Some(ParamValue::Int(n)) => u8::try_from(*n).ok().filter(|r| (1..=4).contains(r)),
            _ => None,
        }
    }

    /// The item id of a `use_item` action (`None` for other kinds or a
    /// malformed encoding).
    pub fn item_id(&self) -> Option<&str> {
        if self.typed_kind() != Some(ActionKind::UseItem) {
            return None;
        }
        match self.params.get(ITEM_ID_PARAM) {
            Some(ParamValue::Str(id)) => Some(id.as_str()),
            _ => None,
        }
    }

    /// The 0-based inventory slot of a `use_item` action.
    pub fn item_slot(&self) -> Option<u8> {
        if self.typed_kind() != Some(ActionKind::UseItem) {
            return None;
        }
        match self.params.get(ITEM_SLOT_PARAM) {
            Some(ParamValue::Int(n)) => u8::try_from(*n).ok(),
            _ => None,
        }
    }

    /// The typed kind, if `kind` is a canonical [`ActionKind`] name.
    pub fn typed_kind(&self) -> Option<ActionKind> {
        ActionKind::parse(&self.kind)
    }

    /// Identity used by [`crate::enforce_legal`].
    pub fn key(&self) -> ActionKey<'_> {
        (&self.kind, &self.params)
    }
}

impl PartialEq for Action {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}

impl Eq for Action {}

/// Typed action kinds (review 2026-12-11 M-4). An [`Action`]'s `kind`
/// string maps to one of these only in its **canonical spelling** (lowercase
/// snake case, no surrounding spaces, exactly as listed in
/// [`ActionKind::name`]). Anything else, `"Retreat"` or `"retreat "`
/// included, is not a known kind, so safety code treats it as unknown
/// (denied) instead of guessing what was meant.
///
/// `#[non_exhaustive]`: code outside this crate must handle future kinds
/// with a wildcard arm; safety code makes that arm "always confirm".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum ActionKind {
    /// Combat: use a combat skill.
    Skill,
    /// Combat: swap/move ranks.
    Move,
    /// Combat: skip the turn.
    Pass,
    /// Combat: retreat from the fight.
    Retreat,
    /// Combat or dungeon: use a consumable item.
    UseItem,
    /// Dungeon: walk to a room or along a corridor.
    Walk,
    /// Dungeon: interact with a curio (possibly with an item).
    Interact,
    /// Dungeon: make camp.
    Camp,
    /// Camping: use a camping skill.
    CampSkill,
    /// Dungeon: abandon the expedition.
    Abandon,
    /// Dungeon: discard an item or trinket.
    DiscardItem,
    /// Dungeon: enter a boss room or the final dungeon.
    EnterBoss,
    /// Town: start an expedition.
    Embark,
    /// Town: recruit a hero from the stage coach.
    Recruit,
    /// Town: dismiss a hero (permanent).
    DismissHero,
    /// Town: spend gold or heirlooms (treatments, skills, gear).
    Spend,
    /// Town: permanent building upgrade.
    Upgrade,
    /// Town: sell an item or trinket.
    SellItem,
    /// Any screen: a dialog choice that cannot be undone.
    DialogChoice,
    /// Any screen: open or leave a screen, select a tab or a building
    /// (pure UI, nothing is spent or changed in the game).
    Navigate,
    /// Prep: pick the quest on the embark map (final only at `embark`).
    ChooseQuest,
    /// Prep: put a hero in a party slot or rank (final only at `embark`).
    SetParty,
    /// Prep or town: equip or unequip a trinket (free, swappable again).
    Equip,
    /// Prep: buy or sell supplies on the provisioning screen (spends gold).
    Provision,
    /// Camp: choose the meal tier (consumes food).
    Meal,
    /// Camp: finish camping (spends nothing; unused camp points are lost).
    EndCamp,
    /// Town: start a building treatment (Abbey, Tavern, Sanitarium; spends
    /// gold and occupies the slot).
    Treat,
}

impl ActionKind {
    /// Every kind, for exhaustive tests and settings lists.
    pub const ALL: &'static [ActionKind] = &[
        ActionKind::Skill,
        ActionKind::Move,
        ActionKind::Pass,
        ActionKind::Retreat,
        ActionKind::UseItem,
        ActionKind::Walk,
        ActionKind::Interact,
        ActionKind::Camp,
        ActionKind::CampSkill,
        ActionKind::Abandon,
        ActionKind::DiscardItem,
        ActionKind::EnterBoss,
        ActionKind::Embark,
        ActionKind::Recruit,
        ActionKind::DismissHero,
        ActionKind::Spend,
        ActionKind::Upgrade,
        ActionKind::SellItem,
        ActionKind::DialogChoice,
        ActionKind::Navigate,
        ActionKind::ChooseQuest,
        ActionKind::SetParty,
        ActionKind::Equip,
        ActionKind::Provision,
        ActionKind::Meal,
        ActionKind::EndCamp,
        ActionKind::Treat,
    ];

    /// The canonical `Action::kind` spelling.
    pub fn name(self) -> &'static str {
        match self {
            ActionKind::Skill => "skill",
            ActionKind::Move => "move",
            ActionKind::Pass => "pass",
            ActionKind::Retreat => "retreat",
            ActionKind::UseItem => "use_item",
            ActionKind::Walk => "walk",
            ActionKind::Interact => "interact",
            ActionKind::Camp => "camp",
            ActionKind::CampSkill => "camp_skill",
            ActionKind::Abandon => "abandon",
            ActionKind::DiscardItem => "discard_item",
            ActionKind::EnterBoss => "enter_boss",
            ActionKind::Embark => "embark",
            ActionKind::Recruit => "recruit",
            ActionKind::DismissHero => "dismiss_hero",
            ActionKind::Spend => "spend",
            ActionKind::Upgrade => "upgrade",
            ActionKind::SellItem => "sell_item",
            ActionKind::DialogChoice => "dialog_choice",
            ActionKind::Navigate => "navigate",
            ActionKind::ChooseQuest => "choose_quest",
            ActionKind::SetParty => "set_party",
            ActionKind::Equip => "equip",
            ActionKind::Provision => "provision",
            ActionKind::Meal => "meal",
            ActionKind::EndCamp => "end_camp",
            ActionKind::Treat => "treat",
        }
    }

    /// Exact, canonical match only (no case folding, no trimming).
    pub fn parse(s: &str) -> Option<ActionKind> {
        ActionKind::ALL.iter().copied().find(|k| k.name() == s)
    }

    /// Whether the kind can never be undone (design.md 7 deny-list:
    /// dismissing, selling/discarding, spending, permanent upgrades,
    /// entering a boss or final dungeon, retreating/abandoning, risky
    /// curios, permanent dialog choices, embarking). Exhaustive on purpose:
    /// a new kind does not compile until it is classified here.
    ///
    /// **Rule for a new kind:** an action that spends gold, consumes a
    /// resource or loses something (an opportunity included) is
    /// irreversible. Out-of-combat kinds (`docs/design/planner.md` 3.3):
    /// `treat` and `provision` spend gold, `meal` consumes food and
    /// `end_camp` forfeits the unused camp points, so all four are
    /// irreversible (stricter than planner.md 3.3 for `meal`, D-079).
    /// `navigate`, `choose_quest`, `set_party` and `equip` change nothing
    /// that cannot be changed back and cost nothing, so they are
    /// reversible. Every kind here is still never auto-eligible
    /// ([`ActionKind::auto_eligible`]).
    ///
    /// Known inconsistency, left as it was (not part of this change): the
    /// older kinds `use_item` (a consumed item), `camp` and `camp_skill`
    /// (camping uses food or firewood) are classed reversible although they
    /// consume resources. They are never auto-eligible in any phase, so the
    /// ConfirmGate floor holds; reclassifying them is a separate safety
    /// decision.
    pub fn is_irreversible(self) -> bool {
        match self {
            ActionKind::Retreat
            | ActionKind::Abandon
            | ActionKind::DiscardItem
            | ActionKind::EnterBoss
            | ActionKind::Embark
            | ActionKind::Recruit
            | ActionKind::DismissHero
            | ActionKind::Spend
            | ActionKind::Upgrade
            | ActionKind::SellItem
            | ActionKind::Interact
            | ActionKind::DialogChoice
            | ActionKind::Provision
            | ActionKind::Meal
            | ActionKind::EndCamp
            | ActionKind::Treat => true,
            ActionKind::Skill
            | ActionKind::Move
            | ActionKind::Pass
            | ActionKind::UseItem
            | ActionKind::Walk
            | ActionKind::Camp
            | ActionKind::CampSkill
            | ActionKind::Navigate
            | ActionKind::ChooseQuest
            | ActionKind::SetParty
            | ActionKind::Equip => false,
        }
    }

    /// Whether the kind may ever run without a per-action confirmation in
    /// `phase`: only combat skills, moves and passes, and only in combat
    /// (a dungeon-walk `move` or a camp `skill` is not eligible). Everything
    /// else always needs the user's confirm press. Exhaustive on purpose.
    pub fn auto_eligible(self, phase: Phase) -> bool {
        match self {
            ActionKind::Skill | ActionKind::Move | ActionKind::Pass => phase == Phase::Combat,
            ActionKind::Retreat
            | ActionKind::UseItem
            | ActionKind::Walk
            | ActionKind::Interact
            | ActionKind::Camp
            | ActionKind::CampSkill
            | ActionKind::Abandon
            | ActionKind::DiscardItem
            | ActionKind::EnterBoss
            | ActionKind::Embark
            | ActionKind::Recruit
            | ActionKind::DismissHero
            | ActionKind::Spend
            | ActionKind::Upgrade
            | ActionKind::SellItem
            | ActionKind::DialogChoice
            | ActionKind::Navigate
            | ActionKind::ChooseQuest
            | ActionKind::SetParty
            | ActionKind::Equip
            | ActionKind::Provision
            | ActionKind::Meal
            | ActionKind::EndCamp
            | ActionKind::Treat => false,
        }
    }

    /// The second, **opt-in** tier of auto-eligibility (D-083, investor
    /// approval 2026-12-14): the reversible out-of-combat kinds that may run
    /// without a per-action confirm **only when the user's off-by-default
    /// setting is on** (the reversible-auto switch of `dd_ui::control::KindPolicy`),
    /// in Auto mode on the spare slot. A necessary condition, not a
    /// sufficient one: see [`Action::reversible_auto_eligible`], which adds
    /// the parameter checks. Exactly: `walk` in the dungeon, `navigate` in
    /// town or the dungeon, `choose_quest`, `set_party` and `equip` in town
    /// (the preparation screens belong to the town phase). Nothing that
    /// spends, consumes, removes or commits is here, and `camp` is excluded
    /// on purpose (it consumes the camp's supplies and starts a state of the
    /// game). Exhaustive on purpose.
    pub fn auto_eligible_reversible(self, phase: Phase) -> bool {
        match self {
            ActionKind::Walk => phase == Phase::Dungeon,
            ActionKind::Navigate => matches!(phase, Phase::Town | Phase::Dungeon),
            ActionKind::ChooseQuest | ActionKind::SetParty | ActionKind::Equip => {
                phase == Phase::Town
            }
            ActionKind::Skill
            | ActionKind::Move
            | ActionKind::Pass
            | ActionKind::Retreat
            | ActionKind::UseItem
            | ActionKind::Interact
            | ActionKind::Camp
            | ActionKind::CampSkill
            | ActionKind::Abandon
            | ActionKind::DiscardItem
            | ActionKind::EnterBoss
            | ActionKind::Embark
            | ActionKind::Recruit
            | ActionKind::DismissHero
            | ActionKind::Spend
            | ActionKind::Upgrade
            | ActionKind::SellItem
            | ActionKind::DialogChoice
            | ActionKind::Provision
            | ActionKind::Meal
            | ActionKind::EndCamp
            | ActionKind::Treat => false,
        }
    }
}

/// The `navigate` destinations (`screen` parameter) of the opt-in tier:
/// buildings of the hamlet and the roster. Deliberately **not** here:
/// `prep` (the hamlet's embark/prepare button and the preparation screen's
/// embark button share a pixel), `next`, `town`, and the stage changes of
/// the preparation screens `party` and `provision` (round-2 review N1: the
/// proceed button of the preparation screen may share its pixel with Embark,
/// unmeasured, `M-ACT-12`; they need the hardware confirm like `prep`).
pub const AUTO_NAVIGATE_SCREENS: &[&str] = &[
    "abbey",
    "tavern",
    "sanitarium",
    "blacksmith",
    "guild",
    "nomad_wagon",
    "stage_coach",
    "survivalist",
    "graveyard",
    "roster",
];

/// The `navigate` panels (`panel` parameter) of the dungeon in the opt-in
/// tier.
pub const AUTO_NAVIGATE_PANELS: &[&str] = &["map", "inventory"];

impl Action {
    /// Whether this exact action is in the opt-in auto tier (see
    /// [`ActionKind::auto_eligible_reversible`]): the kind and phase, and
    /// the parameters that keep it reversible. Fail closed: anything not
    /// affirmatively listed is `false`.
    /// - `walk`: the planner must state `room = "regular"`. A missing
    ///   marker, `room = "boss"` or any other value is not eligible (the
    ///   boss room is entered only by `enter_boss`, which always confirms).
    /// - `navigate`: exactly one of `screen` (a listed destination) or
    ///   `panel` (a listed dungeon panel, dungeon only), nothing else.
    /// - `choose_quest`, `set_party`, `equip`: the kind and phase.
    pub fn reversible_auto_eligible(&self, phase: Phase) -> bool {
        let Some(kind) = self.typed_kind() else {
            return false;
        };
        if kind.is_irreversible() || !kind.auto_eligible_reversible(phase) {
            return false;
        }
        match kind {
            ActionKind::Walk => {
                matches!(self.params.get("room"), Some(ParamValue::Str(r)) if r == "regular")
            }
            ActionKind::Navigate => {
                let screen = match self.params.get("screen") {
                    Some(ParamValue::Str(s)) => Some(s.as_str()),
                    _ => None,
                };
                let panel = match self.params.get("panel") {
                    Some(ParamValue::Str(s)) => Some(s.as_str()),
                    _ => None,
                };
                let extra = self.params.keys().any(|k| k != "screen" && k != "panel");
                if extra {
                    return false;
                }
                match (screen, panel) {
                    (Some(s), None) => AUTO_NAVIGATE_SCREENS.contains(&s),
                    (None, Some(p)) => phase == Phase::Dungeon && AUTO_NAVIGATE_PANELS.contains(&p),
                    _ => false,
                }
            }
            ActionKind::ChooseQuest | ActionKind::SetParty | ActionKind::Equip => true,
            _ => false,
        }
    }
}

/// A Brain's proposal: an action with a score and a reason (message key).
#[derive(Debug, Clone, PartialEq)]
pub struct RankedAction {
    /// The proposed action.
    pub action: Action,
    /// The score assigned to the action by the Brain.
    pub score: f32,
    /// A message key explaining the proposal.
    pub reason: String,
}

impl RankedAction {
    /// Creates a ranked action with an empty reason.
    pub fn new(action: Action, score: f32) -> Self {
        Self {
            action,
            score,
            reason: String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_parse_only_in_canonical_spelling() {
        for k in ActionKind::ALL {
            assert_eq!(ActionKind::parse(k.name()), Some(*k));
            assert_eq!(ActionKind::parse(&k.name().to_uppercase()), None);
            assert_eq!(ActionKind::parse(&format!("{} ", k.name())), None);
        }
        assert_eq!(ActionKind::parse("Retreat"), None);
        assert_eq!(Action::new("skill").typed_kind(), Some(ActionKind::Skill));
        assert_eq!(Action::new("teleport").typed_kind(), None);
    }

    #[test]
    fn use_item_encoding_round_trips_and_is_never_auto() {
        let a = Action::use_item("torch", 2);
        assert_eq!(a.kind, "use_item");
        assert_eq!(a.typed_kind(), Some(ActionKind::UseItem));
        assert_eq!(a.item_id(), Some("torch"));
        assert_eq!(a.item_slot(), Some(2));
        // Slot is part of the identity; the label is not.
        assert_ne!(a, Action::use_item("torch", 3));
        let mut labelled = Action::use_item("torch", 2);
        labelled.label = "x".into();
        assert_eq!(a, labelled);
        assert_eq!(a.item_target(), None);
        // A target step is part of the identity.
        let on = Action::use_item_on("bandage", 2, 3);
        assert_eq!(
            (on.item_id(), on.item_slot(), on.item_target()),
            (Some("bandage"), Some(2), Some(3))
        );
        assert_ne!(on, Action::use_item_on("bandage", 2, 4));
        assert_ne!(on, Action::use_item("bandage", 2));
        assert_eq!(Action::use_item_on("bandage", 2, 0).item_target(), None);
        assert_eq!(Action::new("skill").with("target", 2).item_target(), None);
        // Not an item action: no accessors.
        assert_eq!(Action::new("skill").with("id", "x").item_id(), None);
        assert_eq!(Action::new("use_item").item_slot(), None);
        // The gate stays "always confirm" for items, in every phase.
        for phase in [Phase::Town, Phase::Dungeon, Phase::Combat] {
            assert!(!ActionKind::UseItem.auto_eligible(phase));
        }
    }

    /// The out-of-combat kinds of the planner (planner.md 3.3): canonical
    /// spelling, parse round trip through `Action`, unique names.
    #[test]
    fn planner_kinds_round_trip_through_action() {
        let new = [
            (ActionKind::Navigate, "navigate"),
            (ActionKind::ChooseQuest, "choose_quest"),
            (ActionKind::SetParty, "set_party"),
            (ActionKind::Equip, "equip"),
            (ActionKind::Provision, "provision"),
            (ActionKind::Meal, "meal"),
            (ActionKind::EndCamp, "end_camp"),
            (ActionKind::Treat, "treat"),
        ];
        for (k, name) in new {
            assert!(ActionKind::ALL.contains(&k), "{k:?} missing from ALL");
            assert_eq!(k.name(), name);
            assert_eq!(ActionKind::parse(name), Some(k));
            let a = Action::new(name).with("hero", 2).with("slot", 1);
            assert_eq!(a.typed_kind(), Some(k));
            // Params are identity, the label is not.
            assert_ne!(a, Action::new(name).with("hero", 3).with("slot", 1));
            let mut labelled = a.clone();
            labelled.label = "x".into();
            assert_eq!(a, labelled);
            assert_eq!(ActionKind::parse(&name.to_uppercase()), None);
        }
        let mut names: Vec<_> = ActionKind::ALL.iter().map(|k| k.name()).collect();
        let n = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), n, "duplicate kind name");
        assert_eq!(n, 27);
    }

    /// Safety classification (ConfirmGate floor): every kind has an explicit
    /// class here; a change to this table is a safety change.
    #[test]
    fn irreversibility_class_of_every_kind_is_pinned() {
        use ActionKind::*;
        let irreversible = [
            Retreat,
            Abandon,
            DiscardItem,
            EnterBoss,
            Embark,
            Recruit,
            DismissHero,
            Spend,
            Upgrade,
            SellItem,
            Interact,
            DialogChoice,
            Provision,
            Meal,
            EndCamp,
            Treat,
        ];
        let reversible = [
            Skill,
            Move,
            Pass,
            UseItem,
            Walk,
            Camp,
            CampSkill,
            Navigate,
            ChooseQuest,
            SetParty,
            Equip,
        ];
        assert_eq!(irreversible.len() + reversible.len(), ActionKind::ALL.len());
        for k in irreversible {
            assert!(k.is_irreversible(), "{k:?} must be irreversible");
        }
        for k in reversible {
            assert!(!k.is_irreversible(), "{k:?} must be reversible");
        }
    }

    /// No out-of-combat kind, reversible or not, is ever auto-eligible in
    /// any phase, and no irreversible kind is auto-eligible anywhere.
    #[test]
    fn planner_kinds_are_never_auto_eligible() {
        use ActionKind::*;
        let planner = [
            Navigate,
            ChooseQuest,
            SetParty,
            Equip,
            Provision,
            Meal,
            EndCamp,
            Treat,
            Embark,
            Recruit,
            DismissHero,
            Upgrade,
            Spend,
            SellItem,
            EnterBoss,
            Abandon,
        ];
        for k in planner {
            for phase in [Phase::Town, Phase::Dungeon, Phase::Combat] {
                assert!(!k.auto_eligible(phase), "{k:?} {phase:?}");
            }
        }
        for k in ActionKind::ALL.iter().filter(|k| k.is_irreversible()) {
            for phase in [Phase::Town, Phase::Dungeon, Phase::Combat] {
                assert!(!k.auto_eligible(phase), "{k:?} {phase:?}");
            }
        }
    }

    /// The opt-in tier (D-083): exactly walk (dungeon), navigate (town,
    /// dungeon), choose_quest, set_party, equip (town); a negative test per
    /// excluded kind and phase; nothing irreversible; `auto_eligible`
    /// itself is unchanged.
    #[test]
    fn the_opt_in_tier_is_exactly_the_approved_reversible_kinds() {
        use ActionKind::*;
        let yes = |k: ActionKind, p: Phase| -> bool {
            matches!(
                (k, p),
                (Walk, Phase::Dungeon)
                    | (Navigate, Phase::Town | Phase::Dungeon)
                    | (ChooseQuest | SetParty | Equip, Phase::Town)
            )
        };
        for k in ActionKind::ALL {
            for phase in [Phase::Town, Phase::Dungeon, Phase::Combat] {
                assert_eq!(
                    k.auto_eligible_reversible(phase),
                    yes(*k, phase),
                    "{k:?} {phase:?}"
                );
                if k.is_irreversible() {
                    assert!(!k.auto_eligible_reversible(phase), "{k:?}");
                }
                // the two tiers never overlap
                assert!(!(k.auto_eligible(phase) && k.auto_eligible_reversible(phase)));
            }
        }
        // the excluded kinds, one by one (camp is excluded on purpose)
        for k in [
            Camp,
            CampSkill,
            UseItem,
            Interact,
            Retreat,
            Abandon,
            DiscardItem,
            EnterBoss,
            Embark,
            Recruit,
            DismissHero,
            Spend,
            Upgrade,
            SellItem,
            DialogChoice,
            Provision,
            Meal,
            EndCamp,
            Treat,
            Skill,
            Move,
            Pass,
        ] {
            for phase in [Phase::Town, Phase::Dungeon, Phase::Combat] {
                assert!(!k.auto_eligible_reversible(phase), "{k:?} {phase:?}");
                assert!(
                    !Action::new(k.name()).reversible_auto_eligible(phase),
                    "{k:?} {phase:?}"
                );
            }
        }
    }

    #[test]
    fn the_action_level_checks_fail_closed() {
        let walk = |room: Option<&str>| {
            let a = Action::new("walk").with("dir", "ahead");
            match room {
                Some(r) => a.with("room", r),
                None => a,
            }
        };
        // walk: an affirmative "regular" marker, in the dungeon only
        assert!(walk(Some("regular")).reversible_auto_eligible(Phase::Dungeon));
        assert!(!walk(None).reversible_auto_eligible(Phase::Dungeon));
        assert!(!walk(Some("boss")).reversible_auto_eligible(Phase::Dungeon));
        assert!(!walk(Some("Regular")).reversible_auto_eligible(Phase::Dungeon));
        assert!(!walk(Some("regular")).reversible_auto_eligible(Phase::Town));
        assert!(!walk(Some("regular")).reversible_auto_eligible(Phase::Combat));
        assert!(
            !Action::new("walk")
                .with("room", 1)
                .reversible_auto_eligible(Phase::Dungeon)
        );
        // navigate: a listed destination or a listed dungeon panel only
        let nav = |k: &str, v: &str| Action::new("navigate").with(k, v);
        for s in AUTO_NAVIGATE_SCREENS {
            assert!(
                nav("screen", s).reversible_auto_eligible(Phase::Town),
                "{s}"
            );
        }
        for s in [
            "prep",
            "next",
            "town",
            "embark",
            "party",
            "provision",
            "",
            "Abbey",
        ] {
            assert!(
                !nav("screen", s).reversible_auto_eligible(Phase::Town),
                "{s}"
            );
            assert!(
                !nav("screen", s).reversible_auto_eligible(Phase::Dungeon),
                "{s}"
            );
        }
        assert!(nav("panel", "map").reversible_auto_eligible(Phase::Dungeon));
        assert!(nav("panel", "inventory").reversible_auto_eligible(Phase::Dungeon));
        assert!(!nav("panel", "map").reversible_auto_eligible(Phase::Town));
        assert!(!nav("panel", "camp").reversible_auto_eligible(Phase::Dungeon));
        assert!(!nav("screen", "abbey").reversible_auto_eligible(Phase::Combat));
        // both parameters, a stray one, none, a non-string
        assert!(
            !nav("screen", "abbey")
                .with("panel", "map")
                .reversible_auto_eligible(Phase::Dungeon)
        );
        assert!(
            !nav("screen", "abbey")
                .with("x", 1)
                .reversible_auto_eligible(Phase::Town)
        );
        assert!(!Action::new("navigate").reversible_auto_eligible(Phase::Town));
        assert!(
            !Action::new("navigate")
                .with("screen", 3)
                .reversible_auto_eligible(Phase::Town)
        );
        // the other approved kinds: kind and phase
        for k in ["choose_quest", "set_party", "equip"] {
            assert!(Action::new(k).reversible_auto_eligible(Phase::Town), "{k}");
            assert!(
                !Action::new(k).reversible_auto_eligible(Phase::Dungeon),
                "{k}"
            );
            assert!(
                !Action::new(k).reversible_auto_eligible(Phase::Combat),
                "{k}"
            );
        }
        // not a canonical kind
        assert!(
            !Action::new("Walk")
                .with("room", "regular")
                .reversible_auto_eligible(Phase::Dungeon)
        );
    }

    #[test]
    fn only_combat_skill_move_pass_are_auto_eligible() {
        for k in ActionKind::ALL {
            for phase in [Phase::Town, Phase::Dungeon, Phase::Combat] {
                let expect = phase == Phase::Combat
                    && matches!(k, ActionKind::Skill | ActionKind::Move | ActionKind::Pass);
                assert_eq!(k.auto_eligible(phase), expect, "{k:?} {phase:?}");
                if k.is_irreversible() {
                    assert!(!k.auto_eligible(phase), "{k:?}");
                }
            }
        }
    }
}
