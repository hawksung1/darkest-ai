# Changelog

All notable changes are recorded here. Format: [Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions follow semver (`0.y.z` until the first playable release, see `docs/releasing.md`). Decisions behind the changes: `docs/decision-log.md`.

## [Unreleased]

### Added
- Combat item use (D-071/D-075, PR #51): `use_item{id, slot}` action, dd-sim action space 30 (checkpoints trained on the 22-action layout and on the old observation do not load; `OBS_DIM` 640 with a torch level and unknown bit), torch item (+25 light) through the light model, inventory read from the save, HUD label and note. An item does not end the hero's turn (`SimRules::item_ends_turn = false`, user-stated, not yet measured; experiment E-ITEM). Other items are excluded and listed in the log. The `state_hash` of a real save changes with this build (inventory is part of it); it is only compared within a run.
- Popup first-start anchor (D-076, accepted; default OFF behind the advisor flag `--popup-first-start`; PR pending security review): a popup already up when no battle was played may be closed once per advisor run when the single Darkest process has been writing `profile_1` (raid file newer than the process start and <= 30 min old), every other slot is quiet since the game process start, and the popup was stable for 15 heartbeats (30 s). Heartbeat `popup_anchor_kind` and `popup_first_start_*`; `POPUP_INTENT ... anchor=`; blocker `game_process_changed` renamed `game_identity_unconfirmed`. The head enables it only after the profile-switch experiment (E7): a compiled-in latch (`POPUP_FIRST_START_LATCH`, false) makes the flag inert until then; one click per GAME process; only for a popup up before any play (a battle anchor or any `POPUP_DONE` closes the path).
- Dungeon walking v0 (D-074, proposed; PR #48): `WalkSnapshot` save view, pure walk planner, walk percent badges on unverified anchors (never drawn), heartbeat `walk_*` fields and a closed helper gate skeleton. No click path; needs the live measurements in `docs/design/dungeon-walk.md` 6.
- README rewritten as a Windows player guide (install, start, flags checked against the code, save slot, STOP file, troubleshooting, honest status). `scripts/package-windows.ps1` builds the release zip (adds README, LICENSE files, third-party notices, font and decoder licenses; allowlist keeps game assets out; prints SHA-256 into the CI log); `release.yml` uses it and `ci.yml` runs it as a dry run (artifact `windows-release-zip`).
- Advice mode: second acting-hero signal (skill-bar portrait learned during the run), explicit "unsure" state that falls back to the save, screen actor timeline in the log, per-hero HP lost and death rate, precompute on a worker thread.

### Changed
- PC helpers (D-067, expires 2026-12-26): on the D-064 first-click path the raid-write-after-previous-action check counts only actions since the verified advisor process started (its OS start time also bounds the first click); a click an earlier run sent and the game ignored no longer blocks a new run. Restart loop: another run's first click needs a raid write after the previous first-click action, at most 3 first clicks per hour; `battle_seen_ms` outside [process start, now] is refused. Clarification: of the D-067 row's "fresh advice record", only "an advice record of this advisor process" is enforced (no age limit; see the pc-helpers README).
- PC helpers (D-066, expires 2026-12-26): one retry after a click the game ignored (selection or info click, battle state unchanged for 2 s, identity proven before), at most once per raid write; the advisor heartbeat carries `state_sig` / `state_sig_since_ms` and the `INTENT` line `slot_live`, `agree`, `sig`, `retry`.

### Fixed
- Advice mode: monster max HP follows the profile's campaign mode (`persist.game` `game_mode`): on `bloodmoon` / `new_game_plus` the data value x (1 + `new_game_plus_monster_max_hp_modifier` of the mode layer, 0.2), as the live run showed (15 in the data, 18 in the game); used in the simulator state and the screen-vs-save check. Unknown modes keep the data value and are listed in `omitted`.
- Screen reader: a gold skill frame is read as the selected skill only when it is the only coloured frame on the skill bar; gold, green and cyan frames on several buttons (live run 2026-12-13, no skill selected) give `selected_slot: "unknown"` and the advice starts with the skill (`choose_command`) instead of a target-only click.
- Advice mode: hero maximum HP now includes the max HP multipliers of the hero's quirks and diseases (game data) and the save's own `max_hp` buffs, instead of the armour value alone (crusader 33 instead of the game's 40); the simulator, the brain's observation and the screen-vs-save / first-click party check use the same maximum. Trinkets are not resolved yet and are reported in `omitted`.
- Advice mode: afflictions and virtues the heroes already have (roster `affliction_type_id` / `virtue_type_id`, trait library) now count: max HP (every affliction -10 %), their other modelled stats for the whole battle, and the afflicted/virtuous flags; unmodelled trait buffs and affliction act-outs are listed in `omitted`. The quirk rule `no_trinkets` is evaluated from the equipped trinkets. Correction: the live crusader's 40 max HP came from the `natural` quirk (+20 % without trinkets), not from a district buff plus `tough` as first read; the highwayman's and plague doctor's lower maxima came from `fearful`.
- Screen reader: dark floor next to the hero HP bars was read as an empty bar (ranks shifted by one in an ambush layout).
- Review follow-ups: memory signature re-find keeps only the latest signature per hero of the running build, one walk, 20 s cap; frame dumps limited (300 frames, own battle frames only, out-dir in a work tree only under `logs`); `allow_profile_0` test-only.

- Cargo workspace in Rust (D-020) with crates `dd-core` (Observation/Action schema, `enforce_legal` legal-action filter), `dd-data` (read-only game data parser, `dd-data-check` incl. `--probe`), `dd-save` (read-only DSON/plain-JSON save parser, Steam detection, watcher, `dd-save-dump`), vendored `ddsavelib` decoder (D-022), `dd-sim` (data-driven combat simulator, strict mode, PCG32 RNG, Rayon batches; D-030..D-032), `dd-brain` (Brain trait, rule Brain, feature encoder, burn policy net; D-033, D-034), `dd-train` (masked PPO, BC/DAgger, checkpoints; D-035), `dd-ui` (HUD model, software renderer, Fluent i18n, Win32 click-through overlay) and `dd-app` (`dd-advisor`, `dd-hud-demo`).
- `BattleSnapshot` view and tutorial/run context in `dd-save`; plain-text JSON saves (upgrades, loading screen) are read.
- English message catalog with Fluent keys for all HUD strings (D-010).
- Windows CI job builds `dd-advisor`, `dd-hud-demo`, `dd-data-check`, `dd-save-dump` and uploads the `windows-tools` artifact.
- Git flow (`main`/`develop`/`feature/*`), PR template, `CHANGELOG.md`, release workflow and docs (`docs/git-workflow.md`, `docs/releasing.md`; D-045).

### Added (advice mode, PR #8)
- `dd-advisor advise`: read-only advice from a spare save slot (never `profile_0`), `--overlay` HUD over the game window, `--once` for save copies, per-decision `advice.jsonl` and PNG frames (D-052).
- Screen reader as the fast live source (GDI capture + pixel probes, no memory reading) fused with the save, screen-vs-save validation log (D-056, proposed).
- HUD: badges on the top-3 clickables per click step (choose skill / choose target), plan line, clickable registry per screen context, measured 1280x720 layout (D-055); every number is P(win | action), headline = best badge.
- CI prints SHA-256 of the Windows tools.

### Changed
- CLAUDE.md rule 1: live read-only reads of spare slots and local play logs allowed (D-052).
- Overlay stays over the game when it loses focus; hides only when minimized/closed.
- Harness moved from Python to Rust/cargo (D-044); working language is English (D-040).
- `dd-data` parser fixed against 400 real game files (101 errors to 0; `--strict` passes).
- HUD review fixes (QA M-1..M-8); hotkey design D-039 revised (proposed, pending user).

### Security
- Profile guard: `profile_0` (the real campaign) is refused by default, judged on resolved paths (symlinks, junctions, UNC, trailing dots, alternate streams) and re-checked on every load and watch start.
- `dd-save-dump` redacts Steam-id-like digit runs and prints nothing from caught decoder panics.
- Independent safety-gate review of ConfirmGate/EmergencyStop/Actuator recorded; auto-play input stays "no-go" (D-050) until fixed and re-reviewed.

### Known limitations
- No Windows run has been verified yet; battle-time save timing (E3/E4) and the real-game `dd-sim` compile of the first-dungeon fights (0 of 48) are open. See `docs/HANDOFF.md`.
