//! Screen router (sprint-2 A10, planner.md 3.2 and 7): which planner module
//! ranks for the screen the reader recognised.
//!
//! Rules (CLAUDE.md 2, 3, 6):
//! - The screen is never defaulted. `None` ("not read") and
//!   [`Screen::Other`] ("recognised as none of the known screens") and any
//!   future [`Screen`] variant this table does not know all give an
//!   [`Unresolved`] carrying [`SCREEN_NOT_READ`]: no module ranks, nothing is
//!   clicked.
//! - [`Screen::Popup`] never goes to a planner module through [`dispatch`]:
//!   the existing popup gate in `dd-app` owns popups ([`Route::PopupGate`]).
//!   The one popup the planner ranks, the loot window, has its own entry
//!   [`dispatch_loot`], which the gate calls after it recognised that
//!   sub-screen.
//! - [`Screen::Combat`] is not a planner screen either: the combat Brain owns
//!   it ([`Route::CombatBrain`]); behaviour there is unchanged.
//! - `campaign` is never a screen target: it produces a `Plan`, not a click
//!   (planner.md 5.5).
//! - [`dispatch`] is the only way this module reaches a module's `rank`. It
//!   passes the decision through [`legalize`] again (defence in depth on top
//!   of the module's own legalisation, `enforce_legal` semantics untouched)
//!   and refuses a decision with a task of another module or a click plan for
//!   another screen. It has no click path and sends nothing.
//! - Module ownership is not taken from the module's own label alone: each
//!   module has an allowlist of [`ActionKind`]s ([`allowed_kinds`], from
//!   planner.md 5.1-5.5) and [`dispatch`] refuses an action of any other
//!   kind (or of a kind that is not a canonical [`ActionKind`]).
//! - An empty click plan passes the screen check vacuously (there is no step
//!   that needs another screen). That is acceptable for advice, where the
//!   action itself is shown; before any auto-play path, a missing click plan
//!   must be treated as "no click" by the caller.
//! - "One `enforce_legal` exit" holds only for [`dispatch`]: `PlanModule::rank`
//!   is public, so code that calls a module directly bypasses the router's
//!   second legalisation (the modules legalise on their own).
//!
//! Advice-only: this file is pure data and decisions. A `dd-app` hook that
//! calls it is proposed in the PR, not made here.

use dd_core::{Action, ActionKind, Screen};

use crate::{
    ModuleId, PlanDecision, PlanModule, Resolved, Unresolved, WorldView, decision::legalize,
};

/// Reason text of every "no module for this screen" answer. A message key
/// for it belongs in the dd-ui catalog; the English text is the default.
pub const SCREEN_NOT_READ: &str = "screen not read";

/// Who owns a recognised screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// A planner module ranks here.
    Plan(ModuleId),
    /// The combat Brain (dd-brain / dd-app advice path), not a planner module.
    CombatBrain,
    /// The popup gate in dd-app, never a planner module.
    PopupGate,
}

impl Route {
    /// The planner module of this route, if any.
    pub fn module(self) -> Option<ModuleId> {
        match self {
            Route::Plan(id) => Some(id),
            Route::CombatBrain | Route::PopupGate => None,
        }
    }
}

/// Who owns an [`ActionKind`] (live-ops, one owner per kind).
///
/// A kind has exactly one owner: one planner module, or the combat Brain.
/// Out-of-combat kinds are owned by the module that decides them; the popup
/// gate in `dd-app` owns no kind (it closes tutorial popups through
/// `dialog_choice`, which the planner never ranks except for the loot
/// window, see [`dispatch_loot`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// A planner module decides this kind.
    Module(ModuleId),
    /// The combat Brain (dd-brain) decides this kind; no planner module may
    /// emit it.
    CombatBrain,
}

