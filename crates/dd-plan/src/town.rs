//! `town` module stub (planner.md 5.1): treatments, upgrades, recruiting in the hamlet.
//! Pure function of `WorldView`: `Unresolved` for a missing input, a missing
//! data table, and (S0) for the absent ranking itself. No click path.

use dd_core::Action;
use dd_data::outofcombat::OocDomain;

use crate::{ModuleId, PlanDecision, PlanModule, Resolved, WorldView, stub_gate};

/// Data tables this module needs before it can rank anything.
pub const REQUIRED_DATA: &[OocDomain] = &[OocDomain::Campaign, OocDomain::Upgrades];

/// Stub of the `town` module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Town;

impl PlanModule for Town {
    fn id(&self) -> ModuleId {
        ModuleId::Town
    }

    fn rank(&self, world: &WorldView, _legal: &[Action]) -> Resolved<PlanDecision> {
        stub_gate(
            ModuleId::Town,
            world,
            &[
                ("gold", world.gold.is_some()),
                ("roster_size", world.roster_size.is_some()),
                ("clock.week", world.clock.week.is_some()),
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
        assert_eq!(Town.rank(&w, &[]), Err(Unresolved::MissingInput("gold")));
        w.gold = Some(0);
        w.roster_size = Some(4);
        assert_eq!(
            Town.rank(&w, &[]),
            Err(Unresolved::MissingInput("clock.week"))
        );
        w.clock.week = Some(1);
        assert_eq!(
            Town.rank(&w, &[]),
            Err(Unresolved::MissingInput("data_loaded"))
        );
        w.data_loaded = Some(Default::default());
        assert!(matches!(
            Town.rank(&w, &[]),
            Err(Unresolved::MissingData(_))
        ));
        w.data_loaded = Some(REQUIRED_DATA.iter().copied().collect());
        assert_eq!(
            Town.rank(&w, &[]),
            Err(Unresolved::NotImplemented(ModuleId::Town))
        );
    }
}
