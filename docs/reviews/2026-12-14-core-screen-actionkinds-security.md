# Security review: `Screen`, planner `ActionKind`s, `dd_core::score` (PR #60, 2026-12-14)

Independent security review of PR #60 (`feature/core-screen-actionkinds` -> `develop`, reviewed head `6fca6fd`, sprint-2 item A1, decision D-079). The reviewer did not write the change. This file is a summary recorded by the implementing agent from the review result relayed by the coordinator; the reviewer's per-check detail is not reproduced here, only what was relayed.

## Verdict
**GO with fixes.** The safety floor holds: `enforce_legal` is unchanged, and no new kind is auto-eligible in any phase. The classification of `meal` as irreversible (planner.md 3.3 had it reversible) is confirmed as the safe direction.

## Mutation checks
Ten mutants were made one at a time against the change (M1 and M1b counted separately); each made at least one test fail ("caught") and each was reverted afterwards.

| ID | Mutant | Result |
|---|---|---|
| M1 | `treat` made auto-eligible in combat | caught |
| M1b | `navigate` made auto-eligible | caught |
| M2 | `meal` classed reversible | caught |
| M3 | `enforce_legal` matches on kind only (ignores params) | caught |
| M4 | bad counts become a default estimate instead of `Unavailable` | caught |
| M5 | `Observation::empty` sets `screen` to `Some(Other)` | caught |
| M6 | `is_calibrated()` returns true | caught |
| M7 | non-finite utility check removed | caught |
| M8 | `Estimate::from_counts` accepts successes greater than rollouts | caught |
| M9 | `Screen::parse` folds case or trims | caught |

## Findings and how they were handled
| ID | Finding | Handling |
|---|---|---|
| F1 (must) | The decision id D-078 collides with PR #58 (hero buffs from save). | Renumbered to D-079 in `docs/decision-log.md`, `docs/design/planner.md` section 12 and the PR title; row date set to 2026-12-14; the row cites this review instead of "to be confirmed". |
| F2 | `planner.md` 3.3 listed `meal` as not irreversible. | Table row changed to "yes (conservative: consumes food; D-079)". |
| F3 | `is_irreversible` had no stated rule, and `end_camp` forfeits unused camp points yet was classed reversible. | The rule is written into the doc comment (an action that spends gold, consumes a resource or loses something is irreversible); `end_camp` moved to irreversible; the pinned-class test and the `planner.md` row updated. The older kinds `use_item`, `camp` and `camp_skill` consume resources yet stay reversible; this inconsistency is noted in the doc comment, not changed (never auto-eligible, so the floor holds). |
| F4 (advisory) | Follow-ups, not implemented. | Listed under "Follow-ups" in `planner.md` section 12. |

## Follow-ups (advisory, not implemented)
1. `Screen` is `non_exhaustive`: the router must treat a wildcard arm and `Screen::Other` as "no action".
2. `navigate` must never tag a click that is irreversible.
3. A per-kind `Action.params` schema test comes with the router.
4. `dd-app` `scoring.rs` should delegate to `dd_core::score`.
5. The `dd-plan` `legalize` zero-weight even-split fallback should become an `Unresolved` result.

## Re-verification after the fixes
fmt, clippy and the workspace tests are re-run on the merged head before the push (see the PR).
