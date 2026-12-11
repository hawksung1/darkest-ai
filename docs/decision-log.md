# Decision log

One row per decision, newest last within each group. Details stay in the source doc. Status: `proposed`, `accepted`, `rejected`, `superseded`. Procedure: `.claude/skills/docs-upkeep`. Seeded 2026-12-09 from `docs/design.md`, `docs/adr/0001-language-and-architecture.md`, and `docs/harness-changelog.md`.

## Product decisions (source: docs/design.md section 0.1)
| ID | Date | Decision | Status | Approver | Source |
|---|---|---|---|---|---|
| D-001 | 2026-12-09 | U1: target is DD1 via Steam, unmodified, Windows | accepted | user | design.md 0.1 |
| D-002 | 2026-12-09 | U2: lightest, most optimized language (Rust, see D-020) | accepted | user | design.md 0.1; ADR 0001 |
| D-003 | 2026-12-09 | U3: auto-play covers the whole game; final goal is to finish the game | accepted | user | design.md 0.1 |
| D-004 | 2026-12-09 | U4: both advice mode and auto-play mode | accepted | user | design.md 0.1 |
| D-005 | 2026-12-09 | U5: other people must be able to install and use it | accepted | user | design.md 0.1 |
| D-006 | 2026-12-09 | U6: local inference by default; no API calls; LLM optional and off | accepted | user | design.md 0.1 |
| D-007 | 2026-12-09 | U7: weak local GPU, so CPU-first training with small models | accepted | user | design.md 0.1 |
| D-008 | 2026-12-09 | U8: data priority simulator self-play > own play logs > video extraction | accepted | user | design.md 0.1 |
| D-009 | 2026-12-09 | U9: one language for the whole project, no other runtime | accepted | user | design.md 0.1 |
| D-010 | 2026-12-09 | U10: English working language; i18n set up from day one | accepted | user | design.md 0.1; harness-changelog.md |
| D-011 | 2026-12-09 | U11: read-only toward game files and saves | accepted | user | design.md 0.1; CLAUDE.md rule 1 |
| D-012 | 2026-12-09 | U12: UI works like spire-advisor's (ranked box, win probability, highlights, hotkeys) | accepted | user (via head) | design.md 0.1, section 11 |
| D-013 | 2026-12-09 | U13: support many graphics setups (windowed/borderless/fullscreen, up to 4K) | accepted | user (via head) | design.md 0.1, 11.3-11.5 |

