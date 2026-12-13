//! Clickable registry: every button or object the player can click in a
//! screen context of DD1, with its position on the measured 1280x720
//! client (16:9 frame; scaled for other 16:9 sizes, none for other
//! aspects). The advice engine scores the clickables it understands
//! (combat skills, targets, move, pass) and flags the others as
//! "unscored", but the registry for the current context is never omitted:
//! it is logged with every decision (design `docs/design/dd-hud.md` 5.2).
//!
//! `verified` says whether the position was confirmed on the running game
//! (a click or hover had the expected effect, or a pixel probe found the
//! element there). Unverified entries (extrapolated positions) are logged
//! with `verified: false`; the play-test doc lists which ones were checked.

use crate::anchors::{AnchorId, DD1_1280X720};

/// The screen context a clickable belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScreenContext {
    /// A battle: skill bar, units with HP bars on both sides.
    Combat,
    /// Walking a dungeon: party only, map panel.
    DungeonExplore,
    /// A modal popup over any screen (tips, curio, loot, results).
    Popup,
    /// The hamlet (buildings, roster, embark).
    Town,
    /// Not recognised.
    Unknown,
}

impl ScreenContext {
    pub fn name(self) -> &'static str {
        match self {
            ScreenContext::Combat => "combat",
            ScreenContext::DungeonExplore => "dungeon_explore",
            ScreenContext::Popup => "popup",
            ScreenContext::Town => "town",
            ScreenContext::Unknown => "unknown",
        }
    }
}

/// One clickable of the registry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clickable {
    pub id: AnchorId,
    pub context: ScreenContext,
    /// Center and size on the 1280x720 client.
    pub cx: f32,
    pub cy: f32,
    pub w: f32,
    pub h: f32,
    /// Position confirmed on the running game.
    pub verified: bool,
    /// Short stable name for logs.
    pub name: &'static str,
}

#[allow(clippy::too_many_arguments)] // a table row constructor
const fn c(
    id: AnchorId,
    context: ScreenContext,
    cx: f32,
    cy: f32,
    w: f32,
    h: f32,
    verified: bool,
    name: &'static str,
) -> Clickable {
    Clickable {
        id,
        context,
        cx,
        cy,
        w,
        h,
        verified,
        name,
    }
}

use ScreenContext::{Combat, DungeonExplore, Popup, Town};

