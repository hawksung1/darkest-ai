//! `HudModel`: pure data the HUD shows, built from Brain output that has
//! already passed `dd_core::enforce_legal` (CLAUDE.md rule 2). No geometry,
//! no strings: labels are catalog [`Message`]s, unknown values are `None`
//! (rule 3) and render as "n/a".

use dd_core::{Action, ParamValue, RankedAction};

use crate::anchors::AnchorId;
use crate::control::AssistMode;
use crate::i18n::Message;

/// The scope of a headline clear probability (`docs/design/hud-scoring.md`
/// 2 and 7). There is deliberately no per-fight scope: the fight win
/// estimate is a diagnostic in the advice log and never a headline (D-068).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Expedition,
    Campaign,
}

impl Scope {
    pub fn message_key(self) -> &'static str {
        match self {
            Scope::Expedition => "headline-expedition",
            Scope::Campaign => "headline-campaign",
        }
    }
}

/// Which headline readouts the panel shows (setting `headline_scopes`,
/// design 8). A hidden scope is not drawn and takes no space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HeadlineScopes {
    #[default]
    Both,
    Expedition,
    Campaign,
}

impl HeadlineScopes {
    /// Parses `both` / `expedition` / `campaign` (case-insensitive,
    /// trimmed). Anything else is `None`.
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "both" => Some(HeadlineScopes::Both),
            "expedition" => Some(HeadlineScopes::Expedition),
            "campaign" => Some(HeadlineScopes::Campaign),
            _ => None,
        }
    }

    /// [`HeadlineScopes::parse`], an unknown value falling back to `both`
    /// (layout sanitization, design 8).
    pub fn parse_or_default(text: &str) -> Self {
        Self::parse(text).unwrap_or_default()
    }

    pub fn shows(self, scope: Scope) -> bool {
        matches!(
            (self, scope),
            (HeadlineScopes::Both, _)
                | (HeadlineScopes::Expedition, Scope::Expedition)
                | (HeadlineScopes::Campaign, Scope::Campaign)
        )
    }
}

/// Where a probability came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EstimateSource {
    /// A trained value head for this scope.
    ValueHead,
    /// Monte Carlo rollouts in the simulator: `valid` finished rollouts
    /// (victory, defeat or retreat) out of `n` run, with every hero turn
    /// played by `policy` (a Brain's internal name). `n - valid` rollouts
    /// stalled (round cap) or failed and are not counted as losses.
    SimRollout {
        n: u32,
        valid: u32,
        policy: &'static str,
    },
    /// Made-up numbers for demos and golden images.
    Sample,
    /// The simulation this scope needs does not exist yet, so the readout is
    /// "n/a" (design 6): no stand-in number may be shown under the label.
    NotSimulated(Scope),
}

impl EstimateSource {
    pub fn message(self) -> Message {
        match self {
            EstimateSource::ValueHead => "source-value-head".into(),
            EstimateSource::SimRollout { n, valid, policy } if valid == n => {
                Message::new("source-sim-rollout")
                    .arg("n", n)
                    .arg("policy", policy)
            }
            EstimateSource::SimRollout { n, valid, policy } => {
                Message::new("source-sim-rollout-invalid")
                    .arg("n", n)
                    .arg("invalid", n.saturating_sub(valid))
                    .arg("policy", policy)
            }
            EstimateSource::Sample => "source-sample".into(),
            EstimateSource::NotSimulated(Scope::Expedition) => "headline-na-expedition".into(),
            EstimateSource::NotSimulated(Scope::Campaign) => "headline-na-campaign".into(),
        }
    }
}

/// One win-probability readout.
#[derive(Debug, Clone, PartialEq)]
pub struct WinEstimate {
    pub scope: Scope,
    /// Probability in 0..=1, `None` when there is no estimate. Layout shows
    /// non-finite or out-of-range values as "n/a" (never as a number).
    pub p: Option<f32>,
    /// 95 % interval `(low, high)` of `p` when it comes from a finite
    /// sample (simulator rollouts); shown next to the source and used to
    /// avoid printing a bare "0%" / "100%".
    pub ci95: Option<(f32, f32)>,
    /// `true` only after the check against real-game outcomes (design 11.2).
    /// Everything is uncalibrated today.
    pub calibrated: bool,
    pub source: Option<EstimateSource>,
}

