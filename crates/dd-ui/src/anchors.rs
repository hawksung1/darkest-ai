//! Named UI positions of the game screen in normalized frame coordinates.
//! Real anchor sets come from calibration against the running game (later
//! work, design 11.4); until then only the clearly marked demo set exists.

use crate::geom::{AspectPolicy, NRect};

/// A game UI element a highlight can point at. Ranks are 1-based.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AnchorId {
    /// A hero standing in rank 1-4 (combat).
    HeroRank(u8),
    /// A monster standing in rank 1-4 (combat).
    EnemyRank(u8),
    /// The acting hero's skill button 1-4 (the four selected skills).
    SkillSlot(u8),
    /// The move button of the skill bar.
    MoveButton,
    /// The pass button of the skill bar.
    PassButton,
    /// The retreat (flee) button of the combat screen.
    RetreatButton,
    /// Inventory slot 1-16 (row-major, top row first).
    InventorySlot(u8),
    /// Trinket slot 1-2 of the selected hero.
    TrinketSlot(u8),
    /// Close button of a modal popup (tips, curios, dialogs).
    PopupClose,
    /// "Take all" of the loot window.
    LootTakeAll,
    /// The bottom-center button of result/transition screens (next, return
    /// to town, embark).
    BottomCenterButton,
    /// The one dismiss button of a modal popup that the popup-dismiss action
    /// (D-073, proposed) may click: the close "X" of a tutorial / item
    /// explanation. Separate from [`AnchorId::PopupClose`] so its verified
    /// flag is its own (`false` until measured on the running game).
    PopupDismissClose,
    /// Bottom-centre continue / next / return button of a loot or result
    /// popup, same rules as [`AnchorId::PopupDismissClose`].
    PopupDismissContinue,
    /// The dungeon map panel (rooms are clicked on it).
    MapPanel,
    /// The map icon of the area the dungeon walker would click, by rank of
    /// the walk candidate (1 = best, 1..=3 are badged). The registry gives
    /// only the map panel's rect for it: the real point depends on a
    /// map-to-screen transform that has not been measured
    /// (`docs/design/dungeon-walk.md` 6), so these entries are
    /// `verified: false` and are never drawn or clicked.
    WalkMapTarget(u8),
}

/// A set of anchors for one display setup (aspect class + game UI scale).
#[derive(Debug, Clone, PartialEq)]
pub struct AnchorSet {
    /// Stable name, e.g. `"demo-16x9"` or a calibrated setup key.
    pub name: String,
    /// `true` only for sets that passed calibration on the user's setup.
    /// Untrusted sets are never drawn unless a caller explicitly asks for it
    /// (the demo), because a wrong highlight is worse than none (design 11.1).
    pub trusted: bool,
    /// How the frame these anchors are relative to sits in the client area.
    pub aspect: AspectPolicy,
    pub entries: Vec<(AnchorId, NRect)>,
    /// Entries whose position was not confirmed on the game (extrapolated).
    /// They are never highlighted, even in a trusted set (review 2026-12-12
    /// M-3); an Actuator must refuse them.
    pub unverified: Vec<AnchorId>,
}

impl AnchorSet {
    /// An empty, untrusted set: nothing is highlighted.
    pub fn none() -> Self {
        AnchorSet {
            name: "none".into(),
            trusted: false,
            aspect: AspectPolicy::Stretch,
            entries: Vec::new(),
            unverified: Vec::new(),
        }
    }

    /// Whether `id` may be highlighted: present, and not marked unverified.
    pub fn is_verified(&self, id: AnchorId) -> bool {
        self.get(id).is_some() && !self.unverified.contains(&id)
    }

    pub fn get(&self, id: AnchorId) -> Option<NRect> {
        self.entries.iter().find(|(k, _)| *k == id).map(|(_, r)| *r)
    }

