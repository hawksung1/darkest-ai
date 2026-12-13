//! `dungeon` module stub (planner.md 5.3): walking, curios, traps, retreat inside a raid.
//! Pure function of `WorldView`: `Unresolved` for a missing input, a missing
//! data table, and (S0) for the absent ranking itself. No click path.

use dd_core::Action;
use dd_data::outofcombat::OocDomain;

use crate::{ModuleId, PlanDecision, PlanModule, Resolved, WorldView, stub_gate};

/// Data tables this module needs before it can rank anything.
pub const REQUIRED_DATA: &[OocDomain] = &[OocDomain::Dungeons, OocDomain::Curios, OocDomain::Traps];

/// Stub of the `dungeon` module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Dungeon;

impl PlanModule for Dungeon {
    fn id(&self) -> ModuleId {
        ModuleId::Dungeon
    }

    fn rank(&self, world: &WorldView, _legal: &[Action]) -> Resolved<PlanDecision> {
        if world.raid_active == Some(false) {
            return Err(crate::Unresolved::WrongPhase("no raid under way"));
        }
        stub_gate(
            ModuleId::Dungeon,
            world,
            &[
                ("raid_active", world.raid_active.is_some()),
                ("map_rooms_known", world.map_rooms_known.is_some()),
                ("torch", world.torch.is_some()),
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
            Dungeon.rank(&w, &[]),
            Err(Unresolved::MissingInput("raid_active"))
        );
        w.raid_active = Some(false);
        assert_eq!(
            Dungeon.rank(&w, &[]),
            Err(Unresolved::WrongPhase("no raid under way"))
        );
        w.raid_active = Some(true);
        w.map_rooms_known = Some(3);
        assert_eq!(
            Dungeon.rank(&w, &[]),
            Err(Unresolved::MissingInput("torch"))
        );
        w.torch = Some(100);
        w.data_loaded = Some(Default::default());
        assert!(matches!(
            Dungeon.rank(&w, &[]),
            Err(Unresolved::MissingData(_))
        ));
        w.data_loaded = Some(REQUIRED_DATA.iter().copied().collect());
        assert_eq!(
            Dungeon.rank(&w, &[]),
            Err(Unresolved::NotImplemented(ModuleId::Dungeon))
        );
    }
}