/// What the action scores mean (design 11.1). Only a policy network's
/// masked softmax is a "policy %"; the rule Brain's softmax over hand-set
/// heuristic scores is not a probability of anything and is labeled
/// "rule score".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScoreKind {
    /// Scores are policy probabilities after the legality mask (model Brain).
    Probability,
    /// Heuristic scores normalized to 0..=1 (rule Brain); shown as a plain
    /// number under "rule score", never as a percentage.
    RuleScore,
    /// Scores only order the actions; no numbers are shown.
    RankOnly,
    /// Each score is the probability that this action is the best one to
    /// press now (paired simulator rollouts, bootstrap, ties split; all
    /// legal actions of the decision sum to 100 %, D-068). The integer
    /// shown is `pct`, never recomputed from `prob`.
    BestPress,
}

/// What the status-line number is (design 11.1: "value" means a value
/// head's expected return).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueKind {
    /// A trained value head's expected return (reward units).
    ValueHead,
    /// A hand-made heuristic (e.g. the rule Brain's HP balance); labeled
    /// "heuristic", never "value".
    Heuristic,
}

/// One row of the ranked-action box.
#[derive(Debug, Clone, PartialEq)]
pub struct HudAction {
    pub label: Message,
    /// Score in 0..=1: a policy probability or a normalized rule score, per
    /// [`HudModel::score_kind`] (`None` for rank-only Brains).
    pub prob: Option<f32>,
    /// Why (catalog key derived from the Brain's reason).
    pub reason: Option<Message>,
    /// Screen elements to highlight for this action (skill button, target).
    /// Filled by the caller, which knows the game state; empty = none.
    pub highlights: Vec<AnchorId>,
    /// The whole percent shown for [`ScoreKind::BestPress`] (largest
    /// remainder over the decision, so the integers sum to 100 with the
    /// "other" line). `Some(0)` with a nonzero `prob` shows "<1%".
    pub pct: Option<u8>,
    /// The click needs the player's confirmation first (irreversible or
    /// not auto-eligible): shown as a marker on the row when
    /// [`HudModel::row_detail`] is on.
    pub confirm: bool,
}

/// Everything the HUD shows.
#[derive(Debug, Clone, PartialEq)]
pub struct HudModel {
    pub mode: AssistMode,
    pub win: Vec<WinEstimate>,
    pub score_kind: ScoreKind,
    /// Best first.
    pub actions: Vec<HudAction>,
    /// Value estimate (reward units, scope = fight for now); its meaning
    /// is `value_kind`.
    pub value: Option<f32>,
    pub value_kind: ValueKind,
    /// Inference latency of the last decision.
    pub latency_ms: Option<f32>,
    /// Extra status lines (save-only advice, demo markers, last safety stop).
    pub notes: Vec<Message>,
    /// Explicit badges for the current click step (design 5.2), drawn
    /// instead of [`HudModel::highlights`] when set. `prob` is the badge
    /// value, `rank` its order (1 = best, gold).
    pub badges: Option<Vec<Highlight>>,
    /// Whole percent of every legal action that is not among `actions`
    /// ([`ScoreKind::BestPress`]), shown as the "other" line so the visible
    /// column never loses mass. `None`/`Some(0)`: no line.
    pub other_pct: Option<u8>,
    /// Draw a second small line under every row with its short reason and,
    /// where the row needs it, the confirm marker. Off for the combat
    /// panel (its rows are unchanged); on for the screens whose box is the
    /// only place the choice is explained (dungeon walk, popup, not
    /// recognised).
    pub row_detail: bool,
    /// Why there is no ranked row (missing input, screen not recognised):
    /// shown in place of the generic "no legal actions" line, with "n/a" as
    /// the number, so an empty box always names its reason.
    pub na_reason: Option<Message>,
}

/// A highlight to draw: an anchor and the rank of the action it belongs to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Highlight {
    pub anchor: AnchorId,
    /// 1 = best action.
    pub rank: u8,
    pub prob: Option<f32>,
    /// Whole percent shown on the badge ([`ScoreKind::BestPress`]).
    pub pct: Option<u8>,
    /// Draw the "rank · score" badge here. Each highlighted action gets
    /// exactly one badge, on the last thing the player clicks for it (the
    /// target, the move rank, the pass button); its other anchors (the
    /// skill slot) get only the outline in the rank's color.
    pub badge: bool,
}

fn clean_prob(p: f32) -> Option<f32> {
    p.is_finite().then(|| p.clamp(0.0, 1.0))
}