    /// **Placeholder positions for the demo only.** Rough guesses of DD1's
    /// 16:9 combat layout (heroes left of center, monsters right, skill bar
    /// bottom-left), NOT measured on the game: `trusted` is `false`.
    pub fn demo_placeholder() -> Self {
        let mut entries = Vec::new();
        for r in 1..=4u8 {
            let i = f32::from(r - 1);
            entries.push((
                AnchorId::HeroRank(r),
                NRect::new(0.40 - 0.085 * i, 0.38, 0.075, 0.30),
            ));
            entries.push((
                AnchorId::EnemyRank(r),
                NRect::new(0.53 + 0.085 * i, 0.38, 0.075, 0.30),
            ));
            entries.push((
                AnchorId::SkillSlot(r),
                NRect::new(0.255 + 0.042 * i, 0.735, 0.038, 0.066),
            ));
        }
        entries.push((AnchorId::MoveButton, NRect::new(0.426, 0.735, 0.030, 0.066)));
        entries.push((AnchorId::PassButton, NRect::new(0.460, 0.735, 0.030, 0.066)));
        AnchorSet {
            name: "demo-16x9".into(),
            trusted: false,
            aspect: AspectPolicy::Fit(16.0 / 9.0),
            entries,
            unverified: Vec::new(),
        }
    }
}

/// Combat layout of DD1 measured on a 1280x720 windowed client (build
/// 28385), in client pixels: `(anchor, center x, center y, width, height)`.
/// Sources: `docs/research/save-timing-experiment.md` 6 (skill buttons, pass,
/// enemy rank 1/2 click points) and the advice-mode play-test
/// (`docs/research/advice-mode-playtest.md`, skill bar icons, hero sprites,
/// enemy ranks 3/4). The game draws its UI relative to a 16:9 frame, so the
/// set is used for 16:9 clients of any size; other aspects need their own
/// calibration ([`AnchorSet::dd1_for_client`]).
pub const DD1_1280X720: &[(AnchorId, f32, f32, f32, f32)] = &[
    // Skill bar: slot 1 gold frame measured at x 348-393, y 504-549;
    // pitch 50.5 px. The rects are drawn 5 px larger than the button on
    // every side so the HUD outline never lands on the rows where the
    // screen reader looks for the game's own gold "selected" frame.
    (AnchorId::SkillSlot(1), 370.5, 526.5, 56.0, 58.0),
    (AnchorId::SkillSlot(2), 421.0, 526.5, 56.0, 58.0),
    (AnchorId::SkillSlot(3), 471.5, 526.5, 56.0, 58.0),
    (AnchorId::SkillSlot(4), 522.0, 526.5, 56.0, 58.0),
    (AnchorId::MoveButton, 572.5, 526.5, 56.0, 58.0),
    (AnchorId::PassButton, 606.0, 527.0, 16.0, 44.0),
    // Not yet hover-verified (see the clickable registry for status).
    (AnchorId::RetreatButton, 1105.0, 515.0, 30.0, 30.0),
    // Units: centered on their HP bar (measured x ranges at y = 466:
    // heroes 486-551, 382-447, 279-344, 175-240; enemies 728-793, 832-897;
    // enemy ranks 3/4 extrapolated at the same 104 px pitch).
    (AnchorId::HeroRank(1), 518.5, 350.0, 90.0, 200.0),
    (AnchorId::HeroRank(2), 414.5, 350.0, 90.0, 200.0),
    (AnchorId::HeroRank(3), 311.5, 350.0, 90.0, 200.0),
    (AnchorId::HeroRank(4), 207.5, 350.0, 90.0, 200.0),
    (AnchorId::EnemyRank(1), 760.5, 350.0, 90.0, 200.0),
    (AnchorId::EnemyRank(2), 864.5, 350.0, 90.0, 200.0),
    (AnchorId::EnemyRank(3), 968.5, 350.0, 90.0, 200.0),
    (AnchorId::EnemyRank(4), 1072.5, 350.0, 90.0, 200.0),
];

impl AnchorSet {
    /// The measured DD1 layout (every clickable of
    /// [`crate::clickables::all`], combat table [`DD1_1280X720`]) as a
    /// trusted set relative to a 16:9 frame.
    pub fn dd1_16x9() -> Self {
        let (fw, fh) = (1280.0f32, 720.0f32);
        let all = crate::clickables::all();
        AnchorSet {
            name: "dd1-16x9-measured-1280x720".into(),
            trusted: true,
            aspect: AspectPolicy::Fit(16.0 / 9.0),
            entries: all
                .iter()
                .map(|k| {
                    (
                        k.id,
                        NRect::new(
                            (k.cx - k.w / 2.0) / fw,
                            (k.cy - k.h / 2.0) / fh,
                            k.w / fw,
                            k.h / fh,
                        ),
                    )
                })
                .collect(),
            unverified: all.iter().filter(|k| !k.verified).map(|k| k.id).collect(),
        }
    }

