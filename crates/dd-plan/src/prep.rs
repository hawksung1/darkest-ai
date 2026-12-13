//! `prep` module stub (planner.md 5.2): quest, party, trinkets and provisions before embarking.
//! Pure function of `WorldView`: `Unresolved` for a missing input, a missing
//! data table, and (S0) for the absent ranking itself. No click path.

use dd_core::Action;
use dd_data::outofcombat::OocDomain;

use crate::{ModuleId, PlanDecision, PlanModule, Resolved, WorldView, stub_gate};

/// Data tables this module needs before it can rank anything.
pub const REQUIRED_DATA: &[OocDomain] = &[OocDomain::Campaign, OocDomain::Inventory];

/// Stub of the `prep` module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Prep;

impl PlanModule for Prep {
    fn id(&self) -> ModuleId {
        ModuleId::Prep
    }

    fn rank(&self, world: &WorldView, _legal: &[Action]) -> Resolved<PlanDecision> {
        stub_gate(
            ModuleId::Prep,
            world,
            &[
                ("quests_on_offer", world.quests_on_offer.is_some()),
                ("roster_size", world.roster_size.is_some()),
                ("gold", world.gold.is_some()),
            ],
            REQUIRED_DATA,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Unresolved;

    #[test]
    fn stub_never_guesses() {
        let mut w = WorldView::default();
        assert_eq!(
            Prep.rank(&w, &[]),
            Err(Unresolved::MissingInput("quests_on_offer"))
        );
        w.quests_on_offer = Some(vec![]);
        w.roster_size = Some(4);
        w.gold = Some(0);
        w.data_loaded = Some(Default::default());
        assert!(matches!(
            Prep.rank(&w, &[]),
            Err(Unresolved::MissingData(_))
        ));
        w.data_loaded = Some(REQUIRED_DATA.iter().copied().collect());
        assert_eq!(
            Prep.rank(&w, &[]),
            Err(Unresolved::NotImplemented(ModuleId::Prep))
        );
    }
}