fn int_param(a: &Action, k: &str) -> Option<i64> {
    match a.params.get(k) {
        Some(ParamValue::Int(v)) => Some(*v),
        _ => None,
    }
}

fn str_param<'a>(a: &'a Action, k: &str) -> Option<&'a str> {
    match a.params.get(k) {
        Some(ParamValue::Str(v)) => Some(v.as_str()),
        _ => None,
    }
}

/// The display label of an action. Skills are shown by their internal game
/// ID (CLAUDE.md: never by displayed text); a localized name table from the
/// game's string files comes later. Optional param `side` (`"enemy"` /
/// `"ally"`) makes the target explicit.
pub fn action_label(a: &Action) -> Message {
    match a.kind.as_str() {
        "skill" => {
            let id = str_param(a, "id").filter(|s| !s.is_empty()).unwrap_or("?");
            match int_param(a, "target") {
                Some(rank) if rank > 0 => {
                    let key = match str_param(a, "side") {
                        Some("enemy") => "action-skill-enemy",
                        Some("ally") => "action-skill-ally",
                        _ => "action-skill-target",
                    };
                    Message::new(key).arg("skill", id).arg("rank", rank)
                }
                _ => Message::new("action-skill").arg("skill", id),
            }
        }
        "move" => match int_param(a, "target") {
            Some(rank) => Message::new("action-move").arg("rank", rank),
            None => Message::new("action-other").arg("kind", "move"),
        },
        "pass" => "action-pass".into(),
        "retreat" => "action-retreat".into(),
        "use_item" => {
            let id = str_param(a, "id").filter(|s| !s.is_empty()).unwrap_or("?");
            match int_param(a, "slot") {
                Some(slot) => match int_param(a, "target") {
                    // An item used on a chosen hero (D-077): a second click.
                    Some(rank) => Message::new("action-use-item-on")
                        .arg("item", id)
                        .arg("slot", slot + 1)
                        .arg("rank", rank),
                    None => Message::new("action-use-item")
                        .arg("item", id)
                        .arg("slot", slot + 1),
                },
                None => Message::new("action-other").arg("kind", "use_item"),
            }
        }
        other => Message::new("action-other").arg("kind", other.to_owned()),
    }
}

/// Maps a Brain reason (`"brain.rule"`) to a catalog key (`"brain-rule"`);
/// Fluent identifiers have no dots.
pub fn reason_message(reason: &str) -> Option<Message> {
    (!reason.is_empty()).then(|| Message::new(reason.replace('.', "-")))
}

impl HudAction {
    /// Rows for the top `top_n` of `ranked` (already through
    /// `enforce_legal`; order kept). With [`ScoreKind::RankOnly`] no
    /// percentage is shown.
    pub fn from_ranked(ranked: &[RankedAction], kind: ScoreKind, top_n: usize) -> Vec<HudAction> {
        ranked
            .iter()
            .take(top_n)
            .map(|r| HudAction {
                label: action_label(&r.action),
                prob: match kind {
                    ScoreKind::Probability | ScoreKind::RuleScore | ScoreKind::BestPress => {
                        clean_prob(r.score)
                    }
                    ScoreKind::RankOnly => None,
                },
                reason: reason_message(&r.reason),
                highlights: Vec::new(),
                pct: None,
                confirm: false,
            })
            .collect()
    }
}

impl HudModel {
    /// Takes the mode pill from the gate (read every frame, so the HUD
    /// never shows a mode the gate is not in; review 2026-12-11 M-5). The
    /// live confirmation request is `view.pending`; drawing it is HUD work
    /// still open (`docs/design/dd-hud.md` 8).
    pub fn sync_from_gate(&mut self, view: &crate::control::GateView) {
        self.mode = view.mode;
    }

    /// The two headline readouts with no simulation behind them: "n/a",
    /// uncalibrated, source "no ... simulation yet" (design 6).
    pub fn headline_na() -> Vec<WinEstimate> {
        [Scope::Expedition, Scope::Campaign]
            .map(|scope| WinEstimate {
                scope,
                p: None,
                ci95: None,
                calibrated: false,
                source: Some(EstimateSource::NotSimulated(scope)),
            })
            .to_vec()
    }