/// Clickables outside the combat table ([`DD1_1280X720`]).
const EXTRA: &[Clickable] = &[
    // Inventory: 8 x 2 grid in the right panel (combat and dungeon). The
    // first slots were seen holding items at x 683/735/787/839, y ~545.
    c(
        AnchorId::InventorySlot(1),
        DungeonExplore,
        683.0,
        545.0,
        46.0,
        90.0,
        true,
        "inventory_1",
    ),
    c(
        AnchorId::InventorySlot(2),
        DungeonExplore,
        735.0,
        545.0,
        46.0,
        90.0,
        true,
        "inventory_2",
    ),
    c(
        AnchorId::InventorySlot(3),
        DungeonExplore,
        787.0,
        545.0,
        46.0,
        90.0,
        true,
        "inventory_3",
    ),
    c(
        AnchorId::InventorySlot(4),
        DungeonExplore,
        839.0,
        545.0,
        46.0,
        90.0,
        true,
        "inventory_4",
    ),
    c(
        AnchorId::InventorySlot(5),
        DungeonExplore,
        891.0,
        545.0,
        46.0,
        90.0,
        false,
        "inventory_5",
    ),
    c(
        AnchorId::InventorySlot(6),
        DungeonExplore,
        943.0,
        545.0,
        46.0,
        90.0,
        false,
        "inventory_6",
    ),
    c(
        AnchorId::InventorySlot(7),
        DungeonExplore,
        995.0,
        545.0,
        46.0,
        90.0,
        false,
        "inventory_7",
    ),
    c(
        AnchorId::InventorySlot(8),
        DungeonExplore,
        1047.0,
        545.0,
        46.0,
        90.0,
        false,
        "inventory_8",
    ),
    c(
        AnchorId::InventorySlot(9),
        DungeonExplore,
        683.0,
        650.0,
        46.0,
        90.0,
        false,
        "inventory_9",
    ),
    c(
        AnchorId::InventorySlot(10),
        DungeonExplore,
        735.0,
        650.0,
        46.0,
        90.0,
        false,
        "inventory_10",
    ),
    c(
        AnchorId::InventorySlot(11),
        DungeonExplore,
        787.0,
        650.0,
        46.0,
        90.0,
        false,
        "inventory_11",
    ),
    c(
        AnchorId::InventorySlot(12),
        DungeonExplore,
        839.0,
        650.0,
        46.0,
        90.0,
        false,
        "inventory_12",
    ),
    c(
        AnchorId::InventorySlot(13),
        DungeonExplore,
        891.0,
        650.0,
        46.0,
        90.0,
        false,
        "inventory_13",
    ),
    c(
        AnchorId::InventorySlot(14),
        DungeonExplore,
        943.0,
        650.0,
        46.0,
        90.0,
        false,
        "inventory_14",
    ),
    c(
        AnchorId::InventorySlot(15),
        DungeonExplore,
        995.0,
        650.0,
        46.0,
        90.0,
        false,
        "inventory_15",
    ),
    c(
        AnchorId::InventorySlot(16),
        DungeonExplore,
        1047.0,
        650.0,
        46.0,
        90.0,
        false,
        "inventory_16",
    ),
    // Trinkets of the selected hero (left panel, next to the equipment).
    c(
        AnchorId::TrinketSlot(1),
        DungeonExplore,
        510.0,
        650.0,
        46.0,
        90.0,
        false,
        "trinket_1",
    ),
    c(
        AnchorId::TrinketSlot(2),
        DungeonExplore,
        572.0,
        650.0,
        46.0,
        90.0,
        false,
        "trinket_2",
    ),
    // Map panel (dungeon: click an adjacent room or corridor to travel).
    c(
        AnchorId::MapPanel,
        DungeonExplore,
        868.0,
        600.0,
        430.0,
        200.0,
        true,
        "map_panel",
    ),
    // Dungeon walking (docs/design/dungeon-walk.md): the map icon of the
    // best 1-3 walk candidates. The rect is the whole map panel (the point
    // inside it comes from a map-to-screen transform nobody has measured),
    // so none of these is verified and none may be drawn or clicked.
    c(
        AnchorId::WalkMapTarget(1),
        DungeonExplore,
        868.0,
        600.0,
        430.0,
        200.0,
        false,
        "walk_target_1",
    ),
    c(
        AnchorId::WalkMapTarget(2),
        DungeonExplore,
        868.0,
        600.0,
        430.0,
        200.0,
        false,
        "walk_target_2",
    ),
    c(
        AnchorId::WalkMapTarget(3),
        DungeonExplore,
        868.0,
        600.0,
        430.0,
        200.0,
        false,
        "walk_target_3",
    ),
    // Popups and transition screens.
    c(
        AnchorId::PopupClose,
        Popup,
        1007.0,
        113.0,
        24.0,
        24.0,
        true,
        "popup_close",
    ),
    // D-073 (proposed) popup-dismiss targets: the only clickables the
    // popup-dismiss action may press. The close X was measured in a
    // frame (2026-12-13, "Blood" tutorial popup: ring x992-1023 y100-130,
    // glyph centre ~(1007,115)); the continue position is a copy of the
    // entry above. The close X is `verified: true` for the tutorial
    // popup kind that was measured (D-073, head's instruction after the
    // frame measurement); the continue button sits on Embark and stays
    // `false` until it has its own probe and verification.
    c(
        AnchorId::PopupDismissClose,
        Popup,
        1007.0,
        115.0,
        32.0,
        32.0,
        true,
        "popup_dismiss_close",
    ),
    c(
        AnchorId::PopupDismissContinue,
        Popup,
        640.0,
        672.0,
        200.0,
        36.0,
        false,
        "popup_dismiss_continue",
    ),
    c(
        AnchorId::LootTakeAll,
        Popup,
        825.0,
        388.0,
        70.0,
        40.0,
        true,
        "loot_take_all",
    ),
    c(
        AnchorId::BottomCenterButton,
        Popup,
        640.0,
        672.0,
        200.0,
        36.0,
        true,
        "next_or_return",
    ),
    c(
        AnchorId::BottomCenterButton,
        Town,
        640.0,
        672.0,
        200.0,
        36.0,
        true,
        "embark_or_prepare",
    ),
];

