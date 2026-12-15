//! The HUD as a click-flow state machine (user requirement 2026-12-11,
//! design `docs/design/dd-hud.md` 5.2, numbers per D-068 and
//! `docs/design/hud-scoring.md` 4 step 7). A combat action is one or two
//! clicks: (A) choose the skill slot (or move / pass / retreat), then (B)
//! choose the target. Badges always label what can be clicked *at this
//! step*, with the probability that this click leads to the best press:
//!
//! * Step A (no skill selected): actions that share one clickable are
//!   mutually exclusive, so a command's value is the **sum** of its actions'
//!   probabilities (every skill slot, and move, pass, retreat as
//!   themselves). The whole percents are the sums of the rows' whole
//!   percents, so a badge equals the sum of the rows it stands for.
//! * Step B (skill `k` selected on screen): the probabilities of the actions
//!   that use skill `k` are **renormalized** to sum to 100 within the step,
//!   one badge per valid target; the other usable commands (switch options)
//!   keep their step-A sums, and the HUD box says so.
//!
//! The input is every legal action of the decision, not only the rows the
//! panel shows. At most three badges per step, ordered by the number they
//! show (gold = the largest), and the first click of the best action is
//! always among them. The plan for the best action names both clicks up
//! front.

use dd_ui::model::{Highlight, HudAction};
use dd_ui::{AnchorId, Message};

use crate::scoring::largest_remainder;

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
                | AnchorId::InventorySlot(_)
        )
    })
}

/// The second click of an action (its target), if it has one.
fn target_anchor(a: &HudAction) -> Option<AnchorId> {
    (a.highlights.len() >= 2).then(|| a.highlights[a.highlights.len() - 1])
}

/// One clickable with the number it will show.
#[derive(Debug, Clone, Copy)]
struct Cand {
    anchor: AnchorId,
    prob: Option<f32>,
    pct: Option<u8>,
    /// Index of its best (first) row: the tie-break and the order when no
    /// numbers exist.
    row: usize,
}

/// Sum of the probabilities and whole percents of the rows in `rows`
/// (`None` when any of them has no number).
fn sum_rows(actions: &[HudAction], rows: &[usize]) -> (Option<f32>, Option<u8>) {
    let mut prob = Some(0.0f32);
    let mut pct = Some(0u32);
    for &i in rows {
        prob = prob.zip(actions[i].prob).map(|(a, b)| a + b);
        pct = pct.zip(actions[i].pct.map(u32::from)).map(|(a, b)| a + b);
    }
    (
        prob.map(|p| p.clamp(0.0, 1.0)),
        pct.map(|p| u8::try_from(p.min(100)).unwrap_or(100)),
    )
}

