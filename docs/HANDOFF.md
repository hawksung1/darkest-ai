# HANDOFF - read this first when resuming

Last updated: 2026-12-10. Rule: update at the end of every work session and after every significant decision/commit; keep under ~150 lines. Placeholders: `<ID>` = Steam ID, `<PC>` = PC name, `<user>` = Windows user name (never write the real values in the repo).
Tags: [confirmed] seen in a primary source or the user's files, [reported] stated in session reports but not yet written to a research doc, [proposed] awaiting user approval.

## Goal
DD-Advisor: an AI that reads, advises on, and can also play Darkest Dungeon 1 (Steam) end to end; final goal is clearing the game. Advice mode and auto-play share one decision pipeline. See `docs/design.md`, `docs/roadmap.md`.

## Roles
- Head (the user's session) only manages and delegates; it does not do the work itself. It hires agents with explicit model/effort (table in `CLAUDE.md`).
- `team-lead` (sonnet/high) can hire researcher, implementer, qa-reviewer, harness-manager. Other roles cannot hire.
- A harness/optimization team exists (harness-manager + `harness-maintenance` skill); harness changes are logged in `docs/harness-changelog.md`; meaning changes need head/user approval.

## Decisions so far
- Single language Rust for everything: [proposed] ADR 0001 (`docs/adr/0001-language-and-architecture.md`), **awaiting user approval**. Python/Java are not product or dev-comparison dependencies.
- Working language English; i18n (message keys, English default catalog) set up from the start, other languages later. Head replies to the user in Korean.
- Game: Steam DD1 at `F:\steam\steamapps\common\DarkestDungeon`.
- HUD like spire-advisor: ranked action boxes with percentages, final win probability readout, in-game highlights (design section 11). Support windowed, borderless and fullscreen and many resolutions (support matrix in design 11.3).
- Local inference only, no API cost; LLM optional and off by default.
- Training mainly in a fast CPU simulator (`dd-sim`); real-game play only for validation and final tests.
- Do NOT run window-control/input-driving experiments now. State reading is saves-only first; input automation comes later (Phase 3).
- The user must be able to keep using the PC: background training runs at low priority, pauses when the user is active, and writes checkpoints.
- Always keep docs sufficient to resume (this file, roadmap, changelog).
- Rules in `CLAUDE.md` (read-only toward game/saves, enforce_legal, no guessed state, no push without permission, test-slot rule for auto-play).

## Findings so far
- Save format is DSON in Steam userdata `remote/profile_N`; field names are plain text; all 15 town-save files parse [confirmed, `docs/research/save-inspection.md`]. Orak reads `persist.raid.json`/`persist.map.json` only in a dungeon (`docs/research/orak-dd1-state.md`).
- Dungeon files `persist.map`, `persist.raid`, `persist.roster` are written within ~20 ms of each other right after dungeon load; `persist.tutorial.json` appears at the first tutorial popup [reported, E3 run; not yet in a research doc].
- A throwaway parser decoded `persist.raid.json` [reported]. Battle-time save timing is still unknown (E3/E4 open).
- The game ran windowed 1280x720 on a 2560x1080 screen with the Korean UI. Mouse clicks work; Space without a scancode did not; the Claude app stole foreground twice [reported].
- Training speed-up plan and benchmarks: `docs/research/training-speedup.md` (numbers there are assumptions until the PoC).

## Environment facts
- Desktop Commander is installed on the user's PC. `device_bash` is a Linux VM, not the PC. computer-use cannot see Steam apps.
- Recorder output lives in `C:\Users\<user>\dd-watch` on the PC.
- Slot `profile_1` was created by the user for experiments and is theirs to delete. `profile_0` is the user's real campaign and must never be touched.
- Repo `/home/claude/dd-advisor`. The Claude GitHub App has no write access to `hawksung1/darkest-ai`, so commits stay unpushed.

## In-flight work (check `git status` / `git log` for results)
- Training-speedup research agent: `docs/research/training-speedup.md` (file exists, uncommitted at last check).
- Prior-art/data-sources agent: `docs/research/prior-art-and-data-sources.md` (not present yet).
- Uncommitted edit to `docs/roadmap.md` by another agent at last check.
- All commits are local and unpushed.

## Pending user decisions (`docs/adr/0001...` section 6, `docs/design.md` section 8)
1. Approve ADR 0001 (Rust only, burn for ML).
2. Confirm the one-language reading (ADR 1.1): OS APIs count as OS use; shipped exe has no bundled C/C++; ONNX Runtime/LibTorch/LLVM/GLFW excluded.
3. burn `cpu` backend (vendors LLVM/MLIR): dev-only exception for `dd-train` if much faster, or `flex` only (default).
4. Optional LLM: local localhost server only, or none.
5. Clear-goal scope: DLC inclusion and difficulty (Radiant/Darkest/Stygian).
6. ConfirmGate: how far irreversible actions may run without confirmation (default: confirm required).
7. Consent to collect advice-mode play logs (local only).
8. HUD hotkeys (design 11.6); graphics setups the user can test; optional "make borderless" helper.
9. If both burn and P1b fail in the PoC: P2 (training-only Python) or P3 (rules + search).

## Codex plugin (optional cost saver)
- Status: not installed / not verified. Policy and setup: `CLAUDE.md` "Codex routing", `docs/codex-integration.md`. Until verified, use Claude agents only.
- Pending user action: install the plugin (`/plugin marketplace add openai/codex-plugin-cc`, `/plugin install codex@openai-codex`, `/reload-plugins`), run `/codex:setup`, run `codex login` yourself, then tell the head the result. Keep the review gate OFF.

## Next steps (in order)
1. Collect and commit the in-flight research docs; review them (opus/high QA where needed).
2. Finish E3/E4 (save timing in dungeon/battle on fresh slot) -> write `docs/research/save-timing-experiment.md`; decide battle-state reading (ADR follow-up 15).
3. Get user decisions above (at least ADR 0001 approval).
4. Phase 1: Rust harness switch, workspace skeleton, port schema, i18n scaffolding, ML PoC (top risk, includes benchmark B3), `dd-save`, `dd-data`.
5. Start `dd-sim` design doc (follow-up 11), pulled forward per the speed-up research.
6. Later: E5/E6 (display, input) experiments only when the user allows them.

## How to resume
1. Read this file. 2. Read `docs/roadmap.md`. 3. Run `git log -10` and `git status`. Then read `CLAUDE.md` rules, and the ADR/design only for the area you work on. Update this file before ending the session.
