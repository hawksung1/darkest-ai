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
}

impl AnchorSet {
    /// An empty, untrusted set: nothing is highlighted.
    pub fn none() -> Self {
        AnchorSet {
            name: "none".into(),
            trusted: false,
            aspect: AspectPolicy::Stretch,
            entries: Vec::new(),
        }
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
}
