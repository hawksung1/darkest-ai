# Changelog

All notable changes are recorded here. Format: [Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions follow semver (`0.y.z` until the first playable release, see `docs/releasing.md`). Decisions behind the changes: `docs/decision-log.md`.

## [Unreleased]

### Added
- Cargo workspace in Rust (D-020) with crates `dd-core` (Observation/Action schema, `enforce_legal` legal-action filter), `dd-data` (read-only game data parser, `dd-data-check` incl. `--probe`), `dd-save` (read-only DSON/plain-JSON save parser, Steam detection, watcher, `dd-save-dump`), vendored `ddsavelib` decoder (D-022), `dd-sim` (data-driven combat simulator, strict mode, PCG32 RNG, Rayon batches; D-030..D-032), `dd-brain` (Brain trait, rule Brain, feature encoder, burn policy net; D-033, D-034), `dd-train` (masked PPO, BC/DAgger, checkpoints; D-035), `dd-ui` (HUD model, software renderer, Fluent i18n, Win32 click-through overlay) and `dd-app` (`dd-advisor`, `dd-hud-demo`).
- `BattleSnapshot` view and tutorial/run context in `dd-save`; plain-text JSON saves (upgrades, loading screen) are read.
- English message catalog with Fluent keys for all HUD strings (D-010).
- Windows CI job builds `dd-advisor`, `dd-hud-demo`, `dd-data-check`, `dd-save-dump` and uploads the `windows-tools` artifact.
- Git flow (`main`/`develop`/`feature/*`), PR template, `CHANGELOG.md`, release workflow and docs (`docs/git-workflow.md`, `docs/releasing.md`; D-045).

### Changed
- Harness moved from Python to Rust/cargo (D-044); working language is English (D-040).
- `dd-data` parser fixed against 400 real game files (101 errors to 0; `--strict` passes).
- HUD review fixes (QA M-1..M-8); hotkey design D-039 revised (proposed, pending user).

### Security
- Profile guard: `profile_0` (the real campaign) is refused by default, judged on resolved paths (symlinks, junctions, UNC, trailing dots, alternate streams) and re-checked on every load and watch start.
- `dd-save-dump` redacts Steam-id-like digit runs and prints nothing from caught decoder panics.
- Independent safety-gate review of ConfirmGate/EmergencyStop/Actuator recorded; auto-play input stays "no-go" (D-050) until fixed and re-reviewed.

### Known limitations
- No Windows run has been verified yet; battle-time save timing (E3/E4) and the real-game `dd-sim` compile of the first-dungeon fights (0 of 48) are open. See `docs/HANDOFF.md`.