/// The owner of `kind`, or `None` for a kind this table does not know (a
/// future [`ActionKind`]; the wildcard arm exists because the enum is
/// `#[non_exhaustive]`, and `every_action_kind_has_exactly_one_owner` fails
/// until the new kind gets a row).
///
/// Judgement calls (planner.md 5.1-5.5 left them open):
/// - `use_item` is the dungeon module's; the combat Brain issues its own
///   combat item uses and is never dispatched through this router.
/// - `camp` (the make-camp button on the dungeon map) is the dungeon
///   module's; the camp screen's `meal`, `camp_skill` and `end_camp` are the
///   camp module's.
/// - `navigate` is the town module's (building screens, the embark
///   hand-over). The prep stage changes (`navigate` to `party` or
///   `provision`) are **not produced** by any module yet; see `ops`.
/// - `equip` is prep's (trinkets are chosen with the party).
/// - `dialog_choice`, `interact` and `discard_item` are the dungeon
///   module's (loot window, curios, traps, obstacles).
/// - `retreat` is the combat flee button; leaving a dungeon is `abandon`.
pub fn owner_of(kind: ActionKind) -> Option<Owner> {
    use ModuleId::{Camp, Dungeon, Prep, Town};
    Some(match kind {
        ActionKind::Skill | ActionKind::Move | ActionKind::Pass | ActionKind::Retreat => {
            Owner::CombatBrain
        }
        ActionKind::Walk
        | ActionKind::Interact
        | ActionKind::UseItem
        | ActionKind::Camp
        | ActionKind::Abandon
        | ActionKind::EnterBoss
        | ActionKind::DiscardItem
        | ActionKind::DialogChoice => Owner::Module(Dungeon),
        ActionKind::Meal | ActionKind::CampSkill | ActionKind::EndCamp => Owner::Module(Camp),
        ActionKind::ChooseQuest
        | ActionKind::SetParty
        | ActionKind::Equip
        | ActionKind::Provision
        | ActionKind::Embark => Owner::Module(Prep),
        ActionKind::Navigate
        | ActionKind::Treat
        | ActionKind::Upgrade
        | ActionKind::Spend
        | ActionKind::Recruit
        | ActionKind::DismissHero
        | ActionKind::SellItem => Owner::Module(Town),
        _ => return None,
    })
}

/// The action kinds a planner module may emit: every kind whose
/// [`owner_of`] is that module (so no kind is on two lists). `campaign`
/// emits no action (it produces a plan, planner.md 5.5), so its list is
/// empty.
pub fn allowed_kinds(id: ModuleId) -> Vec<ActionKind> {
    ActionKind::ALL
        .iter()
        .copied()
        .filter(|k| owner_of(*k) == Some(Owner::Module(id)))
        .collect()
}

/// Maps the observed screen to its owner.
///
/// `None` is "not read" ([`Unresolved::MissingInput`]); `Other` and screens
/// this table does not know are [`Unresolved::Unsupported`]; both carry
/// [`SCREEN_NOT_READ`]. The match has a wildcard arm because
/// [`Screen`] is `#[non_exhaustive]`: a variant added later is "no action"
/// until it is listed here (and the exhaustive test below fails to remind
/// whoever adds it).
pub fn route(screen: Option<Screen>) -> Resolved<Route> {
    let Some(screen) = screen else {
        return Err(Unresolved::MissingInput(SCREEN_NOT_READ));
    };
    match screen {
        Screen::Town => Ok(Route::Plan(ModuleId::Town)),
        Screen::Prep => Ok(Route::Plan(ModuleId::Prep)),
        Screen::DungeonExplore => Ok(Route::Plan(ModuleId::Dungeon)),
        Screen::Camp => Ok(Route::Plan(ModuleId::Camp)),
        Screen::Combat => Ok(Route::CombatBrain),
        Screen::Popup => Ok(Route::PopupGate),
        Screen::Other => Err(Unresolved::Unsupported(SCREEN_NOT_READ)),
        // Future `Screen` variants: no module, no action.
        _ => Err(Unresolved::Unsupported(SCREEN_NOT_READ)),
    }
}

