//! The HUD as a click-flow state machine (user requirement 2026-12-11,
//! design `docs/design/dd-hud.md` 5.2). A combat action takes one or two
//! clicks: (A) choose the skill slot (or move / pass / retreat), then (B)
//! choose the target. Badges always label what can be clicked *at this
//! step*:
//!
//! * Step A (no skill selected): each skill slot carries the best score of
//!   that skill over its targets; move, pass and retreat carry their own.
//! * Step B (skill `k` selected on screen): the valid targets of `k` carry
//!   their action scores; the other usable slots stay labeled (switching
//!   skill), with their best score.
//!
//! At most three badges per step: the three best clickables, and the best
//! one is always among them (gold). The plan for the best action names
//! both clicks up front ("skill 1 → enemy 2").

use dd_ui::model::{Highlight, HudAction};
use dd_ui::{AnchorId, Message};

/// Which click of the flow the player is at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickStep {
    /// Nothing selected: the first click chooses the skill or command.
    ChooseCommand,
    /// Skill slot 1-4 selected (seen on screen): the next click is a target.
    ChooseTarget { slot: u8 },
}

/// The first click of an action (its command button).
fn command_anchor(a: &HudAction) -> Option<AnchorId> {
    a.highlights.first().copied().filter(|h| {
        matches!(
            h,
            AnchorId::SkillSlot(_)
                | AnchorId::MoveButton
                | AnchorId::PassButton
                | AnchorId::RetreatButton
        )
    })
}

/// The second click of an action (its target), if it has one.
fn target_anchor(a: &HudAction) -> Option<AnchorId> {
    (a.highlights.len() >= 2).then(|| a.highlights[a.highlights.len() - 1])
}

fn score(a: &HudAction) -> f32 {
    a.prob.filter(|p| p.is_finite()).unwrap_or(0.0)
}

/// Badges for `step` from the ranked rows (best first). Returns at most
/// `max_badges` badge highlights plus an outline on the selected slot.
pub fn badges(actions: &[HudAction], step: ClickStep, max_badges: usize) -> Vec<Highlight> {
    // (anchor, value, row index of its best row, interval of the value).
    // Rows come already ordered (best first, ties and saturation resolved
    // deterministically by the advice); a clickable takes the value of its
    // first (best) row and is ranked by that row's position, so badges
    // never reorder by rollout noise and work for any score direction
    // (win % higher is better, hp lost lower is better).
    type Cand = (AnchorId, f32, usize, Option<(f32, f32)>);
    let mut cands: Vec<Cand> = Vec::new();
    let mut push = |anchor: AnchorId, v: f32, row: usize, ci: Option<(f32, f32)>| {
        if !cands.iter().any(|c| c.0 == anchor) {
            cands.push((anchor, v, row, ci));
        }
    };
    let selected = match step {
        ClickStep::ChooseCommand => None,
        ClickStep::ChooseTarget { slot } => Some(AnchorId::SkillSlot(slot)),
    };
    for (i, a) in actions.iter().enumerate() {
        let Some(cmd) = command_anchor(a) else {
            continue;
        };
        let v = score(a);
        let ci = a.ci95;
        match (selected, target_anchor(a)) {
            // Step B: targets of the selected skill.
            (Some(sel), Some(t)) if sel == cmd => push(t, v, i, ci),
            // Step B, untargeted selected skill: clicking it again (or the
            // hero) confirms; keep the slot labeled.
            (Some(sel), None) if sel == cmd => push(cmd, v, i, ci),
            // Step A, or another command in step B (switch).
            _ => push(cmd, v, i, ci),
        }
    }
    cands.sort_by_key(|c| c.2);
    cands.truncate(max_badges);
    let mut out: Vec<Highlight> = cands
        .iter()
        .enumerate()
        .map(|(i, &(anchor, v, _, ci95))| Highlight {
            anchor,
            rank: u8::try_from(i + 1).unwrap_or(u8::MAX),
            prob: Some(v),
            ci95,
            badge: true,
        })
        .collect();
    if let Some(sel) = selected
        && !out.iter().any(|h| h.anchor == sel)
    {
        // The selected slot is outlined (no badge) so the player sees
        // which skill the targets belong to.
        let rank = if actions.first().and_then(command_anchor) == Some(sel) {
            1
        } else {
            u8::try_from(max_badges + 1).unwrap_or(u8::MAX)
        };
        out.push(Highlight {
            anchor: sel,
            rank,
            prob: None,
            ci95: None,
            badge: false,
        });
    }
    out
}

