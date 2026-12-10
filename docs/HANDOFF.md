# HANDOFF - read this first when resuming

Last updated: 2026-12-10 (HUD/overlay v0, `dd-ui`). Rule: update at the end of every work session and after every significant decision/commit; keep under ~150 lines. Placeholders: `<ID>` = Steam ID, `<PC>` = PC name, `<user>` = Windows user name (never write the real values in the repo).
Tags: [confirmed] seen in a primary source or the user's files, [reported] stated in session reports but not yet written to a research doc, [proposed] awaiting user approval.

## Goal
DD-Advisor: an AI that reads, advises on, and can also play Darkest Dungeon 1 (Steam) end to end; final goal is clearing the game. Advice mode and auto-play share one decision pipeline. See `docs/design.md`, `docs/roadmap.md`.

## Roles
- Head (the user's session) only manages and delegates; it does not do the work itself. It hires agents with explicit model/effort (table in `CLAUDE.md`).
- `team-lead` (sonnet/high) can hire researcher, implementer, qa-reviewer, harness-manager. Other roles cannot hire.
- A harness/optimization team exists (harness-manager + `harness-maintenance` skill); harness changes are logged in `docs/harness-changelog.md`; meaning changes need head/user approval.

## Decisions so far
- Single language Rust for everything: ADR 0001 **accepted** 2026-12-09 (rev 2) after the verification in `docs/research/language-verification.md` (crates.io/docs.rs/GitHub checks, published benchmarks only, reuse inventory). Python/Java are not product or dev-comparison dependencies.
- Reuse first: adopt/vendor/ideas-only/write per the reuse inventory; vendor the ddsavelib decoder (MIT OR Apache-2.0) into `dd-save`; write Steam path detection ourselves (steamlocate pulls assembly on Windows); write masked PPO on burn 0.22 (burn-rl has interfaces, no PPO).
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
- Repo `/home/claude/dd-advisor`, remote `publish` = `hawksung1/darkest-ai`; pushed to `main` with `git -c push.negotiate=true push publish HEAD:refs/heads/main` when the head asks (worked 2026-12-10, up to 3ace9fc).

## State of the code
- Rust cargo workspace (`crates/`: dd-core, dd-data, dd-save, ddsavelib (vendored), dd-sim, dd-brain, dd-train, dd-app); Python skeleton removed; `dd-core` holds the ported schema + `enforce_legal` with tests. Checks `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` pass locally (Linux). CI (`.github/workflows/ci.yml`, also `workflow_dispatch`) runs them on ubuntu + windows and uploads release tools as artifact `windows-tools` (14 days).
- Not verified: any Windows build (sandbox proxy blocks the Windows std); first `windows-latest` CI run or a build on the user's PC closes it. No own performance numbers yet (user: use published benchmarks; own numbers come from the ML PoC on the user's PC).
- `dd-data` (2026-12-10): `load_dir(path) -> GameData` parses hero/monster `.info.darkest`, effects, buffs, quirks, traits, monster brains and `shared/rules.json` (base + `dlc/`), with a `LoadReport` (file:line:col issues, unknown fields/records) and `GameData::dangling_references()`. Sources and open assumptions: `docs/research/darkest-format.md`. Built only from docs, third-party repos and synthetic fixtures, **not yet run on the real install**; deps (`serde_json`, `thiserror`) are declared in the crate, not the workspace table.
- `dd-sim` v0 (2026-12-10, commits 199e144, 61f34e4, 3ff5c70): design `docs/design/dd-sim.md` (state layout, RNG consumption contract, resolution rules, fidelity ledger M/A/X per mechanic). Copy-able fixed-size `BattleState`, in-crate PCG32 (3 streams per env), data-driven content from `GameData` (unsupported mechanics reported; strict scenarios reject them), 22-action mask shared with the `dd_core::Action` mapping, obs/reward traits, closed-form action previews, scripted + random policies, Rayon `BatchEnv`. Tests: determinism (same seed, 1 vs 4 threads), invariants over random play, zero allocations per step, fixture install. Only synthetic/fixture content so far; **not yet run on the real install**; no throughput numbers (run `cargo run --release -p dd-sim --example sim_throughput` on the user's PC for B1). Big gaps (ledger X rows): affliction behaviour, stall penalty, torchlight, trinkets/quirks, stealth/shuffle/capture, modes/DLC, heal crits, conditional skill bonuses. QA fixes (2026-12-10, commit ef2fd5a): strict mode covers summons/corpses/monster ripostes/missing `rules.json` keys (allow-list `Content::allowed_missing_rules`) and absent data values; virtue break at 200 (no heart attack); riposte not by stunned units nor vs zero-damage attacks, resolved before on-hit effects; durations tick at the owner's turn start (switch); rounding/min damage are switches [unverified]; retreat per scenario; `BatchEnv::final_obs`, `EnvSlot::stalled`, public `sim::targets`/`action_targets` (dd-brain 7 requests done; dd-brain still mirrors targets and does not read `final_obs` yet). Still [unverified]: heart-attack stress 150, rounding, prot cap, tie rule, duration timing, riposte order vs stun; M-5 (inline stat buffs) and M-7 (hero level) open.
- `dd-brain` / `dd-train` v0 (2026-12-10, commits 36b4540, 7feb3fb; design `docs/design/dd-brain.md`, proposed D-033..D-035): combat `Brain` trait (22 probs + value; out only via `decide`/`ranked_actions` -> `enforce_legal`), heuristic `RuleBrain` (teacher + fallback), `FeatureEncoder` (464 f32 incl. per-action hit/damage/kill/stun/heal), burn 0.22.1 `flex` policy/value MLP behind feature `model` (dd-app builds no burn). `dd-train` bin: BC + DAgger, masked PPO (GAE, entropy, decaying kickstarting), paired-seed eval vs rule Brain, atomic checkpoints, `--threads/--nice/--pause-when-active` (stub monitor). Tests prove the toy optimum, mask invariants, BC loss drop, checkpoint round trip, determinism. **Not measured**: any speed (user runs B3/B4/B7 with `cargo run --release -p dd-train -- train ...`); not shown to beat the rule Brain; synthetic scenarios only; Windows build of `--nice` unverified. Requests to dd-sim owners: `docs/design/dd-brain.md` 7.
- HUD/overlay v0 (2026-12-10, design `docs/design/dd-hud.md`, proposed D-036..D-039, D-050): new crate `dd-ui` = `HudModel` (catalog messages, `None` -> "n/a"), normalized-anchor layout (scale by client height, min scale per DPI, panel in a corner), tiny-skia + fontdue software raster (embedded Inter 4.0, OFL, provenance in `crates/dd-ui/assets/fonts/`), Fluent catalogs (en source, ko stub, per-key fallback), display math (mode guess, aspect class, multi-monitor), calibration fit, hotkey defaults as data, ConfirmGate/EmergencyStop interfaces (no Actuator), Win32 layer (`windows-sys`; layered + transparent + topmost + noactivate + toolwindow, `UpdateLayeredWindow`, follows a window's client rect, per-monitor DPI v2, excluded from capture). `dd-app` got a lib (`advice::combat_model`: rule Brain via `ranked_actions` -> rows, anchors, fight P(win) from sim rollouts, uncalibrated) and bin `dd-hud-demo` (PNG on any OS; Windows overlay for 10 s, `--follow-title`). Golden images at 1280x720, 1920x1080, 2560x1080, 3840x2160. Win32 code is only type-checked on Linux (`--features dd-ui/win32-typecheck,dd-app/win32-typecheck`, also a CI step) and compiled by CI windows; **its behaviour is unverified**. Highlight anchors are placeholders (untrusted); companion window, hotkey registration, panel move and calibration from recognition are not built.
- **Pending user actions**: (0) run `dd-hud-demo.exe` from the CI artifact per `docs/windows-verification.md` 4 (click-through, focus, follow the game window in windowed/borderless/fullscreen) and paste back its summary; (1) run the Windows tools from the CI artifact `windows-tools` following `docs/windows-verification.md` (`dd-data-check` on the game dir, then `dd-data-check --probe` and send back its PASTE-BACK SUMMARY plus the tooltip comparison for the `.move`/`?` lines; `dd-save-dump` on a copy of a save, optionally the junction check 3b) and send back the printed summaries; (2) install the Codex plugin (see below). For dd-data: every error or unknown key is a parser fix. Steam path detection is not in `dd-data` (default dir is `DD_GAME_DIR` or the F: path).

## In-flight work (check `git status` / `git log` for results)
- Training-speedup research agent: `docs/research/training-speedup.md` (file exists, uncommitted at last check).
- Prior-art/data-sources agent: `docs/research/prior-art-and-data-sources.md` (not present yet).
- Uncommitted edit to `docs/roadmap.md` by another agent at last check.
- Commits up to 3ace9fc are on `publish/main`.

## Pending user decisions (`docs/adr/0001...` section 6, `docs/design.md` section 8)
0. **Rule 1 and live save reads (review M-9)**: rule 1 says "open saves only as copies", but `SaveFolder::load` / `Document::read` open the live `persist.*.json` read-only. On Windows Rust opens with share read/write/delete, so our handle does not block the game's replace-by-rename; if the game held its save with an exclusive share mode, its write could fail for the few milliseconds our handle is open [guess]. Question for the head/user: (a) keep rule 1 and copy first (still a brief read of the live file, into the tool's own folder), or (b) amend rule 1 to "read-only handles, held briefly" and add a sharing-violation check to experiments E3/E4. Live reads stay as they are and no copy feature is implemented until decided (a copy feature would also belong in a separate component, not the read-only crate).
1. (Done 2026-12-09: ADR 0001 accepted.)
2. Confirm the one-language reading (ADR 1.1) in detail if desired: OS APIs count as OS use; shipped exe has no bundled C/C++; ONNX Runtime/LibTorch/LLVM/GLFW excluded.
3. burn `cpu` backend (vendors LLVM/MLIR): dev-only exception for `dd-train` if much faster, or `flex` only (default).
4. Optional LLM: local localhost server only, or none.
5. Clear-goal scope: DLC inclusion and difficulty (Radiant/Darkest/Stygian).
6. ConfirmGate: how far irreversible actions may run without confirmation (default: confirm required).
7. Consent to collect advice-mode play logs (local only).
8. HUD hotkeys: the head's set (`Ctrl+Shift+H/S/A/O` = toggle/settings/assist-mode cycle/move panel) conflicts with design 11.6 (S = single step, O = settings); pick one (D-039, `docs/design/dd-hud.md` 6). Graphics setups the user can test; optional "make borderless" helper.
9. If both burn and P1b fail in the PoC: P2 (training-only Python) or P3 (rules + search).

## Codex plugin (optional cost saver)
- Status: not installed / not verified. Policy and setup: `CLAUDE.md` "Codex routing", `docs/codex-integration.md`. Until verified, use Claude agents only.
- Pending user action (also listed above): install the plugin (`/plugin marketplace add openai/codex-plugin-cc`, `/plugin install codex@openai-codex`, `/reload-plugins`), run `/codex:setup`, run `codex login` yourself, then tell the head the result. Keep the review gate OFF.

## Next steps (in order)
1. Collect and commit the in-flight research docs; review them (opus/high QA where needed).
2. Finish E3/E4 (save timing in dungeon/battle on fresh slot) -> write `docs/research/save-timing-experiment.md`; decide battle-state reading (ADR follow-up 15).
3. Get user decisions above (at least ADR 0001 approval).
4. Phase 1 (harness switch + workspace skeleton done): i18n scaffolding (fluent-bundle), ML PoC on the user's desktop (top risk, B3/B4/B7), `dd-save` (vendor ddsavelib, fix 3 unknown fields, 75 fixtures), `dd-data`, Steam path detection.
5. `dd-sim`: run `dd-data-check` + a strict compile of first-dungeon fights on the real install and fix what it reports; QA review of `dd-sim` v0 (opus/high, not self-review); then mechanic oracles vs real logs (ledger rows), rule Brain in the sim.
6. Later: E5/E6 (display, input) experiments only when the user allows them.

## How to resume
1. Read this file. 2. Read `docs/roadmap.md`. 3. Run `git log -10` and `git status`. Then read `CLAUDE.md` rules, and the ADR/design only for the area you work on. Update this file before ending the session.
- 2026-12-10: git history was rewritten to redact the PC device name (replaced with `<PC>`); the pre-rewrite history is kept on local branch `backup-before-redaction`.
- 2026-12-10 `dd-save` done on Linux: `crates/ddsavelib` is the vendored upstream decoder (repo head b5223a4, stable Rust with no patch needed; 81/81 upstream fixtures decode, vs 78/81 for the crates.io 0.1.1 tarball; hardening and additions listed in its `PROVENANCE.md`); `dd-save` has the dynamic tree, views (raid/roster/map/estate/game), own Steam detection (profile_0 refused by default), a notify watcher and `dd-save-dump <file>` (redacted summary). Fixtures: `crates/dd-save/tests/fixtures/upstream` (MIT, attributed).
- 2026-12-10 review fixes (dd-save, dd-data): `ProfileSelector::select/open` and `selectable` judge the resolved path (canonicalize, symlink/junction, case, trailing dots/spaces/`:stream`, UNC and `\\?\` forms, unresolvable = refused) and `SaveFolder` re-checks on every `list`/`load`/watch start; `ProfileDir` fields are private (`ProfileDir::new` validates name vs id). The watcher returns notify errors (`WatchError::Backend`) and rescan/overflow notices (`WatchError::EventsLost`) from `next_changes` instead of dropping them. `dd-save-dump`: banner says what is really excluded, Steam-id-like digit runs are never echoed, caught decoder panics print nothing, the word-level redaction test is real. `dd-data-check --probe [--summary-only]` (module `probe`) gives a PASS/UNKNOWN verdict per guessed semantic plus a redacted paste-back summary (table in `docs/research/darkest-format.md`). Linux-tested only; the Windows junction case is step 3b of `docs/windows-verification.md`. Not done: `clippy.toml` disallowed-methods tripwire (review m-13), TOCTOU between check and open inside one `load` call.
- Still unverified: any Windows build (`steam/registry.rs` was only type-checked on Linux), the user's build 25688 saves (ask the user to run `dd-save-dump` on a copy of their `persist.*.json`), and battle-time write timing and `currentturn` meaning (E3/E4). `windows-sys` (not `windows`) is used for the registry, see root `Cargo.toml`.
