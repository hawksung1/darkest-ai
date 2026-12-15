# dd-act: the Actuator (design and threat analysis)

Status: **proposed**, security re-review pending (2026-12-14, `feature/dd-act`; first review: NO-GO, items B1-B6 and A1-A10 addressed in the fix round, see section 11). Implements the click side of D-070 ("one engine, two modes") and the Actuator of design.md 7 for every screen of the game. Nothing here is accepted until the independent security review and the head's recorded decision. Tags: [verified] seen in this repo's code, [reported] stated in session reports, [unverified] not measured on the PC, [proposed] needs a decision.

User priority (investor, 2026-12-14): **operation first, probabilities second.** The AI must actually press every button of the game (combat skill, move, pass, item use, retreat, popups, dungeon movement, doors, curios, traps, obstacles, loot, equip, camp, stage coach, town buildings, quest, party, provisions, embark). Control comes first; numbers on the badges come later. This design therefore covers every button as a **named target**, builds the whole safe click path now, and keeps every coordinate that nobody measured **refused** (fail closed) until the head records a measurement on the PC.

## 1. What exists and what this adds

Already in `dd_ui::control` [verified, `crates/dd-ui/src/control/`]: the ConfirmGate (modes advice / single step / auto, requests, permits bound to one observation, hardware-only confirm gestures, one execution per state version), the latched emergency stop (hotkeys and low-level hook in `win32/safety.rs`), the held-input registry with watchdog and release on every exit including a panic, the forbidden keys, the test-slot guard (refuses `profile_0`, any write outside the designated slot latches the stop), foreground / elevation checks, and `ActionKind::is_irreversible` / `auto_eligible`. Its input backend refused every event.

`crates/dd-act` (new) adds:

| Piece | File | What |
|---|---|---|
| Targets | `target.rs` | the inventory of every button (section 6), `TargetId`, `Layout` lookup in the `dd-ui` registry, `ClickTarget` (only constructible from a verified entry) |
| Geometry | `geometry.rs` | layout space (1280x720) to physical screen pixels, measured client sizes only; absolute-mouse normalization |
| Plans | `plan.rs` | `build_plan(LegalAction, PlanContext)`: the only mapping from an action to clicks, strict parameter vocabulary, positions only through reader lookups, invariants (`ClickPlan::validate`) |
| Actuator | `actuator.rs` | one click per call, all checks of section 4, progress through a multi-step plan |
| OS facts | `host.rs`, `win/host.rs` | foreground window, process identity, DPI awareness, user idle time, window under a point |
| Backend | `win/input.rs`, `win/mod.rs` | `SendInput` left-button mouse backend (cfg(windows)); keyboard refused. The backend type is private with no public constructor; the only public entry is `dd_act::win::install(config)`, which hands it to `SafetyRoot::install_with_backend`; `InputBackend::send` takes a `SendToken` that only `Execution::send` can make |
| Limits | `limits.rs` | one click in flight, rate limit |

Changes outside the crate: `dd_ui::control::InputBackend` (public trait, `send` sealed by a `SendToken`) and `SafetyRoot::install_with_backend` (section 8, P-3); `dd-ui` feature `test-support` (a fake-OS `Harness` for the end-to-end test; dev-dependency only, CI-guarded); `Gate::designated_slot`; the CI guard exemption for `SendInput` in exactly one file (P-2, investor-approved, recorded as D-083 (`docs/decision-log.md`, 2026-12-14)); `Cargo.lock`.

**Not done here (follow-up, no click is possible until it exists):** wiring into `dd-app` (installing the backend, feeding `ScreenProbe` and `BadgeSource` from the screen reader and the renderer, the F10-start consent, the advice-number log). `dd-advisor.exe` still sends no input.

## 2. Flow of one click

```
Brain/planner -> RankedAction -> enforce_legal_at -> LegalAction (version v, phase)
  1. Actuator::pending_step(req)    -> the click whose badge the HUD must draw (badge key)
  2. renderer presents the frame    -> BadgeSource reports (key, v, whole percent, since, presented_at)
  3. gate.propose(&legal)           -> Allow(permit) [auto kinds in Auto] | NeedsConfirm -> hardware confirm -> permit | Deny
  4. Actuator::perform(gate, permit, req)
       guards -> plan -> step -> target resolve -> live checks -> badge -> user away -> rate
       -> actuate(): Execution::send(MoveTo) ; re-check ; Execution::send(ButtonDown) ; hold ; Execution::send(ButtonUp)
  5. the observation pipeline reads again (new version); a multi-step plan continues at step 2 with a new badge and permit
```