fn combat_name(id: AnchorId) -> &'static str {
    match id {
        AnchorId::SkillSlot(1) => "skill_1",
        AnchorId::SkillSlot(2) => "skill_2",
        AnchorId::SkillSlot(3) => "skill_3",
        AnchorId::SkillSlot(4) => "skill_4",
        AnchorId::MoveButton => "move",
        AnchorId::PassButton => "pass",
        AnchorId::RetreatButton => "retreat",
        AnchorId::HeroRank(1) => "hero_1",
        AnchorId::HeroRank(2) => "hero_2",
        AnchorId::HeroRank(3) => "hero_3",
        AnchorId::HeroRank(4) => "hero_4",
        AnchorId::EnemyRank(1) => "enemy_1",
        AnchorId::EnemyRank(2) => "enemy_2",
        AnchorId::EnemyRank(3) => "enemy_3",
        AnchorId::EnemyRank(4) => "enemy_4",
        _ => "other",
    }
}

/// Combat positions not yet confirmed on the game.
fn combat_verified(id: AnchorId) -> bool {
    !matches!(
        id,
        AnchorId::EnemyRank(3) | AnchorId::EnemyRank(4) | AnchorId::RetreatButton
    )
}

/// Every clickable of `context` (combat also lists the inventory, which is
/// usable in battles).
pub fn registry(context: ScreenContext) -> Vec<Clickable> {
    let mut out = Vec::new();
    if context == Combat {
        out.extend(DD1_1280X720.iter().map(|&(id, cx, cy, w, h)| {
            c(
                id,
                Combat,
                cx,
                cy,
                w,
                h,
                combat_verified(id),
                combat_name(id),
            )
        }));
    }
    let want = if context == Combat {
        DungeonExplore
    } else {
        context
    };
    out.extend(
        EXTRA
            .iter()
            .copied()
            .filter(|k| {
                k.context == want
                    && !(context == Combat
                        && matches!(k.id, AnchorId::MapPanel | AnchorId::WalkMapTarget(_)))
            })
            .map(|mut k| {
                // The inventory positions were seen in the dungeon view; in
                // combat they are `verified: false` (so never drawn as a
                // badge, never clicked) until E-ITEM Q5 confirms key = grid
                // slot and a combat-frame probe confirms the positions
                // (D-075). Re-enabling needs a recorded measurement.
                if context == Combat && matches!(k.id, AnchorId::InventorySlot(_)) {
                    k.context = Combat;
                    k.verified = false;
                }
                k
            }),
    );
    out
}

/// The walk targets (docs/design/dungeon-walk.md), the only positions the
/// walk action may ever click; their `verified` flags gate it.
pub fn walk_targets() -> Vec<Clickable> {
    registry(DungeonExplore)
        .into_iter()
        .filter(|k| matches!(k.id, AnchorId::WalkMapTarget(_)))
        .collect()
}

/// A keyboard binding of the dungeon screen, as data. **No code sends keys**
/// (the PC helpers are mouse-only, CI forbids key input); the table exists so
/// the measurement in `docs/design/dungeon-walk.md` 6 has names to confirm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyBinding {
    /// Stable name for logs.
    pub name: &'static str,
    /// Default key as the key-binding lists give it **[unverified]**.
    pub key: &'static str,
    pub context: ScreenContext,
    /// Confirmed on the running game. `false` for every entry today.
    pub verified: bool,
}

/// Keys that matter for walking: default bindings from a key-binding list
/// (magicgameworld.com, A / D / Tab) **[unverified on the running game]**.
pub const WALK_KEYS: &[KeyBinding] = &[
    KeyBinding {
        name: "walk_left",
        key: "A",
        context: DungeonExplore,
        verified: false,
    },
    KeyBinding {
        name: "walk_right",
        key: "D",
        context: DungeonExplore,
        verified: false,
    },
    KeyBinding {
        name: "toggle_map_inventory",
        key: "Tab",
        context: DungeonExplore,
        verified: false,
    },
];