    /// An empty model: advice mode, headline "n/a", no actions.
    pub fn empty() -> Self {
        HudModel {
            mode: AssistMode::Advice,
            win: Self::headline_na(),
            score_kind: ScoreKind::RankOnly,
            actions: Vec::new(),
            value: None,
            value_kind: ValueKind::ValueHead,
            latency_ms: None,
            notes: Vec::new(),
            badges: None,
            other_pct: None,
            row_detail: false,
            na_reason: None,
        }
    }

    /// Highlights of the best `max_ranks` actions, best first. An anchor
    /// shared by several actions (same skill, other target) is listed once,
    /// for the best of them.
    pub fn highlights(&self, max_ranks: usize) -> Vec<Highlight> {
        let mut out: Vec<Highlight> = Vec::new();
        for (i, a) in self.actions.iter().take(max_ranks).enumerate() {
            let rank = u8::try_from(i + 1).unwrap_or(u8::MAX);
            let first_new = out.len();
            for &anchor in &a.highlights {
                if out.iter().all(|h| h.anchor != anchor) {
                    out.push(Highlight {
                        anchor,
                        rank,
                        prob: a.prob,
                        pct: a.pct,
                        badge: false,
                    });
                }
            }
            // The badge goes on the last free anchor of the action (its
            // target); if a better action already owns that target, on the
            // action's remaining free anchor (its skill slot).
            if let Some(h) = out[first_new..].last_mut() {
                h.badge = true;
            }
        }
        out
    }

    /// A fixed sample for golden images and docs (made-up numbers, marked
    /// [`EstimateSource::Sample`]).
    pub fn sample() -> Self {
        let ranked = vec![
            ranked(
                Action::new("skill")
                    .with("id", "smite")
                    .with("target", 1)
                    .with("side", "enemy"),
                0.46,
            ),
            ranked(
                Action::new("skill")
                    .with("id", "stunning_blow")
                    .with("target", 2)
                    .with("side", "enemy"),
                0.27,
            ),
            ranked(Action::new("skill").with("id", "bulwark_of_faith"), 0.11),
            ranked(
                Action::new("skill")
                    .with("id", "divine_grace")
                    .with("target", 3)
                    .with("side", "ally"),
                0.08,
            ),
            ranked(Action::new("move").with("target", 2), 0.05),
            ranked(Action::new("pass"), 0.02),
            ranked(Action::new("retreat"), 0.01),
        ];
        let mut actions = HudAction::from_ranked(&ranked, ScoreKind::BestPress, 8);
        // Made-up shares that sum to exactly 100.
        for (a, pct) in actions.iter_mut().zip([46u8, 27, 11, 8, 5, 2, 1]) {
            a.pct = Some(pct);
        }
        actions[0].highlights = vec![AnchorId::SkillSlot(1), AnchorId::EnemyRank(1)];
        actions[1].highlights = vec![AnchorId::SkillSlot(2), AnchorId::EnemyRank(2)];
        HudModel {
            mode: AssistMode::Advice,
            // The headline never carries a made-up number: both scopes are
            // "n/a" until their simulations exist (design 6).
            win: Self::headline_na(),
            score_kind: ScoreKind::BestPress,
            actions,
            value: Some(0.42),
            value_kind: ValueKind::ValueHead,
            latency_ms: Some(3.4),
            notes: vec!["note-demo-anchors".into()],
            badges: None,
            other_pct: None,
            row_detail: false,
            na_reason: None,
        }
    }
}