One call is one click. A plan of several clicks (skill, then target) spans several calls, each with its own observation, badge and permit: this is the click flow the HUD already shows (`clickflow.rs`) and it keeps D-070's "every click has its number displayed first". The gate's rule "one execution per state version" therefore requires the pipeline to advance the observation clock after every click [unverified until wired]. The plan is **frozen** when it starts (target list and clicks done, bound to the action's `kind` + `params`, 8 s age limit). A later observation rebuilds the plan and continues the frozen one only if the rebuilt plan is exactly the rest of it (the screen moved on) or the same plan on a stationary sub-screen (`plan::continues`); anything else restarts at step 1. An index into a rebuilt plan is never reused (review B2). A plan never spans screens (`validate`): the confirm dialogs of dismissal and retreat are separate `dialog_choice yes` actions with their own confirm. Before the first click **every** remaining target must resolve (verified, on the window), else the whole plan is refused (review B4).

## 3. Threat analysis

Assets: the user's real campaign (`profile_0`), the user's PC (the mouse is shared), the game state of a spare slot. Adversaries: a defect in a planning module, a hallucinating or injected brain, stale or wrong screen reads, the user acting at the same time, another window taking focus, coordinate drift, our own bugs. Each row names the control and the test that pins it (`crates/dd-act/src/...`; the "mutation" column says what deleting the control breaks).

| # | Threat | Control | Test / mutation |
|---|---|---|---|
| T1 | Click while the game is not in front, is minimized, or another process is in front | `live()`: image check, `foreground`, `minimized`; re-checked right before the button goes down; gate re-checks the OS foreground before every event | `guard_not_foreground_and_minimized`, `losing_focus_during_the_cursor_move_aborts_before_the_button` |
| T2 | Click into the wrong process (other program with the same title, pid reuse, a second game) | image name and folder (`image_matches`), session bound to `(pid, process start time)`, `pid_at(point)` must be the game's process | `guard_wrong_process_and_process_swap`, `guard_point_must_belong_to_the_game_window` |
| T3 | Wrong coordinates: unmeasured, extrapolated, other resolution, DPI scaling, window moved, cursor not where the move put it | targets refused unless verified in the registry; the layout's `ClickTarget.id` must equal the plan's step; the production layout is fixed (`Dd1Layout`); after `MoveTo` the cursor read back (`GetCursorPos`) must equal the point (`CursorMoved`); `Own` targets all unmeasured; client size must be a measured size (only 1280x720); tool must be per-monitor-DPI-aware; point re-derived before the button | `target::tests::*`, `guard_unverified_target_...`, `guard_dpi_unaware_and_unmeasured_client_size`, `the_window_moving_during_the_cursor_move_aborts_before_the_button` |
| T4 | A module supplies its own click ids or coordinates | `build_plan` reads only `kind` and `params` of a `LegalAction`; parameters outside the kind's vocabulary give an empty plan; ids become positions only through the reader's `Lookups`; `ClickStep` carries a `TargetId`, never a coordinate or a string id | `unexpected_parameters_make_the_plan_empty`, `every_buildable_plan_validates` |
| T5 | Irreversible action without confirmation | plans with a `Commit` click (item clicks and the camp button included, they consume) exist only for kinds the gate never auto-runs (`validate`); a plan never spans screens; the gate's `KindPolicy` classifies them confirm-only (asserted over a 120 000-action corpus); no mode lowers the floor | `validate_catches_each_broken_invariant`, `every_buildable_plan_validates`; gate: `dd_ui::control::tests` |
| T6 | Wrong screen or stale read | fresh `ScreenRead` (at most 1 s, same constant as the gate), the live read, the request's context and the target must agree on the coarse screen and the sub-screen, and the sub-screen must be in the target's list (registry targets too: the shared pixel (640,672) is Hamlet-only for `embark_or_prepare`, result-popup-only for `next_or_return`, tutorial-popup-only for the dismiss targets, and is refused outright until `BOTTOM_CENTER_PROBE_MEASURED`); no sub-screen reader means every non-combat target is refused; 3 anomalies in a row latch the stop | `guard_wrong_screen_and_repeated_anomalies_latch_the_stop`, `guard_sub_screen_must_match_an_own_buttons_list`, `guard_stale_screen_reading_is_unread` |
| T7 | Stale observation (the game moved on) | `LegalAction.version` must equal the clock's current version and be issued by it; the gate checks again at `propose`, `confirm` and `begin` | `guard_stale_and_foreign_observation` |
| T8 | `profile_0` or no spare slot | the slot is taken from the gate's own armed test-slot guard (`Gate::designated_slot`), never from the request: `None` -> `NoSlot`, `0` -> `ProfileZero`; the gate's slot guard (designation refuses `profile_0`, any foreign write latches the stop) stays the real proof | `guard_profile_zero_and_missing_slot` |
| T9 | Click without the shown badge (D-068/D-070) | the badge of exactly this target, for this observation, with the logged advice number, on screen at least the dwell (never below 300 ms) and presented within 750 ms; no advice number = no click | `guard_badge_handshake` |
| T10 | Two clicks at once, click storms | `InFlight` compare-and-swap guard (released by `Drop`), minimum gap (floor 200 ms) and per-minute cap (ceiling 120); configuration is clamped, cannot remove the limit | `guard_second_click_in_flight_is_refused`, `guard_rate_limit`, `limits::tests`, `config_cannot_go_below_the_safe_floors` |
| T11 | Emergency stop | hotkeys and hook (dd-ui); `StopSignal` checked before the plan and again before the button; the STOP file (`%USERPROFILE%\dd-watch\STOP`) latches the stop when seen, an unreadable path counts as present (a path whose parent folder does not exist reads as absent on Windows; the test uses an embedded NUL, rejected on every OS); a reset needs the two-gesture `StopReset` (deleting the file is not enough) | `guard_stop_latched_and_stop_file`, `guard_unreadable_stop_path_counts_as_present` |
| T12 | Held button after an error, stop or panic | the gate's `Execution` records held input and releases on return, unwind, stop, mode change and the 2 s deadline; our own `ButtonUp` is always attempted after a down | `backend_failures_are_reported_and_up_is_always_attempted`; gate tests |
| T13 | User uses the PC at the same time | click only when the user has been idle 60 s (floor 30 s) or our own input is the last input on the PC; unreadable idle time = refuse (interim rule, section 5) | `guard_user_presence` |
| T14 | Auto-play without the user's start consent | `StartConsent::consume(kind, badge_key, version)` is single use and spent right before the first event of each click; default `NoConsent` (compatible with the one-first-contact-click-per-press grant of PR #75) | `guard_consent`, `the_consent_is_single_use_and_names_the_click_it_covers` |
| T15 | Backend abuse (keys, other buttons, our own chords) | backend implements mouse move + left button only; keyboard and other buttons are refused there and by the gate's forbidden list; events carry `OUR_EXTRA_INFO_TAG` so the gesture hook ignores them | backend code (Windows, unverified), `Execution::send` tests |
| T16 | Mis-click on a region (the map panel) | `MapPanel` is a region, never a target; walk-to-room targets stay refused until the map transform is measured (`WALK_MAP_TRANSFORM_CALIBRATED = false`) | `the_registry_flag_is_the_only_truth_for_ui_targets` |
| T17 | A coordinate recorded in the wrong place later | `Own::placement` is the single place; the docs parity test requires every button and every measurement procedure to exist in the docs | `the_design_doc_and_the_recon_doc_list_every_button_and_procedure` |
| T18 | Second backend / bypass of the gate (review B1) | `SendInputBackend` is private with no constructor; `win::install` is the one entry; `InputBackend::send` needs a `SendToken` whose constructor is private to dd-ui (`compile_fail` doctest); `Actuator::execute` and `Sink` are crate-private (`compile_fail` doctest); CI: `SendInput` only in `crates/dd-act/src/win/input.rs`, any `dd_act::win` path (alias, group, glob, `extern crate`) and `win::install` only in dd-act and `dd-app/src/main.rs`, the bare identifier `InputBackend` only in dd-ui's control module and four named dd-act files (round-2 A-3; each aliasing form has a negative probe), `SendInputBackend` / `win::install` / `install_with_backend` only in dd-act and the advisor's entry point, `impl InputBackend for` only in dd-act and dd-ui tests, keyboard-injection structures nowhere, `test-support` only as a dd-act dev-dependency | CI guards (P-2, investor-approved) |
| T19 | Plan step index reused after a rebuild (review B2): a purchase jumping to its COMMIT click | frozen plan; continue only when the rebuilt plan is the rest of it (or stationary); otherwise restart at step 1; regression test for spend, recruit, treat, upgrade and sell_item | `a_rebuilt_plan_never_reuses_its_index_*` |
| T20 | First click made although a later click can never run (review B4) | every remaining target resolved before the first click | `a_plan_with_an_unmeasured_later_step_is_refused_before_its_first_click` |
| T22 | Tier-2 navigate onto Embark (round-2 review N1): the preparation proceed button may share Embark's pixel | `party` and `provision` are not in `AUTO_NAVIGATE_SCREENS` (they confirm like `prep`); `Own::PrepProceed` is refused by the production layout until `PREP_PROCEED_PROBE_MEASURED` (it outlives a recorded placement); the generic test `tier2_commit_overlaps` fails if any auto-tier target overlaps a COMMIT target's rectangle on the same coarse screen | `the_prep_proceed_button_stays_refused_until_its_probe_is_recorded`, `the_overlap_check_finds_...`, corpus check in `every_buildable_plan_validates` |
| T23 | A walk onto a hazard (round-2 review A-1) | a `room=regular` walk also needs the reader fact `hazard_in_path == Some(false)` next to `final_room_near == Some(false)` | `a_walk_that_names_a_regular_room_...` |
| T24 | Screen facts from another observation (A-2), progress of another action (A-5) | `PlanContext.version`: `try_build` refuses a mismatch, the Actuator refuses an unbound or mismatched context (`ContextMismatch`); progress is pinned to the action's kind and params | `a_context_not_bound_...`, `progress_is_bound_to_the_actions_params_...` |
| T21 | Twin pixel: Embark clicked as "next" or "continue" (review B3) | sub-screen lists on registry targets and the `BOTTOM_CENTER_PROBE_MEASURED` switch | `the_shared_bottom_centre_pixel_is_never_a_target_...` |

Residual risks (not removed): the user-presence rule uses `GetLastInputInfo` (design.md 7 says it should not; P-5); the gate's confirm is per click, so a multi-click irreversible plan needs one confirm per click (P-6); `Screen`/`SubScreen` readers for most screens do not exist; first-use behaviour of `SendInput` against the game (SDL) is unverified (`M-ACT-0`).

## 4. The checks, in order (`Actuator::execute`)

1. One click in flight (`InFlight`), else `InFlight`.
2. `guards`: stop latched; STOP file; slot number from the gate (not `None`, not 0); observation issued by our clock and current.
3. `build_plan`; empty = `EmptyPlan`, nothing else runs. The click is the frozen plan's next step when the rebuilt plan continues it, else step 0.
4. `Layout::resolve` for **every** remaining step of the plan: verified or `TargetUnverified` / `UnknownTarget`; the resolved id must equal the step.
5. `live()`: fresh screen read; the read, the request's context and the target agree on the screen and sub-screen; sub-screen in the target's list; window facts; image; foreground and not minimized; per-monitor DPI aware; process bound to `(pid, start)`; client size measured; point of every remaining step mapped inside the client and the desktop; the window under the first point belongs to the game process.
6. Badge handshake (section 7), user away, rate limit, then the single-use start consent is spent (`StartConsent::consume`).
7. `MoveTo`; the cursor read back must equal the point; then `guards` and `live()` again, the point must not have moved; `ButtonDown`; hold 20-150 ms (default 60); `ButtonUp`; record the time and progress.

`perform` additionally redeems the gate permit (`actuate`), so the gate's own checks (stop epoch, mode generation, foreground and elevation, test-slot guard, fresh recognized phase, 2 s deadline) run before **every** event. A refusal inside `perform` is not a failure: no button event was sent and the gate's stop is not latched; a backend failure is a failure and latches it.

## 5. Safety-device mapping (design.md 7)

| Device | Where |
|---|---|
| Emergency stop (hotkey) | dd-ui `StopHotkeys`, `EmergencyStop`; `StopSignal` in `Actuator` |
| STOP file | `host::StopFile`, checked in `guards` (twice per click) |
| Release held input | gate `Execution` + our always-attempted `ButtonUp` |
| Single-step mode | gate `AssistMode::SingleStep`: every action needs a hardware confirm; `Actuator` needs a permit, so it cannot run without one |
| F10-start consent (D-081) | `StartConsent::consume` (interface only; `feature/f10-start` implements it, this crate does not duplicate it); single use, spent by each click; `NoConsent` until wired |
| ConfirmGate default-confirm for irreversible kinds | gate policy + `ClickPlan::validate` (a commit click only in a confirm-only kind) |
| Foreground / same process | `live()` |
| Badge before click (D-068/D-070) | `BadgeSource` handshake, section 7 |
| Result check | anomaly counter (3-5 wrong-screen/process reads in a row latch the stop); the next observation's screen check is the result check of a multi-step plan. **Not yet the design.md 7 result check** (the expected next screen after a click): see section 11 |
| Rate limit | `limits.rs` |
| User intervention | interim: idle-time rule (T13). Design.md 7 asks for low-level mouse and keyboard hooks that ignore injected input; the keyboard hook exists, a mouse hook does not (P-5) |
| Spare slot | slot number from the gate's armed guard (`Gate::designated_slot`) + the gate's slot guard |
| Not run as admin | gate (`not_elevated` precondition) |

## 6. Click-target inventory

`Effect`: **ui** = pure UI (select, open, close), **play** = normal play inside the risk the gate already accepts for auto-eligible kinds (a combat attack, a step), **COMMIT** = irreversible or consuming (spends or consumes, removes a hero, leaves the dungeon, permanent choice; an item-stack click and the camp button count, because the game uses the item or the camp's supplies at once). A plan with a COMMIT click is only ever of a kind the gate never runs without the user's confirm; a COMMIT click is not always the last one of its plan (an item click comes before its hero target, a camp skill before its target), so the invariant is on the kind, not on the position, and every click of such a plan has its own hardware confirm. Record in the measurement which click first changes the game state (`M-ACT-0` method). Position column of the second table: every `Own` button is **unmeasured** (`placement` returns `None`), so each one is refused until its measurement procedure (`docs/phase0-recon.md`, "User PC experiments for dd-act") is run and recorded. "Sub-screens" are the sub-screens in which the click is valid; no reader produces them yet, so a button that needs one is refused until the reader exists. The first table is the `dd-ui` registry (position and `verified` flag live there and nowhere else).

### 6.1 Registry-backed targets (`dd_ui::clickables`)

| Target | Screen | Effect | Verified today | Used by |
|---|---|---|---|---|
| `skill_1`..`skill_4` | combat | play | yes | skill |
| `move` | combat | play | yes | move |
| `pass` | combat | play | yes | pass |
| `hero_1`..`hero_4` | combat | ui | yes | ally skill target, move target, item target |
| `enemy_1`, `enemy_2` | combat | play | yes | skill target |
| `enemy_3`, `enemy_4` | combat | play | **no** (extrapolated) | skill target |
| `retreat` | combat | COMMIT | **no** | retreat |
| `inventory_1`..`inventory_4` | dungeon | COMMIT | yes (sub-screen InventoryPanel) | out-of-combat item use, curio with item |
| `inventory_5`..`inventory_16` | dungeon | COMMIT | **no** | same |
| `inventory_1`..`inventory_16` | combat | COMMIT | **no** (D-075 review B1) | combat item use |
| `trinket_1`, `trinket_2` | dungeon | ui | **no** | not used by a plan yet |
| `walk_target_1`..`walk_target_3` | dungeon | play | **no**, and refused even if flagged until `WALK_MAP_TRANSFORM_CALIBRATED` | walk by map rank |
| `popup_dismiss_close` | popup | ui | yes (position; click result pending, D-073); sub-screen PopupTutorial | dialog_choice `close` |
| `popup_dismiss_continue` | popup | ui | **no**; refused until `BOTTOM_CENTER_PROBE_MEASURED` | dialog_choice `continue` |
| `loot_take_all` | popup | ui | yes; sub-screen PopupLoot | dialog_choice `take_all` |
| `next_or_return` | popup | ui | yes in the registry, **refused until `BOTTOM_CENTER_PROBE_MEASURED`**; sub-screen PopupResult | dialog_choice `next`, navigate on a popup |
| `embark_or_prepare` | town | ui | yes in the registry, **refused until `BOTTOM_CENTER_PROBE_MEASURED`**; sub-screen Hamlet | navigate `prep` |
| `popup_close`, `map_panel` | popup, dungeon | - | popup_close yes | `popup_close` is not used (the dismiss targets are the D-073 ones); `map_panel` is a region and never a target |

### 6.2 Own targets (all unmeasured)

| Button | Screen | Effect | Index | Measure | Sub-screens |
|---|---|---|---|---|---|
| `popup.ok` | popup | ui | - | M-ACT-2 | PopupInfo |
| `popup.confirm_yes` | popup | COMMIT | - | M-ACT-2 | PopupConfirm |
| `popup.confirm_no` | popup | ui | - | M-ACT-2 | PopupConfirm |
| `popup.choice` | popup | COMMIT | 1-4 | M-ACT-2 | PopupChoice |
| `dungeon.hallway_ahead` | dungeon_explore | play | - | M-ACT-3 | Hallway |
| `dungeon.hallway_back` | dungeon_explore | play | - | M-ACT-3 | Hallway |
| `dungeon.door` | dungeon_explore | play | - | M-ACT-3 | Hallway, Room |
| `dungeon.boss_door` | dungeon_explore | COMMIT | - | M-ACT-3 | Hallway, Room |
| `dungeon.curio` | dungeon_explore | COMMIT | - | M-ACT-4 | Hallway, Room |
| `dungeon.trap` | dungeon_explore | COMMIT | - | M-ACT-4 | Hallway |
| `dungeon.obstacle` | dungeon_explore | COMMIT | - | M-ACT-4 | Hallway |
| `dungeon.hero` | dungeon_explore | ui | 1-4 | M-ACT-5 | Hallway, Room, InventoryPanel |
| `dungeon.panel_map` | dungeon_explore | ui | - | M-ACT-3 | InventoryPanel |
| `dungeon.panel_inventory` | dungeon_explore | ui | - | M-ACT-5 | MapPanel |
| `dungeon.camp` | dungeon_explore | COMMIT | - | M-ACT-7 | Hallway, Room |
| `dungeon.retreat` | dungeon_explore | COMMIT | - | M-ACT-6 | Hallway, Room, MapPanel |
| `loot.item` | popup | play | 1-8 | M-ACT-4 | PopupLoot |
| `camp.meal` | camp | COMMIT | 1-4 | M-ACT-7 | CampMeal |
| `camp.hero` | camp | ui | 1-4 | M-ACT-7 | CampSkills |
| `camp.skill` | camp | COMMIT | 1-7 | M-ACT-7 | CampSkills |
| `camp.target` | camp | ui | 1-4 | M-ACT-7 | CampSkills |
| `camp.end` | camp | COMMIT | - | M-ACT-7 | CampMeal, CampSkills |
| `town.abbey` | town | ui | - | M-ACT-8 | Hamlet |
| `town.tavern` | town | ui | - | M-ACT-8 | Hamlet |
| `town.sanitarium` | town | ui | - | M-ACT-8 | Hamlet |
| `town.blacksmith` | town | ui | - | M-ACT-8 | Hamlet |
| `town.guild` | town | ui | - | M-ACT-8 | Hamlet |
| `town.nomad_wagon` | town | ui | - | M-ACT-8 | Hamlet |
| `town.stage_coach` | town | ui | - | M-ACT-8 | Hamlet |
| `town.survivalist` | town | ui | - | M-ACT-8 | Hamlet |
| `town.graveyard` | town | ui | - | M-ACT-8 | Hamlet |
| `town.building_close` | town | ui | - | M-ACT-8 | Abbey, Tavern, Sanitarium, Blacksmith, Guild, NomadWagon, StageCoach, Survivalist, Graveyard, Roster, HeroDetail |
| `town.roster_open` | town | ui | - | M-ACT-11 | Hamlet |
| `town.roster_hero` | town | ui | 1-24 | M-ACT-11 | Roster |
| `town.hero_dismiss` | town | COMMIT | - | M-ACT-11 | HeroDetail |
| `town.treat_slot` | town | ui | 1-3 | M-ACT-9 | Abbey, Tavern, Sanitarium |
| `town.treat_hero` | town | ui | 1-24 | M-ACT-9 | Abbey, Tavern, Sanitarium |
| `town.treat_activity` | town | ui | 1-4 | M-ACT-9 | Abbey, Tavern, Sanitarium |
| `town.treat_confirm` | town | COMMIT | - | M-ACT-9 | Abbey, Tavern, Sanitarium |
| `town.upgrade_node` | town | ui | 1-40 | M-ACT-10 | Abbey, Tavern, Sanitarium, Blacksmith, Guild |
| `town.upgrade_confirm` | town | COMMIT | - | M-ACT-10 | Abbey, Tavern, Sanitarium, Blacksmith, Guild |
| `town.recruit_card` | town | ui | 1-9 | M-ACT-8 | StageCoach |
| `town.recruit_confirm` | town | COMMIT | - | M-ACT-8 | StageCoach |
| `town.smith_weapon` | town | COMMIT | - | M-ACT-10 | Blacksmith |
| `town.smith_armour` | town | COMMIT | - | M-ACT-10 | Blacksmith |
| `town.building_hero` | town | ui | 1-24 | M-ACT-10 | Blacksmith, Guild |
| `town.guild_skill` | town | COMMIT | 1-7 | M-ACT-10 | Guild |
| `town.stash_item` | town | ui | 1-16 | M-ACT-10 | NomadWagon |
| `town.sell_confirm` | town | COMMIT | - | M-ACT-10 | NomadWagon |
| `prep.quest` | prep | ui | 1-9 | M-ACT-12 | PrepQuest |
| `prep.proceed` | prep | ui | - | M-ACT-12 | PrepQuest, PrepParty |
| `prep.roster_card` | prep | ui | 1-24 | M-ACT-12 | PrepParty |
| `prep.party_slot` | prep | ui | 1-4 | M-ACT-12 | PrepParty |
| `prep.trinket_stash` | prep | ui | 1-16 | M-ACT-12 | PrepParty |
| `prep.trinket_slot` | prep | ui | 1-8 | M-ACT-12 | PrepParty |
| `prep.provision_buy` | prep | COMMIT | 1-12 | M-ACT-12 | PrepProvision |
| `prep.provision_sell` | prep | COMMIT | 1-12 | M-ACT-12 | PrepProvision |
| `prep.embark` | prep | COMMIT | - | M-ACT-12 | PrepProvision |

### 6.3 Action kind to click plan (the trusted map, `plan.rs`)

Position of every id comes from `PlanContext.lookups` (what the reader saw on the current list); a missing id gives no click. "Start" is the screen/sub-screen the plan needs; town plans start in the hamlet or already inside the building (the first click is skipped when already inside; any other place gives no plan).

| Kind (params) | Screen | Clicks | Notes |
|---|---|---|---|
| `skill` (`id`, `level`, `target`) | combat | skill slot (lookup `skills[id].slot`), then enemy or hero rank by the skill's side; self/area: slot only | target sign and side must agree |
| `move` (`target`) | combat | move button, hero rank | |
| `pass` | combat | pass | |
| `retreat` | combat | retreat button | COMMIT, unverified button |
| `use_item` (`id`, `slot`, `target`) | combat or dungeon | inventory slot (`slot + 1`), then hero (combat rank / dungeon portrait) | item use does not end the turn (user-stated, E-ITEM) |
| `walk` (`dir` ahead/back, or `to` door, or `rank` 1-3) | dungeon | hallway ahead/back, door, or map target by rank | exactly one parameter |
| `interact` (`object` curio/trap/obstacle, `with` hand/item, `slot`) | dungeon | [inventory slot], object | COMMIT (kind is irreversible per dd-core) |
| `interact` (`object` loot, `with` item, `slot`) | popup | loot item `slot + 1` | take-all is `dialog_choice take_all` |
| `camp` | dungeon | camp button | COMMIT (consumes the camp's supplies); excluded from every auto-run |
| `abandon` | dungeon | retreat button | COMMIT; the game's "leave?" dialog is a separate `dialog_choice yes` action |
| `enter_boss` | dungeon | boss door | |
| `meal` (`tier`) | camp | meal button (lookup `meals[tier]`) | |
| `camp_skill` (`hero`, `skill`, `target`) | camp | hero, skill, [target hero] | |
| `end_camp` | camp | end button | |
| `dialog_choice` (`button`, `index`) | popup | close / continue / next / take_all / ok / yes / no / choice n | |
| `navigate` (`screen`, `panel`) | town hamlet / popup / dungeon panel / prep stage | building hotspot, embark button, roster, back, panel switch, proceed | pure UI only (checked) |
| `recruit` (`offer`) | town | [stage coach], card, confirm | |
| `dismiss_hero` (`hero`) | town | [roster open], hero row, dismiss | COMMIT; continues from the hero's detail page when `lookups.detail_hero` names that hero; the "dismiss?" dialog is a separate `dialog_choice yes` action |
| `treat` (`building`, `activity`, `hero`, `slot`) | town | [building], slot, hero, activity, confirm | disease/quirk picks not mapped (no plan) |
| `upgrade` (`building`, `node`) | town | [building], node, confirm | |
| `spend` (`kind` weapon/armour/skill, `hero`, `level`/`skill`) | town | [blacksmith or guild], hero, item button | the item button is the COMMIT (no second dialog modelled) |
| `sell_item` (`slot`) | town | [nomad wagon], stash item, confirm | |
| `choose_quest` (`quest`) | prep | quest card | |
| `set_party` (`hero`, `slot`) | prep | roster card, party slot | |
| `equip` (`hero`, `trinket`, `slot`) | prep | stash trinket, hero trinket slot | slot defaults to 1 [unverified assumption, M-ACT-12] |
| `provision` (`item`, `count`, `mode`) | prep | one click per unit, at most 12 | longer = no plan |
| `embark` | prep | embark button | COMMIT |
| `discard_item` and every other kind | - | none | not mapped |

## 7. The badge handshake (interface for the HUD)

`BadgeSource::badge(key)` returns what the last presented frame drew for that target: key (`TargetId::badge_key`), the observation version, the whole percent, `shown_since` (first frame with this key, version and number), `presented_at` (latest frame). The Actuator clicks only if all of: key equals the step's key; version equals the action's version; percent equals `ClickRequest.advice_pct` (the logged advice number; `None` = no click); `now - presented_at <= 750 ms`; `now - shown_since >= dwell` (default and floor 300 ms = `MIN_CONFIRM_DWELL`; hud-scoring 8a leaves the final value to the head). Unverified targets are never drawn, therefore never clickable. Out-of-combat screens have no percent yet (the non-combat Brain gives "n/a" or a rule percent); until `advice_pct` exists for them they are refused by design ("nothing it may click there until phase 2", hud-scoring 8a), which is the intended order: control and badges first, probabilities second, with the percent for single-legal-action steps being 100.

## 8. Proposals and open decisions (for the head; none is decided)

- **P-1: widen auto-run to reversible actions, opt-in. Approved by the investor in the head-session chat on 2026-12-14 (narrowed form), recorded as D-083 in `docs/decision-log.md` 2026-12-14; implemented in its own commit for the security re-review.** The first proposal listed `camp` too; the investor excluded it. What exists: `ActionKind::auto_eligible` (tier 1, combat skill/move/pass) is **unchanged**; a second function `ActionKind::auto_eligible_reversible` and the action-level `Action::reversible_auto_eligible` (tier 2: dungeon `walk` that states `room = regular`, `navigate` to a listed building, the roster or a dungeon panel, `choose_quest`, `set_party`, `equip`; fail closed on anything else) are reachable only through `KindPolicy::with_reversible_auto(true)`, the user's setting, **off by default**. Commit kinds always confirm; negative tests cover every excluded kind in every phase (`dd-core`, `dd-ui`), the boss room (a walk needs the marker, the reader's `final_room_near == Some(false)`, and `enter_boss` is the only way into it), and the shared (640,672) pixel (`navigate` to `prep`, `next`, `town` is not in the tier; `validate` refuses a bottom-centre or boss-door click in any tier-2 plan). Round 2 (N1): `party` and `provision` were dropped from the tier (narrower than D-083 allows) because the preparation proceed button may share Embark's pixel (`M-ACT-12`); `set_party`, `choose_quest` and `equip` stay. A `room=regular` walk now also needs the reader fact `hazard_in_path == Some(false)`. The setting itself (a settings entry, its text and i18n key, and its default off) is wiring in `dd-app`, not done here.
- **P-2: CI exemption** for `SendInput` in `crates/dd-act/src/win/input.rs` only, with the guards of the security review (`SendInputBackend` / `win::install` / `install_with_backend` only in dd-act and the advisor's entry point; `impl InputBackend for` only in dd-act and dd-ui tests; keyboard injection structures nowhere; the `test-support` feature only as a dd-act dev-dependency). **Approved by the investor and recorded as D-083** (`docs/decision-log.md`, 2026-12-14). Applied in this PR's `.github/workflows/ci.yml`; the independent security re-review is still pending.
- **P-3: `dd_ui::control::InputBackend` + `SafetyRoot::install_with_backend`.** The seal ("the only backend refuses everything") moves from a private trait to a documented single entry; every event still passes `Execution::send`.
- **P-4: a reversible `dismiss_popup` kind** (dd-core change). Without it a tutorial popup close is `dialog_choice`, which dd-core classes irreversible, so each popup costs one confirm even under P-1.
- **P-5: user-intervention detection** with `WH_MOUSE_LL` / `WH_KEYBOARD_LL` ignoring injected input (design.md 7), replacing the `GetLastInputInfo` interim rule. Needs `SetWindowsHookEx` in `win32/safety.rs`.
- **P-6: one confirm per plan** instead of per click for multi-click irreversible plans (treat, provision x N, abandon). A gate change; each click would still need its own badge.
- **P-7: keyboard path.** Walking by `A`/`D` and `Tab` may be the only way to move in a hallway if click-to-move does not exist (`M-ACT-3` decides). The backend refuses keys today; adding keys is a separate security-reviewed change.

## 9. Test plan and results

Unit tests in each module (88 in `dd-act` plus 2 `compile_fail` doctests, all on Linux): geometry and normalization round trips; the registry lookup (verified, unverified, region, unknown); every plan kind with positive and negative cases; a pseudo-random corpus of 120 000 actions over every screen and sub-screen asserting that each buildable plan satisfies the invariants and that the gate's policy makes every plan with a commit click confirm-only; `validate` mutation checks (each invariant broken by hand is caught); the actuator's negative tests listed in section 3, each also asserting that **no event reached the sink**; positive tests with the real registry (pass, skill then target across two observations). Fix round after the first security review: regression tests for the frozen plan per entry kind (spend, recruit, treat, upgrade, sell_item), a missed entry click, a changed plan, an unmeasured later step, a later step off the window, the twin pixel (production and with the probe assumed), context vs live read, consent single use, cursor read-back, and an **end-to-end test of `Actuator::perform` through a real gate** (`dd_ui::control::testing::Harness`, fake OS only): a clicked pass, a permit for another action, a foreground lost between permit and click, a precondition lost after the first event (typed `GateError::Preconditions`, the stop latches), the slot from the gate. Mutation checks (script kept outside the repo; every mutation below was applied by hand-edit, the suite run, and the edit reverted): in `execute`: foreground, process, DPI, size, point owner, stale version, foreign version, profile_0, consent, badge version/number/dwell/age, user presence, rate limit, in-flight, stop, STOP file, screen, sub-screen (round 1: 38 of 39 killed, one equivalent); fix round: live sub-screen vs context, target-id check, resolve-all, off-window later step, consent spent, cursor read-back, frozen-plan continuation (both halves), index reuse, slot from the gate, typed gate error, plan validate (every step on the screen, commit in an auto kind), the shared-pixel switch, the twin sub-screen lists, the effects of inventory slots and camp, `NoConsent`: all killed. Opt-in tier commit (D-083): 18 more mutations (tier functions of `dd-core`, the policy setting and `with_confirm`, the plan flag, each `validate` rule, the reader fact, the boss marker) all killed except one redundant rule: the boss-door refusal in the tier-2 part of `validate` (the boss door is also a COMMIT click, which the commit rule refuses first). Round 2 (N1, A-1, A-2, A-5, A-3): 10 more mutations (progress pins, context binding in the plan and the Actuator, the hazard fact, the proceed refusal, party/provision in the tier, the overlap rule and its geometry) all killed except one redundant pin: `p.kind == a.kind` in `Actuator::pick` (a different kind has different params or a different plan, so `p.params == a.params` and the plan comparison already separate them; the params pin has its own test). Three survivors of the fix round, each equivalent by construction: the live-screen-equals-context comparison (the plan's targets are validated to be on the context's screen, so the target-screen comparison implies it), the "empty sub-screen list outside combat" refusal in `Dd1Layout` (no registry entry has one, pinned by a table test), and `Body`'s `exec.action()` comparison (`actuate` makes the same comparison against the expected action first; the gate-level rejection is tested by `a_permit_for_another_action_clicks_nothing`). Original procedure of the first hand-off: delete one check at a time in `execute` (foreground, process, DPI, size, point owner, stale version, foreign version, profile_0, consent, badge version/number/dwell/age, user presence, rate limit, in-flight, stop, STOP file, screen, sub-screen) and confirm that the matching test fails (recorded in the PR).

Not testable on Linux and **unverified until the first run on the PC** (`M-ACT-0`): `SendInput` acceptance by the game, absolute-coordinate mapping on the real desktop, DPI awareness, `GetLastInputInfo`, `pid_at`, process image path, the permit/`actuate` wiring with a live gate (the gate itself is covered by `dd_ui::control` tests with a fake environment).

## 10. Measurements the head must take

See `docs/phase0-recon.md`, "User PC experiments for dd-act": `M-ACT-0` (window, DPI, `SendInput`, desktop mapping, process image), `M-ACT-1` (combat leftovers: enemy ranks 3-4, retreat, combat inventory), `M-ACT-2` popups, `M-ACT-3` dungeon movement, doors and the map transform, `M-ACT-4` curios, traps, obstacles, loot, `M-ACT-5` dungeon panels, hero portraits, inventory 5-16, `M-ACT-6` retreat, `M-ACT-7` camp, `M-ACT-8` hamlet and stage coach, `M-ACT-9` treatment buildings, `M-ACT-10` blacksmith, guild, nomad wagon, upgrades, `M-ACT-11` roster and dismissal, `M-ACT-12` prep: quest, party, trinkets, provisions, embark.

## 11. Wiring preconditions (open items of the security review; status after `feature/act-wiring` in section 12)

These must hold before `dd-app` wires the Actuator; each is a review item, recorded here so it cannot be forgotten.

- **A3 (resolved narrowly in section 12.5), single step cannot work with the interim idle rule.** The user-presence rule (idle >= 60 s, floor 30 s, or our input is the last input) conflicts with single-step mode: the user's hardware F9 (and the confirm key) is itself input, and the gate's permit lives about 10 s, so a confirmed click after an F9 press would be refused as "user active". Resolution needed before wiring: the real design.md 7 mechanism (P-5, low-level mouse and keyboard hooks that ignore injected input and treat the confirm gesture as the user's consent, not as intervention), or an explicit rule that the confirm gesture resets the idle clock for exactly one click. Until then single step needs the idle time to have elapsed.
- **A8, design.md 7 devices still missing.** (a) Result check against the expected next screen after each click; today only the anomaly counter and the next observation's screen test exist. (b) Spending caps (gold, supplies per session). (c) Backup of the spare slot's save at auto-play start. (d) Input log (every event with the badge key, the advice number and the observation version), stored locally under `logs/`. None of them exists in `dd-app`; auto-play of a Commit kind must not be wired before (a) and (b) exist.
- **A9, code ownership.** `crates/dd-act/src/win/input.rs` and `crates/dd-ui/src/control/exec.rs` are the two files where input leaves the process or its gate is defined; they should have a CODEOWNERS entry requiring the independent security reviewer. Not added here: a CODEOWNERS file interacts with repository settings, so the head decides.
- **Consent (A4).** `StartConsent::consume` is single use. `feature/f10-start` (PR #75) grants one first-contact click per F10 press (TTL 120 s, popup and combat kinds); its adapter must implement `consume` and return true at most once per grant.
- **Sub-screen and context readers.** Every non-combat target needs a `ScreenProbe` that reports the `SubScreen`; the shared pixel (640,672) needs the probe of `M-ACT-3` (`BOTTOM_CENTER_PROBE_MEASURED`).
- **Hand on the mouse.** A cursor that is not at the point after the move is refused (`CursorMoved`); if the first measurement shows the cursor lands one pixel off, record the tolerance as an explicit measured constant, never widen it silently.
- **Round-2 advisories A-4, A-6, A-9, A-11:** the finding texts were not in the hands of the author of this change (only the coordinator's summary reached it); they are to be added here by whoever holds `docs/reviews/` round 2, or the review file itself serves as the wiring checklist.
- **A-7, consent adapter contract (F10 / session consent).** `StartConsent::consume` must return `true` at most once per grant; the kind must match the screen (Combat for `skill`/`move`/`pass`, Popup for `dialog_choice`); the grant's reading/identity must match the observation version and the badge target; and it must not be expired. **Tier-2 actions can never get an F10 grant** (an F10 grant covers one first-contact combat or popup click), so tier-2 auto-play needs its own, separately reviewed session-consent design before it can be wired.
- **A-8, the setting.** The "auto-run reversible actions" setting (`KindPolicy::with_reversible_auto`) is set only from a user action in the settings window; never from the heartbeat, IPC, or any config file an agent can write; it is **off at every start** (not persisted as on); and the HUD must show that tier 2 is on while it is.
- **Reader facts for tier 2.** `Lookups::final_room_near`, `Lookups::hazard_in_path` and `PlanContext::version` must be filled by the screen/save reader from the same observation as the action; unread = `None` = no auto walk.

## 12. Wiring in `dd-app` (`feature/act-wiring`)

Status: implemented, tested against a recording backend only; **nothing has run on the PC** (procedures in `docs/phase0-recon.md`, "User PC experiments for act wiring"). Off by default.

### 12.1 What was added

- `crates/dd-app/src/actwire.rs` (the controller; with `main.rs` the only place that names `dd_act`, CI-guarded) and `actwire/testing.rs` (fake world for tests, `test-support` only).
- `crates/dd-act`: `Actuator::preview` (dry run: every check that needs no click, no gate, no consent spend, no rate record); `UserMouse` and `HardPress` host traits; `pending_step` returns `None` unless the request's context was built from the action's own observation and that observation is the current one; the cross-screen overlap check (`tier2_commit_overlaps(.., any_screen)`).
- `crates/dd-ui`: `UserMouseWatch` and the `WH_MOUSE_LL` hook (listen-only, injected and own-tagged events ignored, timestamps only), `win32::safety::SafetyService` (stop hotkeys, hardware confirm hook, mouse hook, heartbeat on one thread), test harness `Detached`/`Remote`/`RecordingBackend`.

### 12.2 Flags (all off by default)

`--act-dry-run` (HUD shows what would be clicked, no input backend is installed: the advisor then runs on the root whose backend refuses every event), `--act` (live), `--act-auto` (with `--act`). All need `--overlay` and `--save-dir` of a spare slot; `--act` with `--act-dry-run` is an error, `--act-auto` alone is an error, `--once` is an error. Windows only. Any setup failure (hooks, slot, STOP file location, second install) is fatal: the advisor never continues silently without the gates. `profile_0` is refused at four layers, none of them in the flag parser (which only checks that `--save-dir` was given): `build_act` (the entry point refuses a slot number of 0 or none), `ActController::new` (`env.profile == 0` is an error), `actwire::arm_spare_slot` (profile 0 is refused before anything is armed), and the gate's own slot guard (`TestSlotGuard::arm_at` / `SlotControl::arm` refuse `ProfileId(0)` with `SlotError::ProfileZero`, and `dd_save`'s `SaveFolder`/`ProfileSelector` refuse it again by id and by resolved path; a later change of the designated folder to a link to `profile_0` is a violation that latches the stop). Each has its own test (`arming_profile_zero_is_refused`, `a_controller_cannot_be_built_off_or_for_profile_zero`, `profile_zero_as_the_designated_slot_blocks_everything`, `slot_guard_refuses_profile_zero_and_foreign_folders`).

**Slot guard listing (review B2 of PR #86; CLAUDE.md rule 1, D-064).** The gate's slot guard does not list folders itself any more. It is handed a `dd_ui::control::SlotLister` by the entry point, and the only implementation is `dd_app::slot_quiet::GuardLister`: it lists the entry names and modification times (never sizes, never contents; no file is opened) of the `profile_*` folders exactly as `slot_quiet` lists them for the D-064 quiet checks (`profile_0` included, names and times only), and it refuses at or after the D-064 expiry (2026-12-26 00:00 KST, `slot_quiet::D064_EXPIRES_MS`, pinned equal to `FIRST_CLICK_EXPIRES_MS` by a test). After the expiry arming fails and an armed guard answers `Error` (the gate denies, no click): a live run cannot start unless D-064 is renewed and the constant moved. CI keeps directory listing out of dd-app, dd-ui and dd-act except `slot_quiet.rs` and dd-ui's test-only lister (`control/test_lister.rs`), and a clippy `disallowed-methods` entry in `crates/dd-app/clippy.toml` and `crates/dd-ui/clippy.toml`. Detection now rests on modification times only (a same-size rewrite is seen by its time; NTFS times have 100 ns resolution; on a coarse-clock file system two writes inside one tick would look like one, which only matters for the test fixtures). `list_profiles` in `ProfileSelector` still lists the save folder's own children (folder names only) at arming time, as before.

**Confinement of the Actuator crate (review A5/G15 of PR #86, re-review A3).** The CI guards on `dd_act` are name greps over the tracked files (the entry point's three call shapes, no `pub use`/`use ... as`/`extern crate`, no type alias or bare-path binding of a `dd_act::` item, no renamed dependency in `cargo metadata`). They are partial and backed by review: the exempt wiring files (`actwire.rs`, `actwire/testing.rs`, `actwire/tests.rs`) are named by the guard but their contents are not shape-checked (leftovers such as a local alias of a `dd_act` item inside `actwire.rs` would pass), so every change to those files needs the security review of CLAUDE.md rule 6.

### 12.3 Flow of one live click

```
advice (rec.ranked, rec.legal, rec.observation) / popup button / planner screen
  -> ActInput -> StateClock::observe -> enforce_legal_at -> Offer
  -> every ~100 ms: ActController::tick
       stop / hook thread alive? -> gate mode (single step once; never re-entered after a stop)
       -> Actuator::pending_step (None unless the context is this observation's)
       -> selection guard (a skill already selected on screen is not clicked again)
       -> advice number present? -> run gate -> Actuator::preview (hard refusals are reasons)
       -> badge presented (the HUD frame really handed to the overlay) for its dwell
       -> Gate::propose -> NeedsConfirm -> HUD text "press F9" -> Gate::mark_shown (frame presented)
  -> hardware F9 (SafetyService, injected keys never produce a gesture)
       -> Gate::confirm_action -> Permit -> run gate again -> RunConsent::authorize -> Actuator::perform -> revoke
```

**Retries (review A2 of PR #86).** A soft refusal after the F9 (user active, rate wait) schedules at most five retries 1.5 s apart, and a retry runs only after a NEW screen read captured after the refusal that still shows the offer's screen and sub-screen; without one the old decision waits and keeps its old observation (it is never re-stamped as fresh). A new advice record comes through `offer` and resets this. **Console close (review A4).** In live mode `dd_ui::win32::safety::install_console_stop` registers a `SetConsoleCtrlHandler` routine (Ctrl+C, Ctrl+Break, console close; console logoff and shutdown events reach services only, so they are NOT claimed here) and the overlay window procedure calls the same stop-and-release on `WM_QUERYENDSESSION` / `WM_ENDSESSION` (logoff, shutdown, restart; review A-c): it latches the emergency stop, waits up to 1.5 s until the gate has no execution in flight (`Gate::stop_and_wait_released`: the watchdog releases a held button within milliseconds of the stop), then the window procedure returns 1 (TRUE: the session may end; the console handler returns FALSE so the default handler ends the process). Failing to install it is fatal. Test: `a_console_close_stops_and_waits_until_the_held_button_is_released`; the Windows registration is unverified until W3c.

Single step is the live mode of `--act`: every click, including combat skill/move/pass, waits for its own F9. **That sentence is true for `--act` only**: with `--act-auto`, after the one extra F9 that enters auto-play (`Gate::confirm_auto`), tier-1 combat skill/move/pass clicks run without a per-click F9 (everything else still confirms, irreversible kinds always). `--act-auto` asks the gate to enter auto-play (which needs one more F9, `Gate::confirm_auto`); in auto the gate still confirms everything that is not tier-1 combat skill/move/pass, and irreversible kinds always. **The reversible tier (D-083) is not wired**: `actwire::gate_config` is the only place a `GateConfig` is made and it never turns the tier on; no flag, file, heartbeat or IPC can (CI guard on `with_reversible_auto`; test that a regular walk classifies as always-confirm). Turning it on needs the user's settings window, which does not exist.

### 12.4 Run gate (what lets the first click and later clicks through)

**Known gap (review A1 of PR #86): the first combat click is unreachable as built** (the first-click verdict needs the watched slot idle, the gate's slot guard needs it written); see section 12.8 for the options. Nothing was loosened.

- First click of a run: combat needs the heartbeat's `first_click_ok` (the D-064/D-065 gates **plus the F10 grant** unless `--auto-first-click`), popup needs the heartbeat's popup-dismiss anchor (D-073 gates; one popup click per anchor, remembered). So the first combat click needs F10 and then F9.
- Every click: the overlay's followed game process must be the foreground window's process; after the first combat click the same process (pid and creation time) is enough, **but in combat every click also needs the strict screen-vs-save party check to have passed in the last 10 s** (the battle on screen is the watched slot's own). A different process is a first click again.
- **Single clicker (review B1 of PR #86).** While `--act` is live the heartbeat publishes top-level `"act_live":true`, `slot_live:false` and `agree:false` (`agree_age_ms` null), `first_click_ok:false` and `popup_dismiss_ok:false` with the blocker `act_live` in both lists; the controller and the session keep the real values for their own gates (`Session::slot_live`, `self.agree`). Under `act_live` the walk plan facts (`walk_best`, `walk_plan_pct`, `walk_target`, the badge and box fields) and the F10 grant fields (`f10_grant_kind`, `f10_press_ms`, `f10_grant_expires_ms`, `f10_quiet_since_ms`, `f10_last_key_ms`, `f10_last_press_ms`; `f10_enabled:false`) are published as null as well (re-review A6; published values only, the gates keep their real inputs). The helpers refuse on `act_live` BEFORE any path: `Test-ActLive` (`tools/pc-helpers/firstclick.ps1`) is called right after the profile check in `Heartbeat` of both `act2.ps1` and `act_msg.ps1` (so the ordinary D-061 path, the D-064 first-click path, the popup path and the D-066 retry are all behind it), and the popup and walk gates repeat the check on their own. **`walk.ps1` is not a clicker and must stay behind that `Heartbeat`:** when a walk step is wired, it goes through the `Heartbeat` of `act2.ps1` (which runs `Test-ActLive` and `Test-SingleAdvisor`, review F1) and never standalone; its own inline `act_live` check is a second layer, not a replacement. A heartbeat WITHOUT the field comes from a build with no Actuator wiring and is not affected; a field that is present and not the boolean false refuses. Tests: `a_live_actuator_publishes_slot_live_and_agree_false`, `slot_live_and_agree_are_published_false_while_the_actuator_is_live` (dd-app), the `act_live` checks of `tools/pc-helpers/tests/*.tests.ps1` (including a source-order test that `Test-ActLive` precedes the first `slot_live` or popup path in both scripts). Dry-run leaves the heartbeat as it was (`"act_live":false`). Rule for later fields: any heartbeat field that can open a helper path (for example the `box_*` fields PR #85 adds, if a helper ever reads them) must be forced to its closed value while `act_live` is true, with a test next to the one above and a line in W6.

### 12.5 Consent, badge and presence

- `RunConsent` (the Actuator's `StartConsent`): authorized by the controller for exactly one click (kind, badge key, observation) after the gate's permit exists and the run gate holds; spent by the Actuator right before its first event; revoked when the call returns; 5 s TTL. Never agent-writable: nothing outside the process can set it.
- **Confirm text (review A3 of PR #86).** A confirmation request counts as shown (`Gate::mark_shown`) only when the renderer reports that it drew the confirm note in the frame handed to the overlay: `Scene::note_keys` (the notes the layout kept after fitting, none when the panel is hidden) via `dd_ui::render_hud_presented`, and the small adapter `presented_confirm_text` in `main.rs`, not `model.notes` (which the layout may have dropped). When PR #85's `Presented`/`badge_anchors` report lands, only that adapter changes. Tests: `note_keys_are_what_the_scene_draws`, `the_confirm_text_counts_only_when_the_frame_drew_it`.
- `PresentedBadges` is fed only by `frame_inner` after a frame was rendered, with the anchors the renderer says it drew; the overlay hiding clears it. The Actuator requires the number drawn to equal the advice number, the dwell (>= the gate's confirm dwell) and a fresh frame (D-068/D-070). A badge number is never taken from the planner (`pcts` empty), so a planner click has no number and is refused (`no-advice-number`) until the planner supplies per-click numbers.
- **A3 resolved narrowly.** One hardware confirm-key press (F9, or the F10 start press) may exempt exactly one click from the 60 s idle rule, only while that press is the last input on the PC and at most 10 s old; any other input after it voids it; the press is spent before the first event. It never overrides the new mouse rule.
- **P-5 (mouse part).** The listen-only mouse hook records only timestamps of non-injected, non-own events; the Actuator refuses unless the mouse was still for 3 s (floor 1 s), and re-checks after the cursor move and before the button goes down. Heartbeat of the hook older than 2 s = unknown = refuse. The keyboard hook of the gate stays as it was; keyboard-idle is still `GetLastInputInfo`.
- **A8(d) input log.** `act-input.jsonl` next to `advice.jsonl` (local, gitignored `logs/` by default): time, event (`preview`, `click`, `refused`, `confirm_asked`, `confirm_refused`, `mode`, `stopped`, `no_plan`), observation number, action text, badge key, advice percent, plan step, screen pixel, refusal name. No title, path or key.

### 12.6 What stays refused, and what the HUD says

Every target without a measured coordinate stays refused with `act-refused-target-unverified` (the HUD names the target). In particular (see section 6): every `Own` target (dungeon doors, camp, hamlet, prep, loot items, popup ok/confirm/choice), registry entries with `verified:false` (enemy 3-4, retreat, combat inventory, inventory 5-16, walk targets, popup continue/next), and the shared bottom-centre pixel. Reader gaps: no reader exists for the hamlet, preparation or camp, and the planner's world input (`LiveRead`) is empty, so planner screens only show `act-refused-planner-unread` with the reason; move's second click (the rank) is not badged by the click flow yet. Residual risks: after the first combat click, popup and dungeon clicks of the same process are limited only by the gate's slot guard, STOP and the stop key (a popup of another profile in the same game process cannot be told apart yet); A8(a)(b)(c) (result check, spending caps, save backup) are still missing, so **no Commit kind may be auto-played**: they are confirm-only by policy and the spending targets are unmeasured anyway.

### 12.7 Dry run

Same controller, same offers and the same `Actuator::preview`; it never builds a gate request, never asks `propose`, never authorizes consent, and no `Actuator::perform` call exists on its path (a test pins "no input event, gate stays in advice mode, no request"). The HUD shows `act-would-click` (target, screen pixel, percent, plan step) and the first gate that would still refuse.

### 12.8 Act run gate options (review A1 of PR #86; for the CEO to record a decision, nothing here is implemented)

**The problem (as built, nothing loosened).** Two rules cannot both hold for the first combat click of a run. The D-064/D-065 first-click verdict (`first_click_ok`) needs the watched slot to be IDLE since the advisor started (`watched_slot_idle`: no entry changed; a battle already running waits for the user's first action and the game writes the raid file only after a hero acts). The gate's slot guard (`TestSlotGuard`) is `NotYetWritten`, hence not ready and denying, until the game has WRITTEN the designated slot at least once since arming. So the first click needs "no write yet" for one rule and "a write" for the other, and cannot pass both. Also, D-064 says that after the first action the normal rule applies again (`slot_live` + fresh `agree` + a raid write after our previous action, D-061), while `ActController::run_gate` today lets every later click of the same process through on `party_ok` alone (no raid-write-after-previous-click rule), which is weaker than D-064/D-061 describe. Both are conservative-or-lax mismatches, none was changed here.

**Option 1: the user makes the first action (NOT a working fallback; corrected after the second review).** The user plays one hero action by hand; the game writes the slot and the guard becomes ready. But the run gate for the first combat click of a run still demands `first_click_ok`, and after the user's manual action `first_click_blockers` reports `watched_slot_changed` / `save_written_in_battle` (the slot is no longer idle, the save is no longer older than the battle), so `first_click_ok` never turns true, `started` is never set, and no combat click can ever pass. A manual first action alone therefore changes nothing: Option 1 only works together with Option 2a below. It also contradicts D-081 (no manual first click per run).

**Option 2a (reviewer's alternative, no guard carve-out).** After the user's manual first action, allow the run's first combat click on the D-061 ordinary condition, taken from the session's REAL values (the published heartbeat is masked under `act_live`): `slot_live` (a raid write after the battle appeared, which the manual action produced), `agree` fresh (at most 10 s), the strict party check, and a raid write after the previous action of the run (the user's own manual action counts as the previous action; after each of our clicks a new raid write). The run gate then has two routes to start a run: `first_click_ok` (D-064/D-065, F10, as today) or this ordinary condition; later clicks use the same ordinary condition (Option 2's first bullet). No guard change: the guard is `Ready` because the slot has been written. Cost: a `RunGate` extension with the real session values and tests (no click without `slot_live`, a stale `agree`, a failed party check or a missing raid write; the gate stays closed on a battle of another profile). It needs the user's one manual action per run (D-081 tension, as Option 1) but is implementable and reviewable with no change in the safety devices; it does not need the D-064 expiry because it is the standing D-061 rule.

**Option 2 (recommended): D-061 steady state, one D-064 carve-out for the first click only.**
- Later clicks (every click after the run's first): replace "same process + `party_ok`" by the D-061 rule, evaluated from the session's REAL values (the heartbeat now publishes `slot_live`/`agree` as false under `act_live`, so `RunGate` gets its own fields): `slot_live`, a fresh `agree` (at most 10 s), the strict party check, and a raid write of the watched slot after the controller's previous click (the click log has the time). A click the game ignored then blocks until the next raid write (D-066's retry stays a helper-only rule and is not recreated here).
- First click of a run: `first_click_ok` (D-064/D-065 gates and the F10 grant, unchanged), AND the guard's readiness is satisfied by a single-use "first-click readiness" minted by the controller only from that verdict: the guard answers `Ready` for exactly one execution while the designated slot is still unwritten, then reverts to "needs a write". Every other guard property stays (a write to any other slot latches the stop; `profile_0` is refused; the expiry gate of B2 applies).
- Cost: a change in the gate's slot guard (security-reviewed, tests with the mock backend: no first click without the verdict, the readiness is single use, a foreign write after it still latches the stop, a second click without a new raid write is refused), a `RunGate` extension, and design/recon updates. Expires with D-064 on 2026-12-26 unless renewed.
- Restores D-064's wording exactly ("after that first action the normal rule applies again") and removes the contradiction.

**Option 3: keep the current run gate and only add the first-click readiness.** Same guard carve-out as Option 2, but later clicks keep `party_ok` only. Least work, and it makes the first click reachable, but it leaves later clicks weaker than D-061 (a click the game ignored, or a battle of another profile whose party looks the same, is caught only by the strict party check), contradicts D-064's "normal rule applies again", and widens what the Actuator may do compared with the helpers it replaces. Not recommended.

**Recommendation: Option 2** (no manual action, matches D-081); **Option 2a** is the smaller change if the investor accepts one manual first action per run (it needs no guard change). Option 1 alone is not a fallback. The first run on the PC (W3) cannot click until one of them is implemented and reviewed. The CEO should record the chosen option and, because it changes what may click on the user's PC, the investor's go before any live use (A10).
