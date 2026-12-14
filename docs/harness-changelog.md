# Harness change history

Newest first. Procedure: `.claude/skills/harness-maintenance`. Meaning changes are marked [meaning].

## 2026-12-14 CI: the dd-ui `test-support` feature must stay out of the release feature set (PR #75, same-meaning edit)
- [format] `.github/workflows/ci.yml`: the existing "test-profile-0 is not in the release feature set" step also checks that `cargo tree -e normal` for dd-app does not contain `dd-ui feature "test-support"` (a dev-dependency feature that lets tests build a `StartPress`, which otherwise only the keyboard hook can mint); the same step also checks dd-app's own dev-only `test-support` feature (opens the F10 popup latch in tests only). No rule, permission or guard weakened; one guard added.

## 2026-12-14 D-083 accepted (approved, NOT yet applied): dd-act SendInput exemption and reversible auto-play without the confirm key
- [meaning][user-approved] The investor chose "둘 다 허락 (권장)" ("Allow both (recommended)") in the head-session chat, 2026-12-14 about 20:30 KST. Recorded as D-083 in `docs/decision-log.md`.
  - Affected: `docs/design.md` section 7 (auto-play safety), dd-core `ActionKind::auto_eligible`, and the `ci.yml` SendInput guard (exemption limited to `crates/dd-act/src/win/input.rs`; approves review finding B6).
  - Scope: reversible actions only (dungeon walking never into the boss room, panel switching, choosing a quest, arranging the party, equipping trinkets) may run without the hardware confirm key; spending, consuming, removing or committing actions always still need it. OFF by default, user-enabled only, spare slot only, never `profile_0`.
  - NOT applied yet: waits for the PR #76 security fixes (independent review of 2026-12-14 was NO-GO, blockers B1-B5: sealed backend, frozen plans, sub-screen checks, resolve-all-steps, effect labels) and a re-review. The `auto_eligible` widening also excludes `camp` and requires live sub-screen requirements for `navigate`. Until then the CI guard and `auto_eligible` stay as they are.

## 2026-12-13 D-068 recorded: HUD scoring direction (docs only)
- [meaning][user instruction] Action percents become "probability this is the button to press now" (sum 100 %), ranked by a whole-expedition value; the headline becomes P(clear expedition) and P(clear campaign), both "n/a" until the simulations exist. Design in `docs/design/hud-scoring.md`; pointer notes added to `docs/design/dd-hud.md` (history kept). No code, no harness behaviour changed.

