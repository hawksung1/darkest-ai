# HANDOFF - read this first when resuming

Last updated: 2026-12-14 (A6 camp logic added on `feature/camp-logic`). Rule: update at the end of every work session and after every significant decision/commit; keep under ~150 lines. Older state (2026-12-12 and earlier, full detail) is in `docs/archive/HANDOFF-2026-12-12.md`.
Placeholders: `<ID>` = Steam ID, `<PC>` = PC name, `<user>` = Windows user name, `<Steam>` = Steam install (never write real values in the repo).
Tags: [confirmed] seen in a primary source or the user's files, [reported] stated in session reports, [unverified] not measured or not run, [proposed] awaiting user approval.

## Goal
DD-Advisor: an AI that reads, advises on, and can also play Darkest Dungeon 1 (Steam) end to end; final goal is clearing the hardest mode with all story DLCs (D-057). Advice mode and auto-play share one decision pipeline (D-070). See `docs/design.md`, `docs/roadmap.md`, `CLAUDE.md`.

## What works now (2026-12-14, all on `develop`; checks green in CI; behaviour on the user's PC only where stated)
- Advice mode (PR #8, #12 and follow-ups): `dd-advisor advise --save-dir <spare slot> [--overlay]` reads a spare slot live, read-only, plus a screen reader, and shows ranked actions with click badges. Live on the PC: agreement 7/10, advice 0.2-0.7 s after the save write, click-to-next-hero advice 3.1-12 s (bounded by the game) [`docs/research/advice-mode-playtest.md`].
- HUD numbers (D-068, design PR #37, phase 1 PR #46): percent per action = P(this is the best press) from paired rollouts, whole percents summing to 100, combat utility `U = O - D - H - S`, headline "n/a" with an "uncalibrated" badge for expedition and campaign; weights and `eps` are placeholders [`docs/design/hud-scoring.md`].
- Combat item use (D-071/D-075, PR #51) and supplies from game data (D-077, PR #54): torch (+25 light) and effect-record supplies (bandage, antivenom, herbs, holy water, dog treats) in dd-sim; live, the torch and (PR #58, D-078) library-buff supplies such as holy water are offered when the heroes' buffs are readable from the save; cures stay excluded until experiment E-DOT confirms the bleed/blight entry numbers (`DOT_STAT_TYPES_CONFIRMED`), debuff clears and stat-key buffs (dog treats) stay excluded. Inventory anchors are `verified:false` in combat (no badge, no click).
- Simulator: trinkets and hero level (PR #44), mode overlays, camp meals, obstacles, stall, surprise (PR #45, not wired into dd-app/dd-brain; dd-app still scales HP itself, so do not use `ModeContent` there without removing that).
- Out-of-combat data loaders in dd-data: curios, traps, dungeons, campaign, loot, upgrades, inventory (PR #49; generic tables, schemas unmeasured) [`docs/research/outofcombat-formats.md`].
- Planner: `dd-plan` S0 typed skeleton only (PR #53, D-072 proposed, design `docs/design/planner.md` PR #43).
- Popup handling: the AI closes the measured tutorial popup's close X (D-073 accepted, PRs #42, #47, #50 badge fix). First-start anchor `--popup-first-start` (D-076, PR #52) is DEFAULT OFF and latched off in code (`POPUP_FIRST_START_LATCH` = false) until E7 is recorded and reviewed; no click was ever sent by it.
- Dungeon walk v0 (PR #48, D-074 proposed): pure planner and map snapshot, closed end to end; no click is possible until measurements M1-M7 are run on the PC (`docs/research/dungeon-walk-measurements.md`).
- Start-up slot binding (PR #38): design only (`docs/design/startup-slot-binding.md`, D-069 proposed); nothing implemented.
- Hero effects from the save (PR #58, D-078): buff matching ignores buff ids; bleed/blight reading stays gated off until E-DOT (`DOT_STAT_TYPES_CONFIRMED` = false).
- Rules batch-1 research (PR #59): `docs/research/rules-batch1-*.md` (second-hand, sourced; not yet in code).
- Affliction and virtue behaviour in `dd-sim` (A7a, branch `feature/affliction-sim`, D-080 proposed, **opus/high design review required before merge**): module `affliction.rs`, OFF by default (`SimRules::affliction.enabled`); onset pick by weight, turn-start act-outs, spacing, level-gap virtue chance, counters for everything not simulated; act-out ids are NOT known from the install (only the repo's invented fixture): run `dd-data-check` on the install and paste the new "Traits" section into `docs/research/a7a-affliction-virtue-facts.md`, then reconcile `affliction::ACT_OUT_IDS` (the gate; ids outside it are unsupported). Enable only after the census is pasted, the table reconciled and an act-out rate check recorded (D-080). Pre-enable TODO: affliction-on is in `no_alloc.rs` (single-env only). Not wired into dd-app (live builder must call `affliction::set_trait`).
- Validation harness (PR #61, A8): `dd-train validate --before F --after F`; synthetic content only, no dd-save adapter yet, never run on real saves.
- Prep logic, rule phase, partial (sprint-2 A3, `feature/prep-logic`; acceptance (1) needs the A2 rollouts, so A3 is not done): `dd-plan` `party.rs` (hero/party legality: treatment, level bracket, unread fields, required trinket class hook (`Some(vec![])` = none only from a sourced decision-log entry; unread blocks); ordered enumeration; trinket assignment from rated effects only), `provision.rs` (torch/food/extras per short/medium/long, never above the wallet, slot limit), `prep.rs` (quest x party x order scored by paired bootstrap over uncertain rule weights, whole percents summing to 100, entries labelled `source-plan-rule` + `uncalibrated`, `provision`/`embark` flagged for ConfirmGate). Input is a separate `PrepInput` (WorldView has no roster/quest details yet); no click path; expedition-sim scoring (A2) not wired; all weights, steps-per-length and policy numbers are unverified placeholders supplied by the caller.
- Town logic, rule phase (sprint-2 A4, `feature/town-logic`; the campaign-sim evaluation is A5, so A4 is not done): `dd-plan` `town.rs` (plans of treat/upgrade/recruit/dismiss_hero built through a ledger that cannot exceed gold less reserve, heirlooms, free slots, one task per hero, roster cap; "do nothing" competes, and `Pending` when it is at least as likely as any step; percents are shares among acting steps), `economy.rs` (Cost/Wallet/Ledger, upgrade ordering with prerequisites and heirlooms, second-hand [wiki] price tables), `quirks.rs` (quirk book/rules, removal and lock targets, lock cap). Input is a separate `TownInput`; building upgrade costs, hero price bracket, quirk worths and all weights are caller data or unverified placeholders; side effects of treatments, idle stress recovery and saving gold are not modelled (`town::UNMODELLED`); no click path.
- Camp logic, rule phase (sprint-2 A6, `feature/camp-logic`; expedition-sim scoring is not wired, so A6 acceptance is rule-phase only): `dd-plan` `camp.rs` (meal tier x camping-skill uses within the point budget by exhaustive search on a state simulation, node-capped (`Pending`, never truncated); legal first, then rank: a plan is live only when all its steps are legal; `end_camp` is the explicit hold entry (irreversible per dd-core, so `needs_confirm`; competes only after the meal; 0% irreversible entries dropped); plans sharing a first step add; budget `min(points, 12)`, 14 only with the bonfire read and a Leper/Hellion/Abomination (class ids are guesses); food cost via `dd_sim::camp` (dead heroes); afflicted refusal 33% [wiki] scales a use; `make_camp_task` refuses entrance room / no firewood / unread) and `camp_skills.rs` (skill table types; only Encourage is fully sourced in `shared_wiki_table`, Wound Care and Pep Talk are `Unresolved` because the source gives no target; class skills, ids and uses-per-camp are caller data, `default_uses` = 1 is [unverified]). Input is a separate `CampInput`; skill, meal and weight numbers beyond the wiki ones are placeholders; no click path; whether the game hides skills until the meal is eaten is unknown (E-CAMP).
- Campaign simulator and headline numbers (sprint-2 A5, `feature/campaign-sim`): `dd-plan` `campaign_sim.rs` (weekly loop over the A2 expedition sim; `TownPolicy` trait + `RulesOnlyTown` baseline with placeholder numbers; fidelity ledger: economy, hero growth and the Heart's forced deaths are OMITTED, not n/a; `compare` = paired-seed A/B with deaths per N weeks, bosses killed, week slack, clear rate, intervals) and `headline.rs` (`clear_dungeon` / `clear_game` with Wilson 95 % via `dd_core::score`; n/a when any run is n/a, no sim or no spec; never calibrated; HUD text as message keys `plan-headline-*`, not yet in dd-ui catalogs). Week/death counters and boss progress are `Option` inputs (E-CLK unverified); limits are second-hand wiki numbers. Planner-town arm of the A/B is pending A4 (town stub). All kernels in tests are invented. Plan: `docs/design/calibration.md`.
- Release: README and release zip (PR #39), Korean catalog (PR #40), rules coverage matrix and 20-item backlog (PR #41, `docs/research/rules-coverage.md`).
- dd-save test flake fix (2026-12-14): `common::scratch_dir` now adds an atomic counter and uses `create_dir`; same-named scratch dirs in parallel tests (coarse Windows clock) let one test's cleanup delete another's tree (path-not-found / GameNotFound flakes). Test-only; no profile_0 behaviour change.

## Open PRs and CI (2026-12-14)
- #60 dd-core Screen/ActionKinds/score: security GO-with-fixes; its decision is being renumbered to D-079 (not yet in the log); fixes in progress.
- dd-core score fixes from the PR #67 review (`feature/core-estimate-fixes`): Wilson bounds contain p exactly; `Unavailable::Unsupported` added, enum `#[non_exhaustive]`; shared code, independent review pending.
- A flaky-test fix PR for `crates/dd-save/tests/folder_real_fs.rs` (intermittent Windows CI failures on develop run 49125648819 and PR #58 run 49130395425).

## Live play status (test engineer v19 digest, 2026-12-14 00:39 KST, [reported])
- Game stuck on the "The Blood" tutorial popup on spare slot `profile_1`; 0 game actions; advisor process running until about 03:40. New feedback FB-010..FB-013 in `docs/status/feedback-backlog.md` (P0: popup before any battle anchor is a dead end).

## What is blocked and why
- Any new click type (dungeon walk, inventory, first-start popup): needs live measurements or experiments on the user's PC (M1-M7, E-ITEM, E7); agents never click on their own (D-061..D-067, D-073, D-076 scopes only).
- `--popup-first-start`: blocked by E7 (does DD1 write a loaded slot at load time?), `docs/phase0-recon.md` E7. Unverified candidate shortcut in "Candidate: slot string in memory" below.
- Start-up slot binding: D-069 needs user answers (see "Open items for user").
- Turn cost of an item (`SimRules::item_ends_turn`, default false = hero acts again) is user-stated, not measured (E-ITEM). Bleed/blight/buff reading from the save, laudanum and spice semantics are open.
- Windows behaviour of the overlay in all display modes, benchmarks B1/B3/B4/B7 (training speed), real-log fidelity checks: need runs on the user's PC (R-05, R-10).
- Scores/weights of the HUD (placeholders) need hand-labelled cases (design `hud-scoring.md` 10 test 5); rollout latency over all legal actions is unmeasured on the PC.

## Candidate: slot string in memory (UNVERIFIED, relayed 2026-12-13, read-only, test engineer; details `docs/research/popup-first-start.md` section 8, E7 in `docs/phase0-recon.md`)
- Darkest.exe (hash prefix F9D914CA1D7D9AD3) `.data` holds a 15-byte slot string containing `profile_1` at module+0x2A6CF71 and the campaign-name buffer (the spare campaign name) at module+0x2A6E038, stable for about 8 min. Offsets are build-specific. It is NOT shown that they change when another slot is loaded, so this is not proof of which slot is active; heap copies of other profile names exist and prove nothing. Do not use it for any gate until E7-style evidence exists.

## Open items for user (none of these is decided; nothing is marked accepted without a recorded approval)
1. LICENSE: the repo has no `LICENSE` file; the release zip lists `LICENSE*` and third-party notices. Which license (or none yet)?
2. Should `dd-memscan.exe` ship in the release zip? Today it is not in the zip (README, `release.yml` builds it for the CI artifact only); the user decides.
3. D-069 questions (proposed, user answers not recorded): (a) F10 as the confirm key naming the campaign, replacing D-058's F9 confirmation; (b) refusal to bind when `profile_0` has a raid file (and the default enabled set `{profile_1}`).
4. GitHub branch protection on `develop`/`main`: the user sets it later (R-11).
5. D-064 expiry: the exception for `dd_app::slot_quiet` (names and modification times of other slots, never contents) expires 2026-12-26 unless renewed; renewal is needed for the other-slot listing sites (D-076's `other_slots_quiet` uses it too). Without renewal those listings must be removed.
6. Older pending list: `docs/adr/0001...` section 6 and "Pending user decisions" in `docs/archive/HANDOFF-2026-12-12.md` (rule 1 live-read wording is settled by D-052; ConfirmGate depth, burn `cpu` exception D-024, optional LLM, D-025, D-060, D-056 remain).

## Roles (company org since 2026-12-12, `docs/company.md`)
- User = investor (direction, risks, irreversible things, real data). Head = CEO: manages, decides, replies in Korean, merges PRs into `develop` after green CI and recorded reviews. Departments and hiring limits: `docs/company.md`. Standups `docs/status/`, risks `docs/risk-register.md`, dashboard data `docs/roadmap-status.json`, decisions `docs/decision-log.md` (D-001..D-078), ADR index `docs/adr/README.md`, research index `docs/research/INDEX.md`.

## Standing decisions (short)
- Rust single language (ADR 0001 accepted 2026-12-09); reuse first; English working language, i18n from the start; local inference only, LLM optional and off.
- Rule 1 (CLAUDE.md): `profile_0` is never opened, read, copied or written; live reads only in a spare slot; play logs local and gitignored.
- Hotkeys D-058 (F8 HUD, F9 single-step, F10 auto confirm-gated, F11 settings, F7 panel); modular Brain D-053; Brain output always through `enforce_legal`.
- Memory reading (D-059): read-only `dd-memscan`, spare slots only; AV false-positive risk documented in `docs/research/memory-reading.md`.

## Environment facts
- Desktop Commander is on the user's PC; `device_bash` is a Linux VM. Repo `/home/claude/dd-advisor` (remote `publish` = `hawksung1/darkest-ai`); git flow in `docs/git-workflow.md` (feature branch -> PR into `develop`; head merges; never push `main`). `gh` GraphQL is blocked in Claude Code sessions: use `gh api repos/hawksung1/darkest-ai/pulls`.
- Slot `profile_1` is the user's experiment slot; `profile_0` is the real campaign. Disk on the sandbox is tight: delete `target/` dirs after use.
- Codex (WSL) route: `docs/codex-wsl.md`, policy in CLAUDE.md "Codex routing"; plugin not installed; Gemini not installed.

## Next steps (in order)
1. User runs E7 (`docs/phase0-recon.md`), E-ITEM, dungeon-walk M1-M7 when able; results go to the matching research docs.
2. Wire mode overlays into dd-app/dd-brain (remove dd-app's own HP scaling); read bleed/blight/buffs from the save; first-dungeon boss mechanics in dd-sim (rules-coverage backlog).
3. Hand-labelled cases to calibrate HUD weights and `eps`; measure rollout latency on the PC.
4. `dd-plan` S1+ (world schema, expedition simulator) after D-072 review.
5. B3/B4/B7 training benchmarks on the user's PC; QA re-review of the safety gate (opus/high) before any Actuator beyond the helper scopes.
6. Org: `pm` creates `docs/product/decisions-memo.md` from the open items above; CEO re-scores `docs/risk-register.md`.

## How to resume
1. Read this file. 2. Read `docs/roadmap.md` (status table at the top). 3. `git log -10`, `git status`. 4. `CLAUDE.md` rules, then the design/ADR for your area (`docs/design/`, `docs/adr/README.md`). Update this file before ending the session.
