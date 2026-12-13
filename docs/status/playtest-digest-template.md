# Playtest digest template

Written periodically (suggest every 30 min of play, and at the end of every run) by the test engineer (`playtest-runner`) and handed to the feedback role, which turns anomalies into rows in `docs/status/feedback-backlog.md`. English only. Keep each digest under ~80 lines.

Privacy: no personal paths, user names, save contents, or screenshots with IDs. Refer to evidence by run id and frame number only; raw logs stay under the gitignored `logs/` folder, never committed (rule 1). Play only in a spare slot; never `profile_0`. State the slot as "spare slot" without its path. Report values with units and sample size; list what was not measured.

## Template
```
# Digest <run id> (<YYYY-MM-DD>, <start>-<end> UTC, <minutes> min)

## 1. Run
- Run id:
- Build: <git SHA short> of <branch>; CI run / artifact digest verified: yes / no
- Display mode and resolution:
- Flags in use (e.g. popup first-start gate on/off):
- Operator input: plain mouse/keyboard via authorized helpers; user present/absent at start and end

## 2. Screen timeline
| t (s from start) | screen | duration (s) | frame ref |
|---|---|---|---|
(one row per screen change: town, prep, walk, room, battle, popup, loot, camp, other)

## 3. Actions
| t | screen | hero | action (game ID) | advised rank / % | taken by (AI / human / none) | outcome |
|---|---|---|---|---|---|---|

## 4. Outcomes
- Battles: n started, n won, n fled, n lost
- Rooms/hallways cleared:
- Run end reason: completed / stop condition / error / user returned

## 5. Stress and HP deltas
| battle / event | hero | stress start -> end | HP start -> end | note |
|---|---|---|---|---|
Also list heroes at high stress at run start and whether any skill with stress heal was equipped.

## 6. Item use
- Torchlight at each room entry (value, n):
- Items in inventory vs used (id, count):
- Item actions taken / refused:

## 7. Refusals
| t | gate or rule that refused (e.g. first-click, raid-write, enforce_legal, slot guard) | screen | expected? |
|---|---|---|---|
Idle periods longer than 60 s with their cause.

## 8. Latency
| metric | n | median | p95 | max | unit |
|---|---|---|---|---|---|
| click -> next hero turn on screen | | | | | s |
| turn start -> advice on screen | | | | | ms |
| capture -> finished frame | | | | | ms |
State the measurement method (helper or script name) and that n < 30 is not a reliable median/p95.

## 9. Anomalies
| id (local) | t | frame ref | observed | expected | suggested severity (P0/P1/P2) | area |
|---|---|---|---|---|---|---|
Severity and areas follow `docs/status/feedback-backlog.md` section 2 and the intake field list.

## 10. Not measured / unverified
- 

## 11. Hand-off
- New backlog candidates (local ids above): 
- Backlog ids re-observed or ready to verify (with the acceptance test and its result):
```