## Architecture decisions (source: ADR 0001, accepted 2026-12-09 rev 2)
| ID | Date | Decision | Status | Approver | Source |
|---|---|---|---|---|---|
| D-020 | 2026-12-09 | Rust as the single language, Windows x64, single process (verified: research/language-verification.md) | accepted | user (via head) | ADR 0001 section 3 |
| D-021 | 2026-12-09 | burn 0.22 for training and inference; pure-Rust `flex` backend; masked PPO written by us on burn (burn-rl has no PPO) | accepted | user (via head) | ADR 0001 2.3-2.4, 3 |
| D-022 | 2026-12-09 | Read-only DSON parser in stable Rust by vendoring and patching the ddsavelib decoder (MIT OR Apache-2.0); no Java tool | accepted | user (via head) | ADR 0001 3, 3.1 |
| D-023 | 2026-12-09 | Win32 layered window overlay; Windows Graphics Capture (windows-capture); SendInput; RegisterHotKey plus hooks | accepted (subject to E5/E6) | user (via head) | ADR 0001 4.3, 5 |
| D-024 | 2026-12-09 | burn `cpu` backend (pulls LLVM, cmake, aws-lc) only as a dev-only exception, needs user confirmation; default `flex` only | proposed (exception not requested) | pending user | ADR 0001 1.1 |
| D-025 | 2026-12-09 | Second stop key `Ctrl+Shift+Backspace` (provisional), to be checked by experiment E6 | proposed | pending user | ADR 0001 4.1 |
| D-026 | 2026-12-09 | Battle-state reading (saves only vs saves plus screen) decided after the save-timing experiment | proposed (deferred) | pending experiment results | ADR 0001 4.6, follow-up 15; design.md section 2 |
| D-027 | 2026-12-09 | Reuse first: adopt/vendor/ideas-only/write per the reuse inventory; unlicensed repos are ideas-only | accepted | user (via head) | research/language-verification.md 5 |
| D-028 | 2026-12-09 | Steam/install path detection written in-house (steamlocate pulls `psm` assembly on Windows) | accepted | head | research/language-verification.md 3; ADR 0001 follow-up 6 |
| D-029 | 2026-12-09 | Hand-written fused MLP (matrixmultiply) kept as the P1b fallback; speed vs burn to be measured in the ML PoC on the user's PC | accepted | head | research/language-verification.md 2 |
| D-030 | 2026-12-10 | `dd-sim` RNG is an in-crate PCG32 (same algorithm as `rand_pcg::Pcg32`, reference-vector test) instead of the `rand_pcg` crate, so output never changes with a dependency update | proposed | pending head | design/dd-sim.md 3 |
| D-031 | 2026-12-10 | `dd-sim` scenarios touching unmodelled mechanics are rejected in strict mode (default) instead of approximated; fallback rule numbers are named `SimRules` fields, data keys override them. Revised 2026-12-10 after QA B-1/M-4: the check covers summons (transitively), corpse HP, monster ripostes, absent data values and missing `rules.json` keys (allow-list `Content::allowed_missing_rules`); QA recommended accept after B-1 | proposed | pending head | design/dd-sim.md 1, 5, 8, 11 |
| D-032 | 2026-12-10 | Fixed 22-action combat encoding (4 skills x 4 targets, move to rank 1-4, pass, retreat) with one mask function that also builds the `dd_core` legal list. Amended 2026-12-10 (QA M-12): retreat is a per-scenario flag (`Scenario::allow_retreat`); no combat-item action in v0 (explicit non-goal; items would be appended at 22+ with a policy-head resize); size-2 targets map to two indices on purpose | proposed | pending head | design/dd-sim.md 6 |
| D-033 | 2026-12-10 | burn pinned `=0.22.1`, `flex` only: dd-brain feature `model` = `std,flex` (inference, off by default so dd-app builds no burn), dd-train adds `autodiff,optim,rayon,simd`; P1b fused MLP left as a stub because burn worked | proposed | pending head | design/dd-brain.md 1 |
| D-034 | 2026-12-10 | Combat `Brain` trait over sim state returns 22 action probabilities + value; outputs leave only through `decide` (mask) or `ranked_actions` (`enforce_legal`) | proposed | pending head | design/dd-brain.md 1, 3 |
| D-035 | 2026-12-10 | Training stages: BC + DAgger from the rule Brain, then masked PPO with a decaying kickstarting term; single-file atomic checkpoints with optimizer state | proposed | pending head | design/dd-brain.md 4 |
| D-036 | 2026-12-10 | HUD renderer: platform-neutral `HudModel` -> normalized-anchor layout (scale by client height, min scale per DPI) -> tiny-skia + fontdue software raster -> one click-through, non-activating, topmost layered window (`UpdateLayeredWindow`) over the game's client rect, polled at 100 ms; no GPU. New crate `dd-ui`; Win32 through `windows-sys` 0.61 (already in the graph, type-checks on Linux) instead of the `windows` crate | proposed | pending head | design/dd-hud.md 1-2, 9 |
| D-037 | 2026-12-10 | Highlights drawn only from calibrated (trusted) anchor sets; uncalibrated positions only in the demo, labeled on screen | proposed | pending head | design/dd-hud.md 4 |
| D-038 | 2026-12-10 | i18n with fluent-bundle 0.16: English source catalog compiled in, per-key fallback locale -> en -> key, Korean stub; embedded font Inter 4.0 (OFL-1.1) plus run-time fallback fonts (Windows Malgun Gothic for Hangul, never shipped) | proposed | pending head | design/dd-hud.md 7 |
| D-039 | 2026-12-10 | HUD hotkey defaults (revised after QA M-8): `Ctrl+Shift+H` toggle, `Ctrl+Shift+A` assist-mode cycle (entering Auto needs Confirm), `Ctrl+Shift+Enter` confirm (the only key that causes input), `Ctrl+Shift+K` settings, `Ctrl+Shift+P` move panel (S/O dropped: AMD Software defaults); non-stop chords registered only while DD1 is in the foreground; emergency stop `Pause` under every modifier combination, `Ctrl+Break`, `Ctrl+Shift+Backspace`, never reassignable; failed stop/Confirm registration keeps single step and auto off. Supersedes the head set `H/S/A/O` and design.md 11.6's "S = run top action once". Data and docs only | proposed, pending user | pending user | design/dd-hud.md 6; design.md 11.6; reviews/2026-12-10-hud-review.md 3 |
| D-050 | 2026-12-10 | ConfirmGate/emergency-stop interfaces in `dd_ui::control`, revised after QA M-7: one process-wide stop with epoch latch and two-step user reset capability, gate-owned mode (any trigger drops to Advice), fail-closed preconditions, irreversible-kind floor, confirmation requests bound to the shown action + state version + stop epoch with expiry and single use, unforgeable single-use permits, `Actuator` trait with `release_all_held` called on every exit path. No input is sent anywhere | proposed | pending head; reviewed 2026-12-11 (opus/high): no-go for any Actuator until blockers B-1..B-6 are fixed and re-reviewed | design/dd-hud.md 8; reviews/2026-12-10-hud-review.md; reviews/2026-12-11-safety-gate-review.md |
| D-051 | 2026-12-11 | `dd-sim` models the mechanics real first-dungeon fights need (conditional attack bonuses, stat-key buffs, crit/heal received, resistance buffs, torch level, horror, `-1` durations, diseases, life links, weighted summons, extra targets, kill/untag/clear-guard), each from data with documented fallbacks as `SimRules` switches (`default_buff_duration` 3, `absent_effect_chance` 100%, `negative_duration_is_battle`, `life_link`); turning a switch off restores the strict rejection. Strict compile of the level-1 crypts/weald/warrens/cove fights: 0 -> 169 of 181 in the first run, **161 of 181 after the QA review fixes** (commit dcf5d0f; no boss fight compiles). Torchlight band modifiers come from `rules.json` `darkness.range_table` [data; units unverified] and apply when the torch is known (the first version wrongly said "no data"). Unmodelled monster records are strict reasons | proposed | pending head (after re-review of the fixes) | design/dd-sim.md 5.1, 11, 11.1 |

## Harness decisions (source: docs/harness-changelog.md)
| ID | Date | Decision | Status | Approver | Source |
|---|---|---|---|---|---|
| D-040 | 2026-12-09 | Working language switched to English with i18n policy | accepted | user | harness-changelog.md |
| D-041 | 2026-12-09 | Review proposals A-E (approval flow, perform-directly limits, team-lead role, rule 5 scope, researcher Edit) | accepted | user | harness-changelog.md |
| D-042 | 2026-12-09 | team-lead hires only researcher, implementer, qa-reviewer, harness-manager; criteria table kept only in CLAUDE.md; run-checks pip command fixed | accepted | head | harness-changelog.md |
| D-043 | 2026-12-09 | Documentation team (docs-lead, scribe, docs-upkeep skill) added | accepted | user (via head request) | harness-changelog.md |
| D-044 | 2026-12-09 | Harness switched to cargo (fmt/clippy/test, Windows CI, rule 5 crates.io exception); Python skeleton removed | accepted | user (via head) | harness-changelog.md |