    /// The anchor set for a game client of `w` x `h` pixels: the measured
    /// set only at the measured size, 1280x720. Other sizes (also other
    /// 16:9 ones) get none until a probe or calibration confirms the layout
    /// there (review 2026-12-12 M-3: no highlight is better than a wrong
    /// one).
    pub fn dd1_for_client(w: u32, h: u32) -> Self {
        if (w, h) == (1280, 720) {
            AnchorSet::dd1_16x9()
        } else {
            AnchorSet::none()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_set_is_untrusted_and_inside_the_frame() {
        let s = AnchorSet::demo_placeholder();
        assert!(!s.trusted);
        for (id, r) in &s.entries {
            assert!(
                r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= 1.0 && r.y + r.h <= 1.0,
                "{id:?}"
            );
        }
        assert!(s.get(AnchorId::EnemyRank(4)).is_some());
        assert!(AnchorSet::none().get(AnchorId::HeroRank(1)).is_none());
    }

    #[test]
    fn dd1_set_covers_every_clickable_and_scales_with_the_client() {
        use crate::geom::FrameTransform;
        let s = AnchorSet::dd1_16x9();
        assert!(s.trusted);
        for r in 1..=4u8 {
            for id in [
                AnchorId::HeroRank(r),
                AnchorId::EnemyRank(r),
                AnchorId::SkillSlot(r),
            ] {
                assert!(s.get(id).is_some(), "{id:?}");
            }
        }
        assert!(s.get(AnchorId::MoveButton).is_some());
        assert!(s.get(AnchorId::PassButton).is_some());
        for (id, r) in &s.entries {
            assert!(
                r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= 1.0 && r.y + r.h <= 1.0,
                "{id:?}"
            );
        }
        // Skill slot 1 lands on the measured button at 1280x720 and at the
        // same relative spot at 1920x1080.
        let r = s.get(AnchorId::SkillSlot(1)).unwrap();
        let a = FrameTransform::for_client(1280.0, 720.0, s.aspect).rect(r);
        assert!((a.x + a.w / 2.0 - 370.5).abs() < 0.5 && (a.y + a.h / 2.0 - 526.5).abs() < 0.5);
        let b = FrameTransform::for_client(1920.0, 1080.0, s.aspect).rect(r);
        assert!((b.x + b.w / 2.0 - 370.5 * 1.5).abs() < 0.5);
        // Ranks are ordered on screen: heroes right to left, enemies left
        // to right from the middle.
        let cx = |id| {
            let r = s.get(id).unwrap();
            r.x + r.w / 2.0
        };
        assert!(cx(AnchorId::HeroRank(1)) > cx(AnchorId::HeroRank(4)));
        assert!(cx(AnchorId::EnemyRank(1)) < cx(AnchorId::EnemyRank(4)));
        assert!(cx(AnchorId::HeroRank(1)) < 0.5 && cx(AnchorId::EnemyRank(1)) > 0.5);
        // HUD outlines of skill slots stay off the screen reader's probe
        // rows (503-507 at 720p).
        let slot = s.get(AnchorId::SkillSlot(1)).unwrap();
        let (top, bottom) = (slot.y * 720.0, (slot.y + slot.h) * 720.0);
        assert!(top + 3.0 < 503.0 && bottom - 3.0 > 548.0, "{top} {bottom}");
        // Only the measured size gets the set; extrapolated entries are
        // marked unverified.
        assert!(AnchorSet::dd1_for_client(1280, 720).trusted);
        assert!(!AnchorSet::dd1_for_client(1920, 1080).trusted);
        assert!(!AnchorSet::dd1_for_client(3840, 2160).trusted);
        assert!(!s.is_verified(AnchorId::RetreatButton));
        assert!(!s.is_verified(AnchorId::EnemyRank(4)));
        assert!(s.is_verified(AnchorId::EnemyRank(1)));
        assert!(!AnchorSet::dd1_for_client(2560, 1080).trusted);
        assert!(!AnchorSet::dd1_for_client(1280, 0).trusted);
    }
}