/// Badges for `step` from every legal action (best first). Returns at most
/// `max_badges` badge highlights plus an outline on the selected slot.
pub fn badges(actions: &[HudAction], step: ClickStep, max_badges: usize) -> Vec<Highlight> {
    let selected = match step {
        ClickStep::ChooseCommand => None,
        ClickStep::ChooseTarget { slot } => Some(AnchorId::SkillSlot(slot)),
    };
    // Rows grouped by the clickable they share, in first-row order.
    let mut groups: Vec<(AnchorId, Vec<usize>)> = Vec::new();
    let mut target_rows: Vec<usize> = Vec::new();
    for (i, a) in actions.iter().enumerate() {
        let Some(cmd) = command_anchor(a) else {
            continue;
        };
        if selected == Some(cmd) {
            target_rows.push(i);
        }
        match groups.iter_mut().find(|g| g.0 == cmd) {
            Some(g) => g.1.push(i),
            None => groups.push((cmd, vec![i])),
        }
    }

    let mut cands: Vec<Cand> = Vec::new();
    if let Some(sel) = selected {
        // Step B: targets of the selected skill, renormalized to 100 over
        // the rows that have a number (an excluded action stays n/a).
        let numbered: Vec<usize> = (0..target_rows.len())
            .filter(|&n| actions[target_rows[n]].prob.is_some())
            .collect();
        let total: f32 = numbered
            .iter()
            .filter_map(|&n| actions[target_rows[n]].prob)
            .sum();
        let mut normalized: Vec<Option<f64>> = vec![None; target_rows.len()];
        let mut pcts: Vec<Option<u8>> = vec![None; target_rows.len()];
        if total > 0.0 {
            let shares: Vec<f64> = numbered
                .iter()
                .filter_map(|&n| actions[target_rows[n]].prob)
                .map(|p| f64::from(p) / f64::from(total))
                .collect();
            let whole = largest_remainder(&shares);
            for (k, &n) in numbered.iter().enumerate() {
                normalized[n] = Some(shares[k]);
                pcts[n] = whole
                    .as_ref()
                    .map(|v| u8::try_from(v[k].min(100)).unwrap_or(100));
            }
        }
        for (n, &i) in target_rows.iter().enumerate() {
            let anchor = target_anchor(&actions[i]).unwrap_or(sel);
            if cands.iter().any(|c| c.anchor == anchor) {
                continue;
            }
            cands.push(Cand {
                anchor,
                prob: normalized[n].map(|v| v as f32),
                pct: pcts[n],
                row: i,
            });
        }
        // Switch options: every other command, with its step-A sum.
        for (cmd, rows) in groups.iter().filter(|g| g.0 != sel) {
            let (prob, pct) = sum_rows(actions, rows);
            cands.push(Cand {
                anchor: *cmd,
                prob,
                pct,
                row: rows[0],
            });
        }
    } else {
        for (cmd, rows) in &groups {
            let (prob, pct) = sum_rows(actions, rows);
            cands.push(Cand {
                anchor: *cmd,
                prob,
                pct,
                row: rows[0],
            });
        }
    }
    // The first click of the best action: its target when the selected skill
    // is its own, else its command (a switch). Always badged.
    let must = actions.first().and_then(|best| {
        let cmd = command_anchor(best)?;
        Some(match (selected, target_anchor(best)) {
            (Some(sel), Some(t)) if sel == cmd => t,
            _ => cmd,
        })
    });
    // Order by the number shown (largest first); no numbers: row order.
    cands.sort_by(|a, b| {
        let key = |c: &Cand| c.pct.map_or(-1.0, f64::from) + c.prob.map_or(0.0, f64::from) * 1e-3;
        key(b).total_cmp(&key(a)).then(a.row.cmp(&b.row))
    });
    if let Some(m) = must
        && let Some(pos) = cands.iter().position(|c| c.anchor == m)
        && pos >= max_badges
        && max_badges > 0
    {
        let c = cands.remove(pos);
        cands.insert(max_badges - 1, c);
    }
    cands.truncate(max_badges);
    let mut out: Vec<Highlight> = cands
        .iter()
        .enumerate()
        .map(|(i, c)| Highlight {
            anchor: c.anchor,
            rank: u8::try_from(i + 1).unwrap_or(u8::MAX),
            prob: c.prob,
            pct: c.pct,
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
            pct: None,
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
        AnchorId::InventorySlot(n) => format!("item slot {n}"),
        other => format!("{other:?}"),
    }
}

/// The plan for the best action: both clicks named up front.
pub fn plan(actions: &[HudAction]) -> Option<Message> {
    let a = actions.first()?;
    let cmd = command_anchor(a)?;
    // The percent is secondary text: P(this exact action is the best press).
    Some(match (target_anchor(a), a.pct) {
        (Some(t), Some(p)) => Message::new("live-plan-two-pct")
            .arg("first", anchor_text(cmd))
            .arg("second", anchor_text(t))
            .arg("pct", p),
        (Some(t), None) => Message::new("live-plan-two")
            .arg("first", anchor_text(cmd))
            .arg("second", anchor_text(t)),
        (None, Some(p)) => Message::new("live-plan-one-pct")
            .arg("first", anchor_text(cmd))
            .arg("pct", p),
        (None, None) => Message::new("live-plan-one").arg("first", anchor_text(cmd)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use dd_ui::Message;

    fn row(p: f32, pct: u8, anchors: &[AnchorId]) -> HudAction {
        HudAction {
            label: Message::new("action-pass"),
            prob: Some(p),
            reason: None,
            highlights: anchors.to_vec(),
            pct: Some(pct),
            confirm: false,
        }
    }

    /// Probabilities sum to 1 and the whole percents to 100.
    fn sample() -> Vec<HudAction> {
        use AnchorId::*;
        vec![
            row(0.40, 40, &[SkillSlot(2), EnemyRank(2)]),
            row(0.25, 25, &[SkillSlot(1), EnemyRank(1)]),
            row(0.15, 15, &[SkillSlot(2), EnemyRank(1)]),
            row(0.10, 10, &[SkillSlot(3)]),
            row(0.05, 5, &[MoveButton, HeroRank(2)]),
            row(0.05, 5, &[PassButton]),
        ]
    }

    /// An item use is one click on its inventory slot (D-071): it is a
    /// command like pass, with its own percent in step A, and the percents
    /// of all commands still sum to 100.
    #[test]
    fn item_use_is_a_command_with_its_own_percent() {
        use AnchorId::*;
        let rows = vec![
            row(0.50, 50, &[SkillSlot(1), EnemyRank(1)]),
            row(0.30, 30, &[InventorySlot(1)]),
            row(0.15, 15, &[InventorySlot(6)]),
            row(0.05, 5, &[PassButton]),
        ];
        let b = badges(&rows, ClickStep::ChooseCommand, 16);
        let got: Vec<_> = b.iter().map(|h| (h.anchor, h.pct)).collect();
        assert_eq!(
            got,
            [
                (SkillSlot(1), Some(50)),
                (InventorySlot(1), Some(30)),
                (InventorySlot(6), Some(15)),
                (PassButton, Some(5)),
            ]
        );
        assert_eq!(
            b.iter().filter_map(|h| h.pct).map(u32::from).sum::<u32>(),
            100
        );
        // With a skill selected the item stays a switch option with its
        // step-A number, and the targets still sum to 100.
        let b = badges(&rows, ClickStep::ChooseTarget { slot: 1 }, 16);
        let item = b.iter().find(|h| h.anchor == InventorySlot(1)).unwrap();
        assert_eq!(item.pct, Some(30));
        // The plan names one click for an item action.
        let best_item = vec![rows[1].clone()];
        assert!(plan(&best_item).is_some());
        assert_eq!(anchor_text(InventorySlot(6)), "item slot 6");
    }

    #[test]
    fn step_a_badge_is_the_sum_of_the_actions_it_stands_for() {
        let b = badges(&sample(), ClickStep::ChooseCommand, 3);
        let got: Vec<_> = b.iter().map(|h| (h.anchor, h.rank, h.pct)).collect();
        assert_eq!(
            got,
            [
                (AnchorId::SkillSlot(2), 1, Some(55)),
                (AnchorId::SkillSlot(1), 2, Some(25)),
                (AnchorId::SkillSlot(3), 3, Some(10)),
            ]
        );
        assert!(b.iter().all(|h| h.badge && h.prob.is_some()));
        let p2 = b[0].prob.unwrap();
        assert!((p2 - 0.55).abs() < 1e-6, "{p2}");
        // All badges of step A (every command) sum to 100.
        let all = badges(&sample(), ClickStep::ChooseCommand, 16);
        let total: u32 = all.iter().filter_map(|h| h.pct).map(u32::from).sum();
        assert_eq!(total, 100);
    }

    #[test]
    fn step_b_renormalizes_the_selected_skill_to_100_and_keeps_switch_sums() {
        let b = badges(&sample(), ClickStep::ChooseTarget { slot: 2 }, 3);
        let got: Vec<_> = b
            .iter()
            .map(|h| (h.anchor, h.rank, h.badge, h.pct))
            .collect();
        assert_eq!(
            got,
            [
                // 0.40 / 0.55 = 72.7 %, 0.15 / 0.55 = 27.3 %.
                (AnchorId::EnemyRank(2), 1, true, Some(73)),
                (AnchorId::EnemyRank(1), 2, true, Some(27)),
                // Switch option: its step-A sum.
                (AnchorId::SkillSlot(1), 3, true, Some(25)),
                (AnchorId::SkillSlot(2), 1, false, None),
            ]
        );
        let targets: u32 = b
            .iter()
            .filter(|h| matches!(h.anchor, AnchorId::EnemyRank(_)))
            .filter_map(|h| h.pct)
            .map(u32::from)
            .sum();
        assert_eq!(targets, 100);
    }

    #[test]
    fn an_untargeted_selected_skill_is_100_in_its_step() {
        let b = badges(&sample(), ClickStep::ChooseTarget { slot: 3 }, 3);
        let slot3 = b
            .iter()
            .find(|h| h.anchor == AnchorId::SkillSlot(3))
            .unwrap();
        assert!(slot3.badge);
        assert_eq!(slot3.pct, Some(100));
    }

    #[test]
    fn the_first_click_of_the_best_action_is_always_badged() {
        // Slot 1 selected, but the best action uses slot 2: slot 2 (switch)
        // is still badged (with its sum), with a budget of 3 or of 1.
        let b = badges(&sample(), ClickStep::ChooseTarget { slot: 1 }, 3);
        assert!(
            b.iter()
                .any(|h| h.anchor == AnchorId::SkillSlot(2) && h.badge)
        );
        assert!(b.iter().filter(|h| h.badge).count() <= 3);
        let one = badges(&sample(), ClickStep::ChooseTarget { slot: 1 }, 1);
        assert_eq!(one.iter().filter(|h| h.badge).count(), 1);
        assert_eq!(one[0].anchor, AnchorId::SkillSlot(2));
        // Step A: skill 1 has the larger sum, the best single action is on
        // skill 2; with a budget of 1 the pending click is kept.
        use AnchorId::*;
        let rows = vec![
            row(0.30, 30, &[SkillSlot(2), EnemyRank(1)]),
            row(0.25, 25, &[SkillSlot(1), EnemyRank(1)]),
            row(0.25, 25, &[SkillSlot(1), EnemyRank(2)]),
            row(0.20, 20, &[PassButton]),
        ];
        let two = badges(&rows, ClickStep::ChooseCommand, 2);
        assert_eq!(two[0].anchor, SkillSlot(1));
        assert_eq!(two[0].pct, Some(50));
        assert!(two.iter().any(|h| h.anchor == SkillSlot(2)));
        let one = badges(&rows, ClickStep::ChooseCommand, 1);
        assert_eq!(one[0].anchor, SkillSlot(2), "the pending click is kept");
    }

    /// Without numbers (an invalid estimate) no badge carries one.
    #[test]
    fn rows_without_numbers_give_badges_without_numbers() {
        let mut rows = sample();
        for r in &mut rows {
            r.prob = None;
            r.pct = None;
        }
        for step in [
            ClickStep::ChooseCommand,
            ClickStep::ChooseTarget { slot: 2 },
        ] {
            let b = badges(&rows, step, 3);
            assert!(b.iter().all(|h| h.pct.is_none() && h.prob.is_none()));
            assert_eq!(b.iter().filter(|h| h.badge).count(), 3);
        }
    }

    #[test]
    fn plan_names_both_clicks_with_the_percent_as_secondary_text() {
        let p = plan(&sample()).unwrap();
        assert_eq!(p.key, "live-plan-two-pct");
        assert_eq!(
            p.args,
            vec![
                ("first", "skill 2".to_owned()),
                ("second", "enemy 2".to_owned()),
                ("pct", "40".to_owned())
            ]
        );
        let p = plan(&[row(1.0, 100, &[AnchorId::PassButton])]).unwrap();
        assert_eq!(p.key, "live-plan-one-pct");
        let mut r = row(1.0, 100, &[AnchorId::PassButton]);
        r.pct = None;
        assert_eq!(plan(&[r]).unwrap().key, "live-plan-one");
    }

    /// An excluded (n/a) action leaves the others numbered: its step-A
    /// group has no number, step B renormalizes over the numbered targets.
    #[test]
    fn an_excluded_action_only_blanks_itself() {
        use AnchorId::*;
        let mut rows = sample();
        // skill 1 / enemy 1 (25%) is excluded; the rest sum to 75.
        rows[1].prob = None;
        rows[1].pct = None;
        let a = badges(&rows, ClickStep::ChooseCommand, 6);
        let by = |h: &[Highlight], x| h.iter().find(|h| h.anchor == x && h.badge).cloned();
        assert!(by(&a, SkillSlot(1)).unwrap().pct.is_none());
        assert_eq!(by(&a, SkillSlot(2)).unwrap().pct, Some(55));
        let b = badges(&rows, ClickStep::ChooseTarget { slot: 2 }, 6);
        let (e2, e1) = (by(&b, EnemyRank(2)).unwrap(), by(&b, EnemyRank(1)).unwrap());
        assert_eq!(e2.pct.unwrap() + e1.pct.unwrap(), 100);
        let b1 = badges(&rows, ClickStep::ChooseTarget { slot: 1 }, 6);
        assert!(by(&b1, EnemyRank(1)).unwrap().pct.is_none());
    }
}
