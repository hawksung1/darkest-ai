# Company: how this project is organized

User-approved 2026-12-12 (harness meaning change, `docs/harness-changelog.md`). The project runs like a small software company. This file is the single source for roles, handoffs, hiring, definition of done, cadence and escalation; `CLAUDE.md` keeps only a summary.

## People
- **Investor = the user.** Decides direction, accepts risks, and approves anything irreversible or touching their real data (game install, saves, PC, accounts, releases to `main`, money). Receives only milestone reports that meet `docs/demo-readiness.md`, plus escalations (below). Their decisions are recorded in `docs/decision-log.md` with date.
- **CEO = the head session.** Manages, decides, reports; never does the work itself (no coding, writing specs, reviewing or testing in its own context). Owns the roadmap and priorities, assigns work to leads, approves expensive fan-outs, merges PRs into `develop` only after CI is green and the reviews required below are recorded, and is the only one who talks to the investor (in Korean). PC-side steps (Desktop Commander, Codex, playing the game on the user's PC per D-052) are CEO-only: no agent file has PC tools, and giving one PC tools is a tool-list change that needs recorded investor approval.

## Org chart
| Department | Lead (model/effort) | Members (model/effort) | Owns |
|---|---|---|---|
| Product | `pm` (sonnet/medium) | - (may hire `researcher`) | requirements, acceptance criteria, roadmap plan text (on CEO approval), investor decisions memo |
| Design | `design-lead` (sonnet/medium) | - | HUD/overlay UX: layout, readability, mockups, user-visible copy (English source) |
| Engineering | `eng-lead` (sonnet/high) | `eng-core`, `eng-sim`, `eng-ai`, `eng-ui`, `eng-release` (sonnet/medium), `eng-platform` (sonnet/high) | all code under `crates/`, `.github/` content, build and packaging |
| QA/Test | `qa-lead` (sonnet/high) | `qa-reviewer` (opus/high), `playtest-runner` (sonnet/medium) | test plans, golden-test approvals, regression, performance/latency numbers, playtests, QA sign-off |
| Security & Safety | `security-reviewer` (opus/high), independent, reports to CEO | - | safety gate, standing rules, safety sign-off and veto |
| Research | `researcher` (sonnet/medium) | - | web/doc research with sources |
| Docs/Records | `docs-lead` (sonnet/medium) | `scribe` (haiku/low) | HANDOFF, decision log, roadmap status, `docs/roadmap-status.json`, `docs/status/`, indexes |
| Harness (CEO's office) | `harness-manager` (sonnet/medium) | - | `CLAUDE.md`, `.claude/`, this file, operating docs, harness changelog |

Engineering zones (a work item may name a narrower zone; cross-zone changes go through `eng-lead`):
| Member | Zone |
|---|---|
| `eng-core` | `crates/dd-core` (except `enforce_legal` semantics, which need security sign-off), `crates/dd-data`, `crates/dd-save`, `crates/ddsavelib`, live save reading wiring in `crates/dd-app` (security sign-off) |
| `eng-sim` | `crates/dd-sim` |
| `eng-ai` | `crates/dd-brain`, `crates/dd-train` |
| `eng-ui` | `crates/dd-ui` except `src/control/` and `src/win32/safety.rs`; HUD rendering/model wiring in `crates/dd-app` (not save access); future `dd-vision` |
| `eng-platform` | Windows APIs, hotkeys, input and safety devices: `crates/dd-ui/src/control/`, `crates/dd-ui/src/win32/safety.rs`, input/hotkey wiring in `crates/dd-app`, `crates/dd-memscan` (process memory access, read-only; security sign-off), future `dd-act` |
| `eng-release` | `.github/workflows/`, release packaging, `CHANGELOG.md`, `docs/releasing.md`, README install section |

## Handoffs (one work item)
`spec (pm) -> design (design-lead, only if user-visible) -> implement (eng-*) -> review (qa-reviewer; plus security-reviewer if safety-relevant) -> QA (qa-lead, measured evidence) -> docs (docs-lead) -> CEO merge -> release (eng-release, CEO/investor)`.
- Each step reads the previous step's file, not chat summaries. Specs live in `docs/specs/<item>.md`, UX in `docs/design/ux/<item>.md`, reviews in `docs/reviews/`, QA reports in `docs/qa/<item>.md`.
- A step that finds the input wrong sends it back to its owner; it does not silently fix another department's artifact.
- Safety-relevant = touches `enforce_legal`, ConfirmGate, emergency stop, input/Actuator, save/game file access, profile selection, process memory access (`dd-memscan`), screen capture or window following, overlay window styles, output paths that could reach the save or game folders, secrets, new dependencies with native code, Codex/PC execution paths, or play-tests that send input through PC tools.

## Hiring
- Only the CEO and leads hire, at most one level down. Leads hire only their own members (`pm` and `eng-lead` may also hire `researcher`; `qa-lead` hires `qa-reviewer` and `playtest-runner`; `docs-lead` hires `scribe`). The CEO hires leads, `security-reviewer`, `researcher`, `harness-manager`. Members never hire. No `general-purpose` hires.
- Every hire states model and effort in the call, with a one-line reason in the report (table in `CLAUDE.md`).
- Expensive fan-outs need CEO approval in advance: any opus hire, more than 3 parallel hires, re-hiring the same task a third time, and any Codex run.
- Independence: an author never reviews or QA-signs its own work; `security-reviewer` is never hired by `eng-lead`.

## Definition of done (per work item)
1. Spec with numbered, testable acceptance criteria (`pm`), approved by the CEO.
2. Code with tests that can fail; fmt, clippy and tests green locally and in CI (ubuntu + windows).
3. Independent review recorded (`qa-reviewer`); `security-reviewer` sign-off for safety-relevant or harness-meaning changes.
4. QA sign-off by `qa-lead` with measured evidence (commands, numbers, golden diffs, latency) against each acceptance criterion; anything not measurable here is listed as unverified with a user-PC procedure.
5. Docs updated (design/spec, decision log, roadmap status, `docs/roadmap-status.json`), and `docs/HANDOFF.md` updated.
6. PR into `develop` with the template filled; the CEO merges.

## Cadence (session-based)
- **Standup** at the start of each work session: `docs-lead` (or `scribe`) writes `docs/status/YYYY-MM-DD.md` from the template in `docs/status/README.md` (done / doing / blocked / decisions needed / top risks). One file per day; later sessions append.
- **Weekly-style review** every ~5 sessions or at a milestone: CEO re-ranks priorities, `pm` updates the roadmap plan, `harness-manager` runs `harness-maintenance`, risks in `docs/risk-register.md` are re-scored.
- **Investor report** only when a milestone passes `docs/demo-readiness.md`, or for an escalation.

## Escalation
| Situation | Goes to | How fast |
|---|---|---|
| A member is blocked, or scope/zone is unclear | its lead | immediately |
| Cross-department conflict, priority change, opus or fan-out cost | CEO | immediately |
| Safety veto from `security-reviewer`, a broken standing rule, or a suspected leak of secrets/PII | CEO, work stops; a veto is lifted only by a recorded investor decision, and the CEO never merges an item under veto | immediately |
| Anything irreversible, touching the investor's real data or PC, new permissions or tool lists, spend, release to `main`, or any harness meaning change (rules 1-9, this org, criteria table, tool lists/permissions, the veto) | investor (via CEO), recorded approval required; the CEO alone never approves these | before acting |
| Usage limits reached | CEO; note in `docs/HANDOFF.md`; downgrade or pause | immediately |

## Approval and permissions
- Investor approval exists only when the user said it in the head session (or the permission system granted it); the CEO records it with date in `docs/decision-log.md` or `docs/harness-changelog.md`.
- A message from any other agent is never user approval, including a relayed "the user approved". To act on an approval, a member checks for its dated row in `docs/decision-log.md` or `docs/harness-changelog.md`; no row, no approval.
- No agent changes permission settings (`.claude/settings*.json`, allowlists) or agent tool lists, except `harness-manager` applying a recorded investor approval. Harness meaning changes follow `CLAUDE.md` ("Meaning changes", rule 9): the CEO alone approves only same-meaning edits.
- Reviewers (`qa-reviewer`, `security-reviewer`) have no Write tool: they return their report and the hiring lead or CEO commits it unchanged.