fn anchor_text(a: AnchorId) -> String {
    match a {
        AnchorId::SkillSlot(n) => format!("skill {n}"),
        AnchorId::EnemyRank(n) => format!("enemy {n}"),
        AnchorId::HeroRank(n) => format!("hero {n}"),
        AnchorId::MoveButton => "move".into(),
        AnchorId::PassButton => "pass".into(),
        AnchorId::RetreatButton => "retreat".into(),
        other => format!("{other:?}"),
    }
}

/// The plan for the best action: both clicks named up front.
pub fn plan(actions: &[HudAction]) -> Option<Message> {
    let a = actions.first()?;
    let cmd = command_anchor(a)?;
    Some(match target_anchor(a) {
        Some(t) => Message::new("live-plan-two")
            .arg("first", anchor_text(cmd))
            .arg("second", anchor_text(t)),
        None => Message::new("live-plan-one").arg("first", anchor_text(cmd)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use dd_ui::Message;

    fn row(p: f32, anchors: &[AnchorId]) -> HudAction {
        HudAction {
            label: Message::new("action-pass"),
            prob: Some(p),
            reason: None,
            highlights: anchors.to_vec(),
            ci95: None,
        }
    }

    fn sample() -> Vec<HudAction> {
        use AnchorId::*;
        vec![
            row(0.40, &[SkillSlot(2), EnemyRank(2)]),
            row(0.25, &[SkillSlot(1), EnemyRank(1)]),
            row(0.15, &[SkillSlot(2), EnemyRank(1)]),
            row(0.10, &[SkillSlot(3)]),
            row(0.05, &[MoveButton, HeroRank(2)]),
            row(0.05, &[PassButton]),
        ]
    }

    #[test]
    fn step_a_labels_commands_with_their_best_score() {
        let b = badges(&sample(), ClickStep::ChooseCommand, 3);
        let got: Vec<_> = b.iter().map(|h| (h.anchor, h.rank, h.prob)).collect();
        assert_eq!(
            got,
            [
                (AnchorId::SkillSlot(2), 1, Some(0.40)),
                (AnchorId::SkillSlot(1), 2, Some(0.25)),
                (AnchorId::SkillSlot(3), 3, Some(0.10)),
            ]
        );
        assert!(b.iter().all(|h| h.badge));
    }

    #[test]
    fn step_b_labels_targets_of_the_selected_skill_and_switches() {
        let b = badges(&sample(), ClickStep::ChooseTarget { slot: 2 }, 3);
        let got: Vec<_> = b.iter().map(|h| (h.anchor, h.rank, h.badge)).collect();
        assert_eq!(
            got,
            [
                (AnchorId::EnemyRank(2), 1, true),
                (AnchorId::SkillSlot(1), 2, true),
                (AnchorId::EnemyRank(1), 3, true),
                (AnchorId::SkillSlot(2), 1, false),
            ]
        );
    }

    #[test]
    fn the_best_is_always_badged_even_when_the_wrong_skill_is_selected() {
        // Slot 1 selected, but the best action uses slot 2: slot 2 (switch)
        // is gold.
        let b = badges(&sample(), ClickStep::ChooseTarget { slot: 1 }, 3);
        assert_eq!(b[0].anchor, AnchorId::SkillSlot(2));
        assert_eq!(b[0].rank, 1);
        assert!(b.iter().filter(|h| h.badge).count() <= 3);
        assert!(
            b.iter()
                .any(|h| h.anchor == AnchorId::EnemyRank(1) && h.badge)
        );
        // With a budget of one badge the best one survives.
        let one = badges(&sample(), ClickStep::ChooseTarget { slot: 1 }, 1);
        assert_eq!(one.iter().filter(|h| h.badge).count(), 1);
        assert_eq!(one[0].anchor, AnchorId::SkillSlot(2));
    }

    #[test]
    fn plan_names_both_clicks() {
        let p = plan(&sample()).unwrap();
        assert_eq!(p.key, "live-plan-two");
        assert_eq!(
            p.args,
            vec![
                ("first", "skill 2".to_owned()),
                ("second", "enemy 2".to_owned())
            ]
        );
        let p = plan(&[row(1.0, &[AnchorId::PassButton])]).unwrap();
        assert_eq!(p.key, "live-plan-one");
    }
}