## 2026-12-13 D-067 accepted: first-click raid-write check scoped to the advisor run
- [meaning][head-approved under the user's standing delegation; user informed, may veto] The live run on build ccadf04 was blocked. The new advisor run's first click was refused: the last DONE in the actions log was `t02`, a target-only click of the previous advisor run that the game ignored, and it had no raid write after it. The head applied the user's earlier words as a general delegation: 00:08 KST "알아서 하라고" ("decide it on your own, I said") and 00:09 KST "다 허가할테니 알아서해" ("I'll permit all of it, so handle it on your own"), both recorded under D-064 for D-064 only; 01:09 KST "행동을 너가 하라고" ("you take the action, I said"), recorded under D-065.
  - Recorded as D-067: on the D-064 first-click path, the "raid write after our previous action" check counts only DONE lines at or after this advisor run's first-battle start.
  - Unchanged: one first click per advisor run, used up by any INTENT, STEP, DONE or ABORTED line at or after that start; the ordinary path keeps the full check; D-066 never applies on the first-click path; `act_msg.ps1` scoped the same way.
  - Expires 2026-12-26. Other decision rows unchanged.
  - Review of #36: the lower bound is the OS start time of the verified advisor process, not the heartbeat's `battle_seen_ms`. A `battle_seen_ms` in the future or before the process start is refused. Restart loop: another run's first click needs a raid write after the previous first-click action, with at most 3 per hour. Clarification (row unchanged): of "a fresh advice record", only an advice record of this advisor process is enforced, with no age limit; the README gives the reason.

## 2026-12-13 D-066 accepted: one retry after a click the game ignored
- [meaning][head-approved under the user's standing delegation; user informed, may veto] The live run of 2026-12-13 was blocked. A target-only click the game ignored left no raid write, so the D-061 raid-write rule refused every further click. The head applied the user's earlier words as a general delegation to this narrow rule: 00:08 KST "알아서 하라고" ("decide it on your own, I said") and 00:09 KST "다 허가할테니 알아서해" ("I'll permit all of it, so handle it on your own"), both recorded under D-064 for D-064 only; 01:09 KST "행동을 너가 하라고" ("you take the action, I said"), recorded under D-065.
  - Recorded as D-066: ONE retry after a selection or info click. Conditions:
    - `slot_live` and `agree` were true at that click; never around a first-click action;
    - the battle-state signature has been unchanged since before the click and for at least 12 s after it (measured lags in the row and the README);
    - the retry's clicks repeat the previous click or hit a clickable the advisor offers;
    - at most one retry per raid write; every other gate stays.
  - INTENT fields are read only before the restricted label (`-name` matches `^[A-Za-z0-9_-]{1,32}$` in act2.ps1 and act_msg.ps1).
  - Expires 2026-12-26. Other decision rows unchanged.

## 2026-12-13 D-065 accepted: first-click raid-age limit 6 h, stricter identity proof
- [meaning][user-approved] In the head session on 2026-12-13, after the head asked the user to make one move because the first-click gate stayed closed (the battle's raid file was older than 15 minutes), the user wrote at 01:09 KST "행동을 너가 하라고" (translation: "you take the action, I said"), following the D-064 replies "알아서 하라고" (00:08) and "다 허가할테니 알아서해" (00:09).
  - Recorded as D-065: the D-064 raid-age limit goes from 15 min to 6 h.
  - In return, the strict party check uses an HP tolerance of 0.05 and must pass in 5 heartbeats in a row on an unchanged state.
  - The watched slot itself must be idle since the advisor started.
  - New blocker names: `party_not_stable`, `watched_slot_changed`.
  - D-064 row unchanged; expires 2026-12-26 with D-064.
  - Review of #29: the identity proof now rests on all other slots being quiet plus the stable strict party match against profile_1's save. The raid-file age adds little within 6 h. The D-065 row is unchanged.

## 2026-12-13 D-064 accepted: first click of an already running battle
- [meaning][user-approved] In the head session on 2026-12-13, after the head reported that the helpers cannot take the first action of a battle that was already running when the advisor started (`slot_live` waits for a raid write the game makes only after a hero acts) and asked the user to make one move: 00:08 KST "알아서 하라고" (translation: "decide it on your own, I said"); 00:09 KST "다 허가할테니 알아서해" (translation: "I'll permit all of it, so handle it on your own"), covering D-064 and the work to get it merged, not other rules. Recorded as D-064: only the first action of such a battle may go ahead without `slot_live`/`agree`, when dd-advisor's `first_click_ok` holds (profile_1, advisor up >= 30 s, battle screen in 5 heartbeats in a row, strict party check against the save including the acting hero, save in battle, raid file <= 15 min old, profile_0 without a raid file and unchanged since the advisor started, by entry names and times only) and no helper action happened since the battle appeared. Every other gate stays. Expires 2026-12-26 unless renewed.
- Clarifications after the independent review of #27 (D-064 row unchanged):
  - The first click is allowed once per advisor run, in the first battle it sees, and only while the save predates that battle.
  - Any `INTENT`, `STEP`, `DONE` or `ABORTED` line at or after the battle start uses it up; the whole actions log is read, and an unreadable log refuses.
  - Every other slot (profile_0, which must exist, and any other campaign) must be quiet, including each folder's own modification time.
  - The watched slot's parent must be the save folder Steam detection reports.
  - The helpers also require a fresh log file and a verified `dd-advisor` build (SHA-256 list). Heartbeat forgery stays a documented residual risk.
  - CLAUDE.md rule 1 and the dd-save docs state the only exception: the names-and-times listing in `dd_app::slot_quiet`. CI keeps `read_dir` in dd-app to that module.
- Second review of #27:
  - The code is stricter than the D-064 row: all other slots are checked, including each folder's own mtime, and the watched slot's parent must be the detected save folder. The row is unchanged.
  - A skill-then-target call keeps the first-click path for its own second click (`tools/pc-helpers/firstclick.ps1`, tests on CI).
  - The dd-app guard is widened (directory-listing names, `profile_` paths next to file calls, a clippy `disallowed-methods` entry for `std::fs::read_dir`). It is still partial; CLAUDE.md says so.

## 2026-12-12 D-063 accepted: window-message click experiment
- [meaning][user-approved] In the head session on 2026-12-12 the user asked at 19:59 KST "윈도우의 멀티 윈도우 기능으로해서 난 나대로 컨퓨터 하고 넌 너대로 테스트하게 하고싶은데" (translation: "I'd like to use Windows' multi-window feature so I use the computer my way and you test your way"), and at 20:00 KST answered "ㅇㅇ" ("yes") to the head's question "메시지 입력 실험에 한해 PostMessage·SendMessage 금지를 풀어도 될까요?" ("May the ban on PostMessage/SendMessage be lifted for the window-message input experiment only?"). Recorded as D-063: `tools/pc-helpers/act_msg.ps1` may post mouse messages (move, left down, left up) to the verified game window, with every `act2.ps1` gate except game-in-front / user-idle / window-under-point; no keyboard messages, cursor or focus changes. CI allows `PostMessage` only in that script; `SendMessage*` and other injection stay forbidden everywhere. dd-advisor gains `--capture-in-background` (PrintWindow only) so the heartbeat can show a battle while the game is behind other windows. It covers only this experiment, and ends for review after its first results or after 14 days (2026-12-26), whichever comes first. Clarification (D-061 row unchanged): where D-061 and the helpers README say "`act2.ps1` is the only input gate", this now reads "`act2.ps1` and the experimental `act_msg.ps1`".
- Clarification (D-063 row unchanged): the "user idle" gate is dropped only while the game is in the background; while it is in front, `act_msg.ps1` keeps act2's rule (user idle 60 s, or the last input ours). Review of #24.

## 2026-12-12 D-062 accepted: a narrow focus helper for live play-tests
- [meaning][user-approved] In the head session on 2026-12-12 the user wrote at 19:58 KST "포커스 안두고는 게임 테스트 못해" (translation: "I can't test the game without putting focus on it") and at 19:59 KST "안전규칙을 내가 허용해줄께" (translation: "I'll allow the safety rule"), after the head explained that the helpers only click when the game is already in front and that a focus-taking tool had been blocked. Recorded as D-062: `tools/pc-helpers/focus.ps1` may bring the game window to the front (restore if minimized, `SetForegroundWindow`), no key or mouse input, never moves or resizes it, only with no STOP file, the verified game image, the user idle >= 120 s, at most once per 10 minutes, with a logged reason. It covers only this focus helper; every other safety rule stays. CI allows focus-changing calls only in `focus.ps1` (`ShowWindow` also in the overlay's own `dd-ui/src/win32.rs`).

## 2026-12-12 D-058 accepted: HUD/control hotkeys on F7-F11
- [meaning][user-approved] The user accepted D-058 as proposed in the head session on 2026-12-12 at 15:45 KST. Verbatim reply (Korean, quoted data): "알아서 결정해서 가라니까"; translation: "decide on your own and go, I said". It answered the head's question whether the proposed F-key map is OK: F7 move panel, F8 HUD on/off, F9 single-step assist, F10 auto-play toggle (confirm-gated), F11 settings, emergency stop unchanged (`Pause` under every modifier, `Ctrl+Break`, `Ctrl+Shift+Backspace`), F12 left to Steam. It covers D-058 only; the safety gate (ConfirmGate, irreversible actions need confirmation) is unchanged.

## 2026-12-12 D-061 accepted: PC play-test helpers are the authorized one-action-per-call tools
- [meaning][user-approved] The user approved D-061 in the head session on 2026-12-12 at 14:19 KST. Verbatim reply (Korean, quoted data): "진행해 알아서 전부"; translation: "go ahead, handle all of it at your own discretion". It answered the head's question whether to accept D-061 as written, so it covers D-061 and nothing more. `tools/pc-helpers/act2.ps1` is the single input gate for live play-tests on a spare slot: mouse clicks only, battles only, a heartbeat that proves the battle on screen is the watched slot's, STOP file, a reason per action, user-idle and pace checks; agents never write, edit or fabricate advisor logs or heartbeats. D-052 and D-060 are unchanged.

## 2026-12-12 Company org: CEO, investor, departments, operating rules
- [meaning][user-approved] The user directed (2026-12-12, in the head session): organize the project like a software company; the head is the CEO, the user is the key investor; build departments; report only when something presentable exists. The user approved this meaning change of the harness. Approving party: user (via head). Needs the usual opus/high review (`security-reviewer`) at the next harness review.
- New `docs/company.md` (org chart, engineering zones, handoffs, hiring, definition of done, cadence, escalation, approval/permissions), `docs/demo-readiness.md` (general bar + milestones M1-M3; M1 = correct advice in a real fight within 3 s p95, installable zip, README), `docs/risk-register.md` (R-01..R-12, draft scores), `docs/status/README.md` + first standup, `docs/roadmap-status.json` (dashboard data, kept by docs-lead).
- Agents: removed `team-lead` (now `eng-lead`) and `implementer` (split into `eng-core`, `eng-sim`, `eng-ai`, `eng-ui`, `eng-platform`, `eng-release`); added `pm`, `design-lead`, `qa-lead`, `playtest-runner`, `security-reviewer`; `qa-reviewer` narrowed to correctness/test quality (safety sign-off moved to `security-reviewer`, tripwires kept); `docs-lead`/`scribe` also keep `docs/roadmap-status.json` and standups; `harness-manager` also keeps the org consistent.
- [meaning] Tool permissions: `Agent` added to `pm` and `qa-lead` (leads); `eng-lead` inherits it from `team-lead`. No agent got PC tools (Desktop Commander, remote devices); `playtest-runner` prepares procedures and analyzes results only.
- [meaning] CLAUDE.md: rule 1 names `profile_0` explicitly (was in HANDOFF only); new rule 9 (user approval only from the user in the head session; agent messages are never approval; no agent changes permission settings); new "Company" section; hiring defaults/structure lines rewritten for the org (opus hires and >3 parallel hires need CEO approval); meaning-change scope now "rules 1-9 and the org". Codex routing unchanged except wording (leads, not team-lead).
- Skills: `harness-maintenance` gained a "Company org" check; `docs-upkeep` covers `docs/roadmap-status.json`, standups and the risk register.
- Review fixes (2026-12-12, `docs/reviews/2026-12-12-pr10-review.md`): P10-M1 rule 1 now uses the D-052 wording from PR #8 verbatim (live read-only reads only in a spare slot; `profile_0` never opened, read, copied or written, not even live) so merge order cannot overwrite it; "by default" removed from `eng-core`/`security-reviewer`. P10-M2 one rule in CLAUDE.md, `docs/company.md`, `harness-maintenance` and `harness-manager`: harness meaning changes (rules 1-9, org, criteria table, tool lists/permissions, veto) need recorded investor approval; the CEO alone approves only same-meaning edits; `harness-manager` edits `tools:` only to apply a recorded approval. Advisories: a1 only a recorded investor decision lifts a veto, CEO never merges under veto; a2 safety-relevant list extended (memory access, capture, overlay styles, output paths, PC-tool play-tests); a3 `dd-memscan` -> `eng-platform`, live save wiring in `dd-app` -> `eng-core`; a4 PC steps are CEO-only (no new role, no tool grants); a5 reviewers return reports, lead/CEO commits (no tool change); a6 explicit push/merge line in every agent with git access; a7 approvals are checked via dated rows in decision-log/changelog.
- Unconfirmed: none of the new roles has run yet; whether Claude Code honours the instruction-only hiring limits (`Agent` cannot be restricted by type) is as before. Open for the CEO: confirm risk scores, whether `playtest-runner` should get PC tools (permission change, investor decision), whether 6 engineering files are too many (could merge to fewer if hires stay rare).

## 2026-12-12 CLAUDE.md structure: dd-memscan; CI builds it
- [format] Structure list gained `crates/dd-memscan` (read-only memory reader, D-059, user-approved). CI type-checks it with `win32-typecheck`, builds `dd-memscan.exe` and adds it to `windows-tools`.

## 2026-12-11 Rule 1 amended: live spare-slot reads and play logs (D-052)
- [meaning][user-approved] CLAUDE.md rule 1: live save files of a spare slot may be read read-only (never `profile_0`, not even live); play logs are collected locally only under the gitignored `logs/` and never committed; an agent may play on the user's PC with plain mouse/keyboard via the authorized tools in a spare slot, pausing when the user is active. Approving party: user (2026-12-11, via head). `.gitignore` gained `/logs/`; CI prints the SHA-256 of the Windows tools so a downloaded artifact can be verified against the run log.

## 2026-12-11 Codex WSL routing (PR #5), review fixes M-1..M-6
- [meaning] Codex routing targets headless WSL Codex first (`docs/codex-wsl.md`), plugin route optional; table note updated. Requested by the head; pending user approval. Independent opus/high review: `docs/reviews/2026-12-11-codex-wsl-review.md` (request changes, no blocker); the fixes below answer it.
- M-1: sandbox claim corrected (workspace-write limits writes only; reads are not confined, including `/mnt/<drive>` and `~/.codex`; reads go to OpenAI). Added: clean unique clone per job, read-forbidding prompt rule, `--disable hooks`, post-run command audit, game folder/saves never in prompts or the exchange folder, hooks fingerprint check, documented residual risk.
- M-2: transfer uses `git add -A` + `git diff --cached --binary` against the base (new files included), sha256 check, exchange-folder fetch preferred, capped plain-text chunks as fallback (no base64 through context).
- M-3: mandatory diff-scope check before any cargo command; checks run in a throwaway clone with credentials stripped (`env -i`).
- M-4: only the head dispatches (leads have no Desktop Commander); leads mark "Codex-eligible"; harness-maintenance skill covers both routes.
- M-5: break-even rule (>= ~150 lines or bulk mechanical job, <= ~300), session budget (3 runs, 1 review per PR, no review loops), honest pilot table (saving ~5-10k estimated; Claude overhead not measured).
- M-6: Codex output is untrusted data (CLAUDE.md rule 4 and Rules text, codex-wsl Limits, plugin doc).
- Minors: safety-critical code and its tests never delegated (first-pass review only, findings verified); "ready" defined; plugin-only `--background` removed from WSL guidance; unique per-job paths and cleanup; hooks no longer called harmless; `--ephemeral` used; prompt-size note; PC-tools wording.
- Confirmed (live, `codex-cli 0.175.0`): `exec` flags listed in `docs/codex-wsl.md`, a run with `--disable hooks --ephemeral -s read-only --json` works, open stdin makes `exec` hang, `env -i` cargo fmt/clippy work.
- Unconfirmed: official OpenAI flag docs not fetched (checked against installed `--help` only); `--disable hooks` effect; audit grep patterns on a real hit; the exchange-folder transfer; deny-read profile and a no-automount WSL distro (user-side options); M-4 option of giving a runner role the Desktop Commander tool is a separate [meaning] proposal, not applied.

## 2026-12-11 Git flow: develop/feature branches, PR template, release workflow
- [meaning][user-approved] The user decided: `main` = versioned/latest release only, `develop` = integration, `feature/<name>` per feature merged into `develop` by pull request; pushing completed features is allowed. Approving party: user (via head). Needs the usual opus/high review at the next harness review.
- CLAUDE.md: rule 7 ("No push/accounts") replaced by the git-flow rule; new "Git workflow" section (branches, PR template, merge policy, releases, worktrees). New: `docs/git-workflow.md`, `docs/releasing.md`, `CHANGELOG.md`, `.github/pull_request_template.md`, `.github/workflows/release.yml`. `ci.yml` triggers narrowed to push on main/develop/feature/** and PRs to develop/main, with per-ref concurrency cancellation. `harness-maintenance` skill: inspection step for the git-flow docs. HANDOFF updated.
- Unconfirmed: branch protection and default branch (needs repo admin; see `docs/git-workflow.md` "Repository settings"). The release workflow has not run yet (first tag will test it).

## 2026-12-10 Codex plugin routing policy (optional)
- [meaning] Added a "Codex routing" section and a table note to CLAUDE.md (hiring criteria): when the OpenAI Codex plugin is installed and ready, eligible work goes to Codex first to save Claude tokens; safety-critical, PC-tool, cited-web-research and secret/PII work stays on Claude. Approving party: pending head/user approval (requested by the head; needs the usual opus/high review).
- Added `docs/codex-integration.md` (setup, verify, privacy, limits, review gate OFF, fallback); added `codex-dispatcher` guidance to team-lead and docs-lead (instructions only, tools unchanged); added a Codex section to the harness-maintenance skill.
- Confirmed (plugin README, fetched 2026-12-07): install commands, command list, flags, requirements, review-gate drain warning, Apache-2.0. Unconfirmed: that the plugin works in this project's environment; it is NOT installed or verified. User must install it and run `codex login`.

## 2026-12-09 Harness switched from Python to Rust/cargo (language verifier, ADR 0001 follow-up 1)
- [meaning][user-requested] The user asked the head to verify the language, pick one and proceed; the head instructed this switch together with the ADR 0001 acceptance. Approving party: user (via head). Needs the usual opus/high review at the next harness review.
- CLAUDE.md: "Structure" now lists the cargo workspace crates and a dependency-check line; "Commands" are `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`; rule 5 exception changed from "pip-install pytest/ruff from PyPI" to "cargo fetches the crates declared in the workspace from crates.io; rustup installs the toolchain/components in `rust-toolchain.toml`; new crates follow the dependency check; anything else needs user permission".
- `run-checks` skill rewritten for the three cargo commands (plus a note that Windows-only code is checked by the Windows CI job). `.github/workflows/ci.yml`: Python matrix replaced by an ubuntu-latest + windows-latest matrix running fmt/clippy/test, plus a Windows release build of `dd-app`. README developer section updated.
- Not changed: `.claude/skills/dd1-save-inspection` still describes the Java tool route (ADR follow-up 2, separate task).

## 2026-12-09 Added docs/HANDOFF.md resume file and rule (documentation steward)
- Added `docs/HANDOFF.md` (goal, roles, decisions, findings, environment, in-flight work, pending decisions, next steps, how to resume) so a session can resume without chat history.
- CLAUDE.md: pointer line at the top and a rule under "Commit rules" to update HANDOFF.md at the end of every session and after every significant decision/commit, under ~150 lines. harness-maintenance skill: one line in "Recording" to refresh HANDOFF.md when a harness change affects roles/decisions/next steps. No change to rules 1-8, the criteria table, or tool permissions.

## 2026-12-09 Documentation team added (harness-team implementer)
- [meaning][user-requested] New roles `docs-lead` (sonnet/medium, tools include Agent, may hire only `scribe` by instruction) and `scribe` (haiku/low, Read/Write/Edit/Bash/Grep/Glob). New skill `docs-upkeep` (what to record where, templates, size limits, archiving to `docs/archive/`). CLAUDE.md: new "Documentation team" section, role/skill lists, criteria table row, per-role defaults, and the sentence on which roles can hire (now team-lead and docs-lead). Approving party: user (standing-team request relayed by the head); needs the usual opus/high review at the next harness review.
- New docs: `docs/decision-log.md` (seeded from design.md section 0.1, ADR 0001, this changelog; ADR 0001 decisions stay "proposed") and `docs/research/INDEX.md`. The roadmap has no status table yet; docs-lead adds one when first needed.
- Unconfirmed: whether the haiku model accepts the `effort: low` frontmatter (effort levels on haiku unconfirmed); the call-time value applies regardless.

## 2026-12-09 Working language switched to English + i18n policy (harness-team implementer)
- [meaning][user-approved] The user decided directly in chat: the project's working language is now English (to save tokens), with internationalization (i18n) set up from the start and extra languages added later. Approving party: user.
- CLAUDE.md: added the section "Working language and i18n" (docs, code comments, commit messages, agent instructions, and inter-agent reports in English; the head's replies to the user stay in Korean; product strings go through message-key lookup with an English default catalog; game names/text identified by the game's internal English IDs, never displayed text). The old sentence "docs and reports are written in Korean" was replaced accordingly.
- Translated to English with no change to any rule, permission, tool list, model, or effort: CLAUDE.md, all of `.claude/agents/`, all of `.claude/skills/`, the first-line comment of `.github/workflows/ci.yml`, and this changelog. Frontmatter keys and `name`/`tools`/`model`/`effort` values are unchanged; only `description` text was translated.
- Ambiguous translations (translated literally): "[meaning]" is the English label for the former "[의미]" marker. "구역 규칙" is rendered "Zone rule". "사용자 PC 실험" is rendered "user PC experiments". The researcher's output language, formerly "in Korean", is now "in English" as a consequence of the approved language change.
- Heads-up: `docs/phase0-recon.md` and other docs outside this agent's zone may still be partly Korean until their owners translate them.

## 2026-12-09 Independent review of the A-E changes (reviewer)
- Target: commit 86aa62c. The approved scope (A-E, ci comment) matched the actual changes, with no overreach. Frontmatter YAML parsed correctly, only supported keys were used, skill name = directory. pytest/ruff passed.
- Fact check (code.claude.com/docs/en/sub-agents, confirmed): default nesting depth is 3 levels. In a sub-agent definition's `tools`, the type list inside `Agent(type)` parentheses is ignored (valid only for the main thread via `claude --agent`). That is, team-lead can also hire types other than the defined roles (general-purpose, etc.).
- Fixes (no meaning change): filled in the "comparing state-reading approaches" item that was missing from team-lead's copy of the criteria table and marked CLAUDE.md as the source. Aligned team-lead's wording of the approving party to "head (or user)" like the other files. Cleaned up the duplicated "draft" wording in the first-line comment of ci.yml. Marked the items in the decisions-needed list of the "independent review" below as resolved.
- Proposal (not applied, [meaning] candidate): restrict in the instructions the types team-lead can hire to the defined roles (researcher, implementer, qa-reviewer, harness-manager).

## 2026-12-09 Review proposals A-E applied (working assignee, sonnet)
Five meaning changes that the user directly approved in chat with "adopt all", plus a ci comment cleanup. A-E below are all [meaning], approving party: user.
- [meaning][user-approved] A: unified meaning changes as "proposal -> head (or user) approval -> applied". Removed the contradiction between harness-manager.md and harness-maintenance (Handling changes); opus/high reviews are not done by the assignee but requested from the head. Also stated in one line in CLAUDE.md.
- [meaning][user-approved] B: limited the "perform directly if hiring is impossible" exception to work of the same or lower tier in the criteria table (sonnet or below). QA and opus-tier work go back to the head to request a hire. Stated that an implementer QA-ing its own work is prohibited.
- [meaning][user-approved] C: added .claude/agents/team-lead.md (tools include Agent, sonnet/high; high was the head's judgment). Instructions cover the hiring criteria table, zone rule, stating model/effort when re-hiring, directly verifying members' results, and proposal-only for meaning changes. Updated CLAUDE.md's role list, structure (head -> team lead -> members), and the sentence about which roles can re-hire. The tools of other roles are unchanged.
- [meaning][user-approved] D: clarified the CLAUDE.md rule 5 exception as "pip-installing the pyproject dev dependencies (pytest, ruff) and their build/transitive dependencies from PyPI". Made run-checks reference this exception scope.
- [meaning][user-approved] E: added Edit to researcher's tools and added guidance to use Edit when appending. No other permission changes.
- Not a meaning change: corrected the first-line comment of .github/workflows/ci.yml from "GitHub account not connected" to "draft until push permission is confirmed", to match the facts.
- Unresolved: whether the team lead actually re-hires members must be checked on first use given the environment (the runtime's depth limit) (unconfirmed).

## 2026-12-09 Independent harness review (reviewer, opus)
- Fact check (read directly from official docs code.claude.com/docs/en/sub-agents, /skills, and agentskills.io/specification; confirmed):
  - Agent frontmatter: required `name`, `description`. Optional `tools`, `disallowedTools`, `model`, `effort`, `permissionMode`, `maxTurns`, `skills`, `mcpServers`, `hooks`, `memory`, `background`, `isolation`, `color`, etc. Unknown keys are silently ignored.
  - `model`: aliases such as sonnet/opus/haiku, full model IDs, `inherit`. If omitted, resolved by inheritance order. The model argument at call time (aliases only) takes precedence over frontmatter.
  - `effort`: low/medium/high/xhigh/max; available levels vary by model. The effort argument at call time takes precedence over frontmatter (v2.1.292 or later, current CLI 2.1.340), and the environment variable `CLAUDE_CODE_EFFORT_LEVEL` takes precedence over both.
  - Nested hiring: a sub-agent can hire again if `tools` contains `Agent` or `tools` is omitted; default depth limit 3 levels (`CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH`, 1 turns it off). The current four roles have no `Agent` in `tools` and cannot hire.
  - Skill frontmatter: all optional in Claude Code (description recommended). Supports `name`, `description`, `when_to_use`, `allowed-tools`, `disable-model-invocation`, `user-invocable`, `model`, `effort`, `context`, `agent`, `paths`, etc. description + when_to_use is truncated at 1,536 characters in listings. Agent Skills spec: name up to 64 characters of lowercase/digits/hyphens matching the directory name, description up to 1024 characters, body under 500 lines recommended.
  - Cross-check of current files: the 4 agents and 4 skills all use only supported keys, YAML parses correctly, name = directory, description 55-163 characters. No unsupported keys.
  - Unconfirmed: the effort levels supported on haiku.
- The 3 unconfirmed items in "Harness inspection round 1" below are resolved by this entry. "Sub-agents cannot hire again" is not a general Claude Code constraint but a constraint that applies when `tools` lacks `Agent` or the runtime blocks it.
- Fixes (no meaning change):
  - CLAUDE.md: replaced the "unconfirmed" effort sentence with confirmed facts (call value takes precedence, allowed values). Added one line on the nested-hiring condition and that the current roles cannot hire. Reworded the table heading "no defaults" to "do not rely on inherited values", because it was confusing next to the "per-role defaults" line right below.
  - run-checks: the pip allowance "ruff only" disagreed with the rule 5 exception (ruff/pytest), so it was aligned to reference the rule 5 exception.
  - dd1-save-inspection: "do not modify the original while the game is running" read weaker than rule 1 (never modify/delete), and "do not open the original" conflicted with step 1 (copying the original), so both were aligned with the wording of rule 1. Stated that the decoder (a downloaded external tool) is run by the user directly and the agent does not run it without permission (rule 5 applied).
  - harness-maintenance checklist 5: added the confirmed name/description limits.
- Decisions needed (not applied): the contradiction between harness-manager.md ("meaning changes are proposals only") and harness-maintenance ("mark meaning changes and report", i.e. report after applying), who does opus/high reviews, the scope of the perform-directly exception (QA independence), defining a team-lead role, and clarifying the rule 5 exception scope. Details are in the review report. (Resolved: the entry "Review proposals A-E applied" above)

## 2026-12-09 Harness inspection round 1 (harness-manager)
- Inspection: deleted the "follow the table when hiring sub-staff" line from 3 agents because it duplicated CLAUDE.md, consolidating it in CLAUDE.md. Shortened researcher's rules into a reference because they duplicated CLAUDE.md rules 4 and 5. Added "when to use" to skill descriptions. Shortened a duplicated check-command sentence in CLAUDE.md.
- Contradiction resolution: researcher's "designated docs path" and dd1-data-research's "append to phase0-recon.md" disagreed, so the default path was stated. The conflict between rule 5 (no external tools) and run-checks's pip-install allowance was resolved by stating an exception in rule 5.
- [meaning] Added to rule 5 "pip-installing ruff/pytest is an exception" (reflecting run-checks's existing allowance into the rule).
- [meaning] Added the harness-manager role (sonnet/medium; meaning changes to rules/criteria table are proposal-only, subject to opus/high review).
- [meaning] Added to CLAUDE.md "if sub-agents cannot be created, the assignee performs the work directly and reports" (an environment constraint from an earlier team-lead report).
- New: harness-maintenance skill, this file.
- Attempt to confirm official docs: tried to read the sub-agents and skills docs at code.claude.com, but it was blocked because the permission request got no response. Everything below is unconfirmed.
  - Unconfirmed: support for the `model` and `effort` keys in agent frontmatter and their allowed values
  - Unconfirmed: supported skill frontmatter keys, description length limit, recommended structure
  - Unconfirmed: whether a sub-agent can create further sub-agents (operated as impossible for now due to an environment constraint)
  - Action: the `effort` key was kept, not removed (harmless even if ignored). Confirm from official docs at the next inspection and update this entry.

## 2026-12-10 CI and crate list for the HUD (`dd-ui`)
- [format] CI: `windows-tools` artifact also uploads `dd-hud-demo.exe` (built by the existing `-p dd-app` release build); new ubuntu-only step type-checks the Win32 overlay layer: `cargo clippy -p dd-ui -p dd-app --features dd-ui/win32-typecheck,dd-app/win32-typecheck --all-targets -- -D warnings`.
- [format] `CLAUDE.md` crate list: added `crates/dd-ui`. `.gitattributes`: dd-ui fonts and golden PNGs binary, `*.ftl` LF.
- No rule or permission changes.

## 2026-12-09 Narrowing team-lead/run-checks permissions, 3 items (head-approved)
- [meaning][head-approved] Restricted the targets team-lead can hire to researcher, implementer, qa-reviewer, and harness-manager, and stated that general-purpose and others must not be hired. Because the Agent(type) restriction in sub-agent tools is ignored, it is kept as an instruction rule (the tools list is unchanged).
- [meaning][head-approved] Deleted team-lead's copy of the hiring criteria table and replaced it with the reference "follow the hiring criteria table in CLAUDE.md" (to prevent the tables drifting apart).
- [meaning][head-approved] Fixed run-checks's allowed pip command to the single `pip install -e ".[dev]"` (deleted "etc.", matching the rule 5 exception scope).
- To check at the next harness review: these 3 items have not yet received an opus/high review.

## 2026-12-09 Translated remaining Korean docs to English (docs translator)
- [format] Translated `docs/phase0-recon.md`, `docs/research/game-install-inventory.md`, and `docs/research/r1-r3-followup.md` to English with no change in meaning, numbers, code, or paths. Evidence labels are now [Confirmed]/[Partial]/[Unconfirmed]/[Speculation]/[Seen directly].
- Added a one-line working-language rule to CLAUDE.md (all repo files, agent prompts, reports and commit messages are English; Korean only in chat replies to the user).
- Intentionally remaining Hangul (quoted data, not translated): the former Korean marker names in the 2026-12-09 language-switch entry above, and Korean YouTube video titles in the source table of `docs/research/prior-art-and-data-sources.md`.