/// The popup-dismiss targets (D-073), the only positions that action may
/// click; their `verified` flags gate it.
pub fn popup_dismiss_targets() -> Vec<Clickable> {
    registry(Popup)
        .into_iter()
        .filter(|k| {
            matches!(
                k.id,
                AnchorId::PopupDismissClose | AnchorId::PopupDismissContinue
            )
        })
        .collect()
}

/// Every clickable of every context (for the anchor set).
pub fn all() -> Vec<Clickable> {
    let mut out = registry(Combat);
    for ctx in [DungeonExplore, Popup, Town] {
        for k in registry(ctx) {
            if !out.iter().any(|o| o.id == k.id) {
                out.push(k);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_context_has_its_clickables_inside_the_frame() {
        for ctx in [Combat, DungeonExplore, Popup, Town] {
            let r = registry(ctx);
            assert!(!r.is_empty(), "{ctx:?}");
            for k in &r {
                assert!(
                    k.cx - k.w / 2.0 >= 0.0 && k.cx + k.w / 2.0 <= 1280.0,
                    "{k:?}"
                );
                assert!(
                    k.cy - k.h / 2.0 >= 0.0 && k.cy + k.h / 2.0 <= 720.0,
                    "{k:?}"
                );
                assert!(!k.name.is_empty() && k.name != "other", "{k:?}");
            }
        }
        let combat = registry(Combat);
        for id in [
            AnchorId::SkillSlot(1),
            AnchorId::SkillSlot(4),
            AnchorId::MoveButton,
            AnchorId::PassButton,
            AnchorId::RetreatButton,
            AnchorId::HeroRank(4),
            AnchorId::EnemyRank(4),
            AnchorId::InventorySlot(16),
        ] {
            assert!(combat.iter().any(|k| k.id == id), "{id:?}");
        }
        // Inventory slots 1-16 are listed in combat with the combat context
        // and are all unverified there (D-075 security review B1); the
        // dungeon view keeps its own measured entries.
        let inv: Vec<_> = combat
            .iter()
            .filter(|k| matches!(k.id, AnchorId::InventorySlot(_)))
            .collect();
        assert_eq!(inv.len(), 16);
        assert!(inv.iter().all(|k| k.context == Combat && !k.verified));
        assert!(
            registry(DungeonExplore)
                .iter()
                .any(|k| k.id == AnchorId::InventorySlot(1) && k.verified)
        );
        assert!(!combat.iter().any(|k| k.id == AnchorId::MapPanel));
        assert!(all().iter().any(|k| k.id == AnchorId::PopupClose));
        // Dungeon walking: three target slots inside the map panel, none of
        // them verified, and no key binding is claimed verified.
        let w = walk_targets();
        assert_eq!(w.len(), 3);
        assert!(w.iter().all(|k| !k.verified && k.context == DungeonExplore));
        assert!(WALK_KEYS.iter().all(|k| !k.verified));
        assert!(
            registry(Combat)
                .iter()
                .all(|k| !matches!(k.id, AnchorId::WalkMapTarget(_)))
        );
        // D-073: both dismiss targets exist. `verified` on the close X means: position measured from one frame, authorised for the first live click test, click result pending; the continue button is unmeasured (false).
        let t = popup_dismiss_targets();
        assert_eq!(t.len(), 2);
        assert!(t.iter().all(|k| k.context == Popup));
        // Only the measured close X is verified; continue sits on Embark.
        assert!(
            t.iter()
                .any(|k| k.name == "popup_dismiss_close" && k.verified)
        );
        assert!(
            t.iter()
                .any(|k| k.name == "popup_dismiss_continue" && !k.verified)
        );
        // The helper's own table (tools/pc-helpers/popup.ps1) must say the
        // same positions and verified flags (M2).
        let ps1 = include_str!("../../../tools/pc-helpers/popup.ps1");
        for k in &t {
            let want = format!(
                "{} = @{{ x = {}; y = {}; verified = ${} }}",
                k.name, k.cx as i32, k.cy as i32, k.verified
            );
            assert!(ps1.contains(&want), "popup.ps1 table differs: {want}");
        }
    }
}