fn ranked(a: Action, p: f32) -> RankedAction {
    let mut r = RankedAction::new(a, p);
    r.reason = "brain.rule".into();
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Catalog;

    #[test]
    fn labels_from_core_actions() {
        let c = Catalog::english();
        let t = |a: Action| c.tr(&action_label(&a));
        assert_eq!(
            t(Action::new("skill").with("id", "smite").with("target", 2)),
            "smite → rank 2"
        );
        assert_eq!(
            t(Action::new("skill")
                .with("id", "smite")
                .with("target", 1)
                .with("side", "enemy")),
            "smite → enemy 1"
        );
        assert_eq!(
            t(Action::new("skill").with("id", "bulwark").with("target", 0)),
            "bulwark"
        );
        assert_eq!(t(Action::new("move").with("target", 3)), "Move to rank 3");
        assert_eq!(t(Action::new("pass")), "Pass turn");
        assert_eq!(t(Action::new("camp_skill")), "camp_skill");
    }

    #[test]
    fn rows_keep_order_and_sanitize_probabilities() {
        let r = vec![
            RankedAction::new(Action::new("pass"), f32::NAN),
            RankedAction::new(Action::new("retreat"), 1.7),
        ];
        let rows = HudAction::from_ranked(&r, ScoreKind::Probability, 8);
        assert_eq!(rows[0].prob, None);
        assert_eq!(rows[1].prob, Some(1.0));
        let rows = HudAction::from_ranked(&r, ScoreKind::RankOnly, 1);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].prob, None);
    }

    #[test]
    fn every_key_the_model_uses_exists_in_english() {
        let c = Catalog::english();
        let m = HudModel::sample();
        for a in &m.actions {
            assert!(c.has(&a.label.key), "{}", a.label.key);
            assert!(c.has(&a.reason.as_ref().expect("reason").key));
        }
        for w in &m.win {
            assert!(c.has(w.scope.message_key()));
            if let Some(s) = w.source {
                assert!(c.has(&s.message().key));
            }
        }
        for mode in [
            AssistMode::Advice,
            AssistMode::SingleStep,
            AssistMode::Auto,
            AssistMode::Stopped,
        ] {
            assert!(c.has(&mode.message().key));
        }
        for src in [
            EstimateSource::SimRollout {
                n: 5,
                valid: 5,
                policy: "rule",
            },
            EstimateSource::SimRollout {
                n: 5,
                valid: 3,
                policy: "rule",
            },
        ] {
            assert!(c.has(&src.message().key));
        }
        assert_eq!(
            c.tr(&EstimateSource::SimRollout {
                n: 200,
                valid: 197,
                policy: "rule"
            }
            .message()),
            "3 of 200 sim rollouts invalid (stalled or failed), rule policy"
        );
    }

    #[test]
    fn highlights_follow_action_rank() {
        let h = HudModel::sample().highlights(1);
        assert_eq!(h.len(), 2);
        assert!(h.iter().all(|h| h.rank == 1));
        // One badge per action, on its target (the last anchor).
        assert_eq!(h.iter().filter(|h| h.badge).count(), 1);
        assert!(h[1].badge && !h[0].badge);
        let m3 = HudModel::sample();
        let with_anchors = m3
            .actions
            .iter()
            .take(3)
            .filter(|a| !a.highlights.is_empty())
            .count();
        let h3 = m3.highlights(3);
        assert_eq!(h3.iter().filter(|h| h.badge).count(), with_anchors);
        assert_eq!(HudModel::sample().highlights(2).len(), 4);
        let mut m = HudModel::sample();
        m.actions[1].highlights[0] = AnchorId::SkillSlot(1);
        let h = m.highlights(2);
        assert_eq!(h.len(), 3);
        assert_eq!(
            h.iter()
                .find(|h| h.anchor == AnchorId::SkillSlot(1))
                .map(|h| h.rank),
            Some(1)
        );
    }

    #[test]
    fn sample_percents_sum_to_100_and_headline_is_na() {
        let m = HudModel::sample();
        let total: u32 = m.actions.iter().filter_map(|a| a.pct).map(u32::from).sum();
        assert_eq!(total + u32::from(m.other_pct.unwrap_or(0)), 100);
        assert_eq!(m.score_kind, ScoreKind::BestPress);
        // No scope ever carries a stand-in number (design 6).
        for model in [m, HudModel::empty()] {
            assert_eq!(model.win.len(), 2);
            for w in &model.win {
                assert_eq!(w.p, None);
                assert!(!w.calibrated);
                assert_eq!(w.source, Some(EstimateSource::NotSimulated(w.scope)));
            }
        }
        let c = Catalog::english();
        assert_eq!(
            c.tr(&EstimateSource::NotSimulated(Scope::Campaign).message()),
            "n/a: no campaign simulation yet"
        );
    }

    #[test]
    fn headline_scopes_parse_and_filter() {
        assert_eq!(HeadlineScopes::parse(" Both "), Some(HeadlineScopes::Both));
        assert_eq!(HeadlineScopes::parse("none"), None);
        assert_eq!(
            HeadlineScopes::parse_or_default("???"),
            HeadlineScopes::Both
        );
        assert!(
            HeadlineScopes::Both.shows(Scope::Expedition)
                && HeadlineScopes::Both.shows(Scope::Campaign)
        );
        assert!(HeadlineScopes::Expedition.shows(Scope::Expedition));
        assert!(!HeadlineScopes::Expedition.shows(Scope::Campaign));
        assert!(!HeadlineScopes::Campaign.shows(Scope::Expedition));
    }
}
