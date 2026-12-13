//! `camp` module stub (planner.md 5.4): camp skills and meal inside a raid.
//! Pure function of `WorldView`: `Unresolved` for a missing input, a missing
//! data table, and (S0) for the absent ranking itself. No click path.

use dd_core::Action;
use dd_data::outofcombat::OocDomain;

use crate::{ModuleId, PlanDecision, PlanModule, Resolved, WorldView, stub_gate};

/// Data tables this module needs before it can rank anything.
pub const REQUIRED_DATA: &[OocDomain] = &[OocDomain::Inventory];

/// Stub of the `camp` module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Camp;

impl PlanModule for Camp {
    fn id(&self) -> ModuleId {
        ModuleId::Camp
    }

    fn rank(&self, world: &WorldView, _legal: &[Action]) -> Resolved<PlanDecision> {
        if world.raid_active == Some(false) {
            return Err(crate::Unresolved::WrongPhase("no raid under way"));
        }
        stub_gate(
            ModuleId::Camp,
            world,
            &[
                ("raid_active", world.raid_active.is_some()),
                ("camp_points", world.camp_points.is_some()),
                ("food", world.food.is_some()),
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
            Camp.rank(&w, &[]),
            Err(Unresolved::MissingInput("raid_active"))
        );
        w.raid_active = Some(true);
        w.camp_points = Some(12);
        assert_eq!(Camp.rank(&w, &[]), Err(Unresolved::MissingInput("food")));
        w.food = Some(8);
        w.data_loaded = Some(Default::default());
        assert!(matches!(
            Camp.rank(&w, &[]),
            Err(Unresolved::MissingData(_))
        ));
        w.data_loaded = Some(REQUIRED_DATA.iter().copied().collect());
        assert_eq!(
            Camp.rank(&w, &[]),
            Err(Unresolved::NotImplemented(ModuleId::Camp))
        );
    }
}
