# Security review: dd-act (PR #76), 2026-12-14

Reviewer: independent `security-reviewer`. Verdict: **NO-GO** (not a veto). The crate is inert today (nothing wires it in), so nothing is exposed yet. Approval for the SendInput exemption and the reversible-action widening is recorded as D-083 but is not applied until the blockers below are fixed and the PR is re-reviewed.

## Blockers
| ID | Severity | Finding |
|---|---|---|
| B1 | High | Backend seal is broken: `SendInputBackend`, the sink and `execute` are public, so any caller can bypass the gate. |
| B2 | High | A plan step index is reused after a rebuild, so selection can be skipped straight to the COMMIT click. |
| B3 | Med-High | Registry targets have no sub-screen check; the embark pixel (640,672) is clickable through `navigate` / `dialog_choice` `next`. |
| B4 | Med-High | The first step runs even though a later step is unreachable (steps are not all resolved before starting). |
| B5 | Medium | Effect labels for consuming clicks are wrong; the "Commit last" rule is not enforced. |
| B6 | Medium | CI meaning change (SendInput exemption) had no recorded approval. Now recorded by D-083 (2026-12-14). |

## Advisory
- A1: typed `GateError`.
- A2: `perform` is untested (mutation M7c survived).
- A3: idle rule floor of 30 s conflicts with F9, and the 10 s permit TTL blocks single-step.
- A4: `StartConsent` must be single-use (consume), matching PR #75.
- A5: id check / fixed layout.
- A6: `GetCursorPos` readback.
- A7: slot taken from `TestSlotGuard`.
- A8: `docs/design.md` section 7 lacks four devices: result check, spending caps, save backup, input log.
- A9: CODEOWNERS.
- A10: ctx and live probe must agree.

## Mutation table
Only M7c is recorded here: it survived (untested `perform`, see A2). The full table was not included in the summary relayed to the docs team; add it from the reviewer's report when available.

## Recommendations (P-1..P-7)
| ID | Recommendation |
|---|---|
| P-1 | Approve a narrower action list after B1-B5. |
| P-2 | Approve after the seal and the new guards. |
| P-3 | Reject as built. |
| P-4 | No. |
| P-5 | Required before wiring: a listen-only `WH_MOUSE_LL` hook. |
| P-6 | No, until plans are frozen. |
| P-7 | No. |

(The relayed summary gives only these verdicts; the subject of each P-item is not named in it. Fill in from the full review.)

## PC measurement order (safest first)
1. M-ACT-0a (passive)
2. M-ACT-6 / M-ACT-11 (hover only)
3. M-ACT-8
4. M-ACT-5
5. M-ACT-12
6. M-ACT-9 / M-ACT-10
7. M-ACT-1 / M-ACT-2
8. M-ACT-3 / M-ACT-4
9. M-ACT-7
10. M-ACT-0b / M-ACT-0c (injected input, last)

Related: D-083 (`docs/decision-log.md`), `docs/design.md` section 7, `docs/harness-changelog.md` (2026-12-14).