/// Routes `screen` and asks the matching module in `modules` to rank.
///
/// Errors (all "n/a", nothing to click):
/// - the route errors of [`route`];
/// - [`Unresolved::WrongPhase`] when the screen belongs to the combat Brain
///   or the popup gate (call [`route`] first to tell them apart);
/// - [`Unresolved::Unsupported`] when no module, or more than one, is
///   registered for the routed id, or the module returned a task that is
///   not its own, an action kind outside [`allowed_kinds`], or a click plan
///   that needs another screen;
/// - whatever the module returns, and [`Unresolved::NoLegalAction`] when
///   nothing legal is left.
pub fn dispatch(
    screen: Option<Screen>,
    modules: &[&dyn PlanModule],
    world: &WorldView,
    legal: &[Action],
) -> Resolved<PlanDecision> {
    let id = match route(screen)? {
        Route::Plan(id) => id,
        Route::CombatBrain | Route::PopupGate => {
            return Err(Unresolved::WrongPhase("screen is not a planner screen"));
        }
    };
    // `route` returned Ok(Plan), so the screen is known.
    let screen = screen.ok_or(Unresolved::MissingInput(SCREEN_NOT_READ))?;
    let mut matching = modules.iter().filter(|m| m.id() == id);
    let module = matching
        .next()
        .ok_or(Unresolved::Unsupported("no module registered for screen"))?;
    if matching.next().is_some() {
        return Err(Unresolved::Unsupported(
            "more than one module registered for screen",
        ));
    }
    let decision = legalize(module.rank(world, legal)?, legal)?;
    verify(decision, id, screen)
}

/// The checks every routed decision passes (see [`dispatch`]): each task is
/// the module's own, of an allowed kind, with a click plan for `screen`.
fn verify(decision: PlanDecision, id: ModuleId, screen: Screen) -> Resolved<PlanDecision> {
    for e in decision.entries() {
        if e.task.module != id {
            return Err(Unresolved::Unsupported("task belongs to another module"));
        }
        let kind_ok = e
            .task
            .action
            .typed_kind()
            .is_some_and(|k| allowed_kinds(id).contains(&k));
        if !kind_ok {
            return Err(Unresolved::Unsupported(
                "action kind not allowed for module",
            ));
        }
        if e.task
            .plan
            .steps
            .iter()
            .any(|s| s.requires_screen != screen.name())
        {
            return Err(Unresolved::Unsupported("click plan needs another screen"));
        }
    }
    Ok(decision)
}

