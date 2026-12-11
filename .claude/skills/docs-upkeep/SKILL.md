---
name: docs-upkeep
description: Checklist for updating project docs after each work session or completed agent task batch - what to record in HANDOFF, decision log, roadmap status, and research index, with templates, size limits, and archiving. Use when docs-lead or scribe record progress, or when docs look stale.
---
## When to run
After every completed agent task batch or work session, before the head reports to the user. Owner: `docs-lead` (hires `scribe` for the writing). Also at the start of each session: the standup file.

## What goes where
| Event | Record in |
|---|---|
| Any batch finished (done / in progress / next / blockers) | `docs/HANDOFF.md` (current state only) |
| A choice made, proposed, approved, rejected, or superseded | `docs/decision-log.md` (one row), plus the ADR/design doc if it is architectural |
| Phase or item status changed | status table in `docs/roadmap.md` (do not edit the plan text; that is `pm`) and the same change in `docs/roadmap-status.json` |
| Start of a work session (standup) | `docs/status/YYYY-MM-DD.md` from the template in `docs/status/README.md` |
| Risk found, changed or closed | row in `docs/risk-register.md` (format only; the CEO scores) |
| New or finished research file | `docs/research/INDEX.md` (one row) |
| Harness change | `docs/harness-changelog.md` via the `harness-maintenance` skill, not here |

## Checklist
1. Collect the agent reports of the batch; list file paths and commit hashes they cite.
2. Update HANDOFF: refresh the date, move finished items out of "in progress", add the next steps and open blockers.
3. Add decision-log rows. Status values: `proposed`, `accepted`, `rejected`, `superseded`. `accepted` needs a named approver (user or head) and a date.
4. Update the roadmap status table (`not started` / `in progress` / `done` / `blocked`), mirror it in `docs/roadmap-status.json` (bump `updated`; `python3 -m json.tool docs/roadmap-status.json` must pass), and the research index rows (`planned` / `in progress` / `done`).
5. Verify: every linked path exists (`ls`), section references still match, no secrets/IDs/PC or user names (grep for `userdata`, drive-letter paths, device names), English only.
6. Commit only the docs touched, by explicit path.

## Templates
Decision log row (newest first):
`| D-NNN | YYYY-MM-DD | Short decision | proposed/accepted/... | Approver or "pending" | Source (file + section) |`

Research index row:
`| [file.md](file.md) | YYYY-MM-DD | One-line purpose | planned/in progress/done |`

HANDOFF entry: date, one line per item, always with a source path or commit hash. Facts only; guesses are labeled "unconfirmed".

## Size limits and archiving
- HANDOFF: at most about 150 lines; it describes the current state, not history.
- Decision-log rows: one line each (details stay in the source doc). Research index: one line per file.
- When HANDOFF exceeds the limit or an item is older than the last two sessions, move it unchanged to `docs/archive/HANDOFF-YYYY-MM-DD.md` (create the file with a one-line header), leave a one-line pointer in HANDOFF, and keep decision-log rows in place (never archive decisions).