/// The loot window (a popup): the one popup the planner ranks. The popup
/// gate in `dd-app` recognises the loot window (sub-screen `PopupLoot`) and
/// asks here; every other popup stays with the gate ([`Route::PopupGate`]).
/// The decision passes [`legalize`] and the same ownership checks as
/// [`dispatch`] (module `dungeon`, kinds of its allowlist, clicks on the
/// `popup` screen). No click path.
pub fn dispatch_loot(
    input: &crate::dungeon::LootInput,
    legal: &[Action],
) -> Resolved<PlanDecision> {
    let decision = legalize(crate::dungeon::decide_loot(input, legal)?.decision, legal)?;
    verify(decision, ModuleId::Dungeon, Screen::Popup)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClickPlan, ClickStep, Task};

    /// The expected owner of every screen in `Screen::ALL`. Adding a
    /// `Screen` variant makes `every_screen_variant_is_covered` fail until a
    /// row is added here and an arm in [`route`].
    const TABLE: &[(Screen, Result<Route, Unresolved>)] = &[
        (Screen::Town, Ok(Route::Plan(ModuleId::Town))),
        (Screen::Prep, Ok(Route::Plan(ModuleId::Prep))),
        (Screen::DungeonExplore, Ok(Route::Plan(ModuleId::Dungeon))),
        (Screen::Combat, Ok(Route::CombatBrain)),
        (Screen::Camp, Ok(Route::Plan(ModuleId::Camp))),
        (Screen::Popup, Ok(Route::PopupGate)),
        (Screen::Other, Err(Unresolved::Unsupported(SCREEN_NOT_READ))),
    ];

    #[test]
    fn every_screen_variant_is_covered() {
        assert_eq!(TABLE.len(), Screen::ALL.len(), "table misses a Screen");
        for s in Screen::ALL {
            let row = TABLE.iter().find(|(t, _)| t == s);
            let (_, want) = row.unwrap_or_else(|| panic!("no row for {}", s.name()));
            assert_eq!(route(Some(*s)), *want, "screen {}", s.name());
        }
    }

    #[test]
    fn unread_screen_is_never_defaulted() {
        assert_eq!(
            route(None),
            Err(Unresolved::MissingInput(SCREEN_NOT_READ)),
            "None must stay unresolved, not become a screen"
        );
        assert_ne!(route(None), route(Some(Screen::Other)));
    }

    #[test]
    fn popup_and_combat_are_never_planner_modules() {
        assert_eq!(route(Some(Screen::Popup)).unwrap().module(), None);
        assert_eq!(route(Some(Screen::Combat)).unwrap().module(), None);
        assert_eq!(route(Some(Screen::Popup)), Ok(Route::PopupGate));
    }

    #[test]
    fn campaign_is_never_a_screen_target() {
        for s in Screen::ALL {
            assert_ne!(
                route(Some(*s)).ok().and_then(Route::module),
                Some(ModuleId::Campaign)
            );
        }
    }

    #[test]
    fn each_screen_has_a_distinct_module() {
        let mut seen = Vec::new();
        for s in Screen::ALL {
            if let Ok(Route::Plan(id)) = route(Some(*s)) {
                assert!(!seen.contains(&id), "two screens share {}", id.as_str());
                seen.push(id);
            }
        }
        assert_eq!(seen.len(), 4);
    }

    /// A module that returns a fixed decision and counts nothing.
    struct Fixed {
        id: ModuleId,
        task_module: ModuleId,
        click_screen: Option<&'static str>,
        action: Action,
    }

    impl PlanModule for Fixed {
        fn id(&self) -> ModuleId {
            self.id
        }

        fn rank(&self, _w: &WorldView, _legal: &[Action]) -> Resolved<PlanDecision> {
            let steps = self
                .click_screen
                .map(|s| {
                    vec![ClickStep {
                        clickable: "x".into(),
                        requires_screen: s.into(),
                    }]
                })
                .unwrap_or_default();
            PlanDecision::from_weights(vec![(
                Task {
                    module: self.task_module,
                    action: self.action.clone(),
                    plan: ClickPlan { steps },
                },
                1.0,
            )])
        }
    }

    fn fixed(id: ModuleId, screen: &'static str) -> Fixed {
        Fixed {
            id,
            task_module: id,
            click_screen: Some(screen),
            action: Action::new(allowed_kinds(id).first().map_or("navigate", |k| k.name()))
                .with("screen", screen),
        }
    }

    fn all_modules() -> Vec<Fixed> {
        vec![
            fixed(ModuleId::Town, "town"),
            fixed(ModuleId::Prep, "prep"),
            fixed(ModuleId::Dungeon, "dungeon_explore"),
            fixed(ModuleId::Camp, "camp"),
            fixed(ModuleId::Campaign, "campaign"),
        ]
    }

    fn run(screen: Option<Screen>, mods: &[Fixed], legal: &[Action]) -> Resolved<PlanDecision> {
        let refs: Vec<&dyn PlanModule> = mods.iter().map(|m| m as &dyn PlanModule).collect();
        dispatch(screen, &refs, &WorldView::default(), legal)
    }

    fn legal_for(mods: &[Fixed]) -> Vec<Action> {
        mods.iter().map(|m| m.action.clone()).collect()
    }

    #[test]
    fn dispatch_ranks_with_the_routed_module_only() {
        let mods = all_modules();
        let legal = legal_for(&mods);
        for (screen, id) in [
            (Screen::Town, ModuleId::Town),
            (Screen::Prep, ModuleId::Prep),
            (Screen::DungeonExplore, ModuleId::Dungeon),
            (Screen::Camp, ModuleId::Camp),
        ] {
            let d = run(Some(screen), &mods, &legal).unwrap();
            assert_eq!(d.entries().len(), 1);
            assert_eq!(d.entries()[0].task.module, id, "screen {}", screen.name());
            assert_eq!(d.total_percent(), 100);
        }
    }

    #[test]
    fn dispatch_has_no_answer_for_unread_other_popup_combat() {
        let mods = all_modules();
        let legal = legal_for(&mods);
        assert_eq!(
            run(None, &mods, &legal),
            Err(Unresolved::MissingInput(SCREEN_NOT_READ))
        );
        assert_eq!(
            run(Some(Screen::Other), &mods, &legal),
            Err(Unresolved::Unsupported(SCREEN_NOT_READ))
        );
        for s in [Screen::Popup, Screen::Combat] {
            assert_eq!(
                run(Some(s), &mods, &legal),
                Err(Unresolved::WrongPhase("screen is not a planner screen")),
                "{}",
                s.name()
            );
        }
    }

    #[test]
    fn dispatch_needs_exactly_one_module_for_the_id() {
        let mut mods = all_modules();
        let legal = legal_for(&mods);
        mods.retain(|m| m.id != ModuleId::Prep);
        assert_eq!(
            run(Some(Screen::Prep), &mods, &legal),
            Err(Unresolved::Unsupported("no module registered for screen"))
        );
        mods.push(fixed(ModuleId::Town, "town"));
        assert_eq!(
            run(Some(Screen::Town), &mods, &legal),
            Err(Unresolved::Unsupported(
                "more than one module registered for screen"
            ))
        );
    }

    #[test]
    fn dispatch_drops_illegal_actions() {
        let mods = all_modules();
        // Nothing legal: no click, no guess.
        assert_eq!(
            run(Some(Screen::Town), &mods, &[]),
            Err(Unresolved::NoLegalAction)
        );
        let other = vec![Action::new("navigate").with("screen", "somewhere else")];
        assert_eq!(
            run(Some(Screen::Town), &mods, &other),
            Err(Unresolved::NoLegalAction)
        );
    }

    #[test]
    fn dispatch_refuses_a_foreign_task_or_click_screen() {
        let legal = vec![fixed(ModuleId::Town, "town").action];
        let mut m = fixed(ModuleId::Town, "town");
        m.task_module = ModuleId::Prep;
        assert_eq!(
            run(Some(Screen::Town), &[m], &legal),
            Err(Unresolved::Unsupported("task belongs to another module"))
        );
        let mut m = fixed(ModuleId::Town, "town");
        m.click_screen = Some("prep");
        assert_eq!(
            run(Some(Screen::Town), &[m], &legal),
            Err(Unresolved::Unsupported("click plan needs another screen"))
        );
    }

    /// Probe from the QA review: a Town module that returns an `embark`
    /// action labelled `ModuleId::Town` is refused even when `embark` is in
    /// the legal list.
    #[test]
    fn dispatch_refuses_an_action_kind_outside_the_module_allowlist() {
        let embark = Action::new("embark");
        let legal = vec![embark.clone()];
        let mut m = fixed(ModuleId::Town, "town");
        m.action = embark;
        assert_eq!(
            run(Some(Screen::Town), &[m], &legal),
            Err(Unresolved::Unsupported(
                "action kind not allowed for module"
            ))
        );
        // A kind that is not a canonical `ActionKind` is refused too.
        let odd = Action::new("Navigate");
        let mut m = fixed(ModuleId::Town, "town");
        m.action = odd.clone();
        assert_eq!(
            run(Some(Screen::Town), &[m], &[odd]),
            Err(Unresolved::Unsupported(
                "action kind not allowed for module"
            ))
        );
    }

    #[test]
    fn allowlists_are_disjoint_where_ownership_matters() {
        // `embark` is prep's alone, `meal` camp's alone, `walk` dungeon's.
        for (kind, owner) in [
            (ActionKind::Embark, ModuleId::Prep),
            (ActionKind::Meal, ModuleId::Camp),
            (ActionKind::Walk, ModuleId::Dungeon),
            (ActionKind::Treat, ModuleId::Town),
        ] {
            for id in [
                ModuleId::Town,
                ModuleId::Prep,
                ModuleId::Dungeon,
                ModuleId::Camp,
                ModuleId::Campaign,
            ] {
                assert_eq!(allowed_kinds(id).contains(&kind), id == owner, "{kind:?}");
            }
        }
        assert!(allowed_kinds(ModuleId::Campaign).is_empty());
    }

    /// Live-ops: every [`ActionKind`] has exactly one owner, and a module's
    /// allowlist is exactly the kinds it owns, so no kind is on two lists.
    #[test]
    fn every_action_kind_has_exactly_one_owner() {
        let modules = [
            ModuleId::Town,
            ModuleId::Prep,
            ModuleId::Dungeon,
            ModuleId::Camp,
            ModuleId::Campaign,
        ];
        for k in ActionKind::ALL {
            let owner = owner_of(*k).unwrap_or_else(|| panic!("{k:?} has no owner row"));
            let listing: Vec<ModuleId> = modules
                .iter()
                .copied()
                .filter(|m| allowed_kinds(*m).contains(k))
                .collect();
            match owner {
                Owner::Module(m) => assert_eq!(listing, vec![m], "{k:?}"),
                Owner::CombatBrain => assert!(listing.is_empty(), "{k:?} is the combat Brain's"),
            }
        }
        // The combat kinds are exactly the four no module may emit.
        let combat: Vec<ActionKind> = ActionKind::ALL
            .iter()
            .copied()
            .filter(|k| owner_of(*k) == Some(Owner::CombatBrain))
            .collect();
        assert_eq!(
            combat,
            [
                ActionKind::Skill,
                ActionKind::Move,
                ActionKind::Pass,
                ActionKind::Retreat
            ]
        );
        // Every other kind is owned by one of the four screen modules;
        // `campaign` owns none.
        assert!(allowed_kinds(ModuleId::Campaign).is_empty());
        let owned: usize = modules.iter().map(|m| allowed_kinds(*m).len()).sum();
        assert_eq!(owned + combat.len(), ActionKind::ALL.len());
    }

    /// The kinds each module owns (pinned: a change here is a design change).
    #[test]
    fn ownership_table_is_pinned() {
        use ActionKind as K;
        let want: [(ModuleId, &[ActionKind]); 4] = [
            (
                ModuleId::Town,
                &[
                    K::Recruit,
                    K::DismissHero,
                    K::Spend,
                    K::Upgrade,
                    K::SellItem,
                    K::Navigate,
                    K::Treat,
                ],
            ),
            (
                ModuleId::Prep,
                &[
                    K::Embark,
                    K::ChooseQuest,
                    K::SetParty,
                    K::Equip,
                    K::Provision,
                ],
            ),
            (
                ModuleId::Dungeon,
                &[
                    K::UseItem,
                    K::Walk,
                    K::Interact,
                    K::Camp,
                    K::Abandon,
                    K::DiscardItem,
                    K::EnterBoss,
                    K::DialogChoice,
                ],
            ),
            (ModuleId::Camp, &[K::CampSkill, K::Meal, K::EndCamp]),
        ];
        for (m, kinds) in want {
            let mut got = allowed_kinds(m);
            let mut exp = kinds.to_vec();
            got.sort();
            exp.sort();
            assert_eq!(got, exp, "{}", m.as_str());
        }
    }

    /// An empty click plan passes the screen check vacuously (documented).
    #[test]
    fn empty_click_plan_passes_the_screen_check_vacuously() {
        let mut m = fixed(ModuleId::Town, "town");
        m.click_screen = None;
        let legal = vec![m.action.clone()];
        assert!(run(Some(Screen::Town), &[m], &legal).is_ok());
    }

    #[test]
    fn module_errors_pass_through_unchanged() {
        struct Na;
        impl PlanModule for Na {
            fn id(&self) -> ModuleId {
                ModuleId::Town
            }
            fn rank(&self, _w: &WorldView, _l: &[Action]) -> Resolved<PlanDecision> {
                Err(Unresolved::MissingInput("gold"))
            }
        }
        let refs: [&dyn PlanModule; 1] = [&Na];
        assert_eq!(
            dispatch(Some(Screen::Town), &refs, &WorldView::default(), &[]),
            Err(Unresolved::MissingInput("gold"))
        );
    }

    #[test]
    fn real_stub_module_answers_na_not_a_click() {
        use crate::dungeon::Dungeon;
        let d = Dungeon::default();
        let refs: [&dyn PlanModule; 1] = [&d];
        assert!(matches!(
            dispatch(
                Some(Screen::DungeonExplore),
                &refs,
                &WorldView::default(),
                &[]
            ),
            Err(Unresolved::MissingInput(_))
        ));
    }
}
