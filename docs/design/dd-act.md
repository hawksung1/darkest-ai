# dd-act: the Actuator (design and threat analysis)

Status: **proposed** (2026-12-14, `feature/dd-act`). Implements the click side of D-070 ("one engine, two modes") and the Actuator of design.md 7 for every screen of the game. Nothing here is accepted until the independent security review and the head's recorded decision. Tags: [verified] seen in this repo's code, [reported] stated in session reports, [unverified] not measured on the PC, [proposed] needs a decision.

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
| Backend | `win/input.rs` | `SendInput` left-button mouse backend (cfg(windows)); keyboard refused |
| Limits | `limits.rs` | one click in flight, rate limit |

Changes outside the crate: `dd_ui::control::InputBackend` (public trait) and `SafetyRoot::install_with_backend` (section 8, P-3); the CI guard exemption for `SendInput` in exactly one file (P-2); `Cargo.lock`.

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

One call is one click. A plan of several clicks (skill, then target) spans several calls, each with its own observation, badge and permit: this is the click flow the HUD already shows (`clickflow.rs`) and it keeps D-070's "every click has its number displayed first". The gate's rule "one execution per state version" therefore requires the pipeline to advance the observation clock after every click [unverified until wired]. Progress through a plan is kept by action identity (`kind` + `params`) with an age limit (8 s); another action, a wrong screen or the age limit restart at step 1.

## 3. Threat analysis

Assets: the user's real campaign (`profile_0`), the user's PC (the mouse is shared), the game state of a spare slot. Adversaries: a defect in a planning module, a hallucinating or injected brain, stale or wrong screen reads, the user acting at the same time, another window taking focus, coordinate drift, our own bugs. Each row names the control and the test that pins it (`crates/dd-act/src/...`; the "mutation" column says what deleting the control breaks).

| # | Threat | Control | Test / mutation |
|---|---|---|---|
| T1 | Click while the game is not in front, is minimized, or another process is in front | `live()`: image check, `foreground`, `minimized`; re-checked right before the button goes down; gate re-checks the OS foreground before every event | `guard_not_foreground_and_minimized`, `losing_focus_during_the_cursor_move_aborts_before_the_button` |
| T2 | Click into the wrong process (other program with the same title, pid reuse, a second game) | image name and folder (`image_matches`), session bound to `(pid, process start time)`, `pid_at(point)` must be the game's process | `guard_wrong_process_and_process_swap`, `guard_point_must_belong_to_the_game_window` |
| T3 | Wrong coordinates: unmeasured, extrapolated, other resolution, DPI scaling, window moved | targets refused unless verified in the registry; `Own` targets all unmeasured; client size must be a measured size (only 1280x720); tool must be per-monitor-DPI-aware; point re-derived before the button | `target::tests::*`, `guard_unverified_target_...`, `guard_dpi_unaware_and_unmeasured_client_size`, `the_window_moving_during_the_cursor_move_aborts_before_the_button` |
| T4 | A module supplies its own click ids or coordinates | `build_plan` reads only `kind` and `params` of a `LegalAction`; parameters outside the kind's vocabulary give an empty plan; ids become positions only through the reader's `Lookups`; `ClickStep` carries a `TargetId`, never a coordinate or a string id | `unexpected_parameters_make_the_plan_empty`, `every_buildable_plan_validates` |
| T5 | Irreversible action without confirmation | plans with a `Commit` click exist only for kinds the gate never auto-runs (`validate`); the gate's `KindPolicy` classifies them confirm-only (asserted over a 120 000-action corpus); no mode lowers the floor | `validate_catches_each_broken_invariant`, `every_buildable_plan_validates`; gate: `dd_ui::control::tests` |
| T6 | Wrong screen or stale read | fresh `ScreenRead` (at most 1 s, same constant as the gate), the target's coarse screen and its sub-screen must match; no sub-screen reader means every `Own` target is refused; 3 anomalies in a row latch the stop | `guard_wrong_screen_and_repeated_anomalies_latch_the_stop`, `guard_sub_screen_must_match_an_own_buttons_list`, `guard_stale_screen_reading_is_unread` |
| T7 | Stale observation (the game moved on) | `LegalAction.version` must equal the clock's current version and be issued by it; the gate checks again at `propose`, `confirm` and `begin` | `guard_stale_and_foreign_observation` |
| T8 | `profile_0` or no spare slot | request carries the bound slot number: `None` -> `NoSlot`, `0` -> `ProfileZero`; the gate's slot guard (designation refuses `profile_0`, any foreign write latches the stop) stays the real proof | `guard_profile_zero_and_missing_slot` |
| T9 | Click without the shown badge (D-068/D-070) | the badge of exactly this target, for this observation, with the logged advice number, on screen at least the dwell (never below 300 ms) and presented within 750 ms; no advice number = no click | `guard_badge_handshake` |
| T10 | Two clicks at once, click storms | `InFlight` compare-and-swap guard (released by `Drop`), minimum gap (floor 200 ms) and per-minute cap (ceiling 120); configuration is clamped, cannot remove the limit | `guard_second_click_in_flight_is_refused`, `guard_rate_limit`, `limits::tests`, `config_cannot_go_below_the_safe_floors` |
| T11 | Emergency stop | hotkeys and hook (dd-ui); `StopSignal` checked before the plan and again before the button; the STOP file (`%USERPROFILE%\dd-watch\STOP`) latches the stop when seen, an unreadable path counts as present; a reset needs the two-gesture `StopReset` (deleting the file is not enough) | `guard_stop_latched_and_stop_file`, `guard_unreadable_stop_path_counts_as_present` |
| T12 | Held button after an error, stop or panic | the gate's `Execution` records held input and releases on return, unwind, stop, mode change and the 2 s deadline; our own `ButtonUp` is always attempted after a down | `backend_failures_are_reported_and_up_is_always_attempted`; gate tests |
| T13 | User uses the PC at the same time | click only when the user has been idle 60 s (floor 30 s) or our own input is the last input on the PC; unreadable idle time = refuse (interim rule, section 5) | `guard_user_presence` |
| T14 | Auto-play without the user's start consent | `StartConsent::granted()` required for every click; default `NoConsent` | `guard_consent` |
| T15 | Backend abuse (keys, other buttons, our own chords) | backend implements mouse move + left button only; keyboard and other buttons are refused there and by the gate's forbidden list; events carry `OUR_EXTRA_INFO_TAG` so the gesture hook ignores them | backend code (Windows, unverified), `Execution::send` tests |
| T16 | Mis-click on a region (the map panel) | `MapPanel` is a region, never a target; walk-to-room targets stay refused until the map transform is measured (`WALK_MAP_TRANSFORM_CALIBRATED = false`) | `the_registry_flag_is_the_only_truth_for_ui_targets` |
| T17 | A coordinate recorded in the wrong place later | `Own::placement` is the single place; the docs parity test requires every button and every measurement procedure to exist in the docs | `the_design_doc_and_the_recon_doc_list_every_button_and_procedure` |
| T18 | Second backend / bypass of the gate | the backend trait has no caller except `Execution::send`; CI: `impl InputBackend for` only in `dd-ui` and `dd-act`, `SendInput` only in `crates/dd-act/src/win/input.rs`, keyboard-injection structures nowhere | CI guard (proposed change, P-2) |

Residual risks (not removed): the user-presence rule uses `GetLastInputInfo` (design.md 7 says it should not; P-5); the gate's confirm is per click, so a multi-click irreversible plan needs one confirm per click (P-6); `Screen`/`SubScreen` readers for most screens do not exist; first-use behaviour of `SendInput` against the game (SDL) is unverified (`M-ACT-0`).

## 4. The checks, in order (`Actuator::execute`)

1. One click in flight (`InFlight`), else `InFlight`.
2. `guards`: stop latched; STOP file; start consent; slot number (not `None`, not 0); observation issued by our clock and current.
3. `build_plan`; empty = `EmptyPlan`, nothing else runs. Step = progress or 0.
4. `Layout::resolve(target)`: verified or `TargetUnverified` / `UnknownTarget`.
5. `live()`: fresh screen read; screen equals the target's screen; sub-screen in the target's list; window facts; image; foreground and not minimized; per-monitor DPI aware; process bound to `(pid, start)`; client size measured; point mapped inside the client and the desktop; the window under the point belongs to the game process.
6. Badge handshake (section 7), user away, rate limit.
7. `MoveTo`; then `guards` and `live()` again, the point must not have moved; `ButtonDown`; hold 20-150 ms (default 60); `ButtonUp`; record the time and progress.

`perform` additionally redeems the gate permit (`actuate`), so the gate's own checks (stop epoch, mode generation, foreground and elevation, test-slot guard, fresh recognized phase, 2 s deadline) run before **every** event. A refusal inside `perform` is not a failure: no button event was sent and the gate's stop is not latched; a backend failure is a failure and latches it.

## 5. Safety-device mapping (design.md 7)

| Device | Where |
|---|---|
| Emergency stop (hotkey) | dd-ui `StopHotkeys`, `EmergencyStop`; `StopSignal` in `Actuator` |
| STOP file | `host::StopFile`, checked in `guards` (twice per click) |
| Release held input | gate `Execution` + our always-attempted `ButtonUp` |
| Single-step mode | gate `AssistMode::SingleStep`: every action needs a hardware confirm; `Actuator` needs a permit, so it cannot run without one |
| F10-start consent (D-081) | `StartConsent` trait (interface only; `feature/f10-start` implements it, this crate does not duplicate it); required for every click |
| ConfirmGate default-confirm for irreversible kinds | gate policy + `ClickPlan::validate` (a commit click only in a confirm-only kind) |
| Foreground / same process | `live()` |
| Badge before click (D-068/D-070) | `BadgeSource` handshake, section 7 |
| Result check | anomaly counter (3-5 wrong-screen/process reads in a row latch the stop); the next observation's screen check is the result check of a multi-step plan |
| Rate limit | `limits.rs` |
| User intervention | interim: idle-time rule (T13). Design.md 7 asks for low-level mouse and keyboard hooks that ignore injected input; the keyboard hook exists, a mouse hook does not (P-5) |
| Spare slot | slot number in the request + gate slot guard |
| Not run as admin | gate (`not_elevated` precondition) |

## 6. Click-target inventory

`Effect`: **ui** = pure UI (select, open, close), **play** = normal play inside the risk the gate already accepts for auto-eligible kinds (a combat attack, a step), **COMMIT** = irreversible (spends or consumes, removes a hero, leaves the dungeon, permanent choice; "irreversible" column of the request). A COMMIT click is only ever part of a plan of a kind the gate never runs without the user's confirm. Position column of the second table: every `Own` button is **unmeasured** (`placement` returns `None`), so each one is refused until its measurement procedure (`docs/phase0-recon.md`, "User PC experiments for dd-act") is run and recorded. "Sub-screens" are the sub-screens in which the click is valid; no reader produces them yet, so a button that needs one is refused until the reader exists. The first table is the `dd-ui` registry (position and `verified` flag live there and nowhere else).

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
| `inventory_1`..`inventory_4` | dungeon | ui | yes | out-of-combat item use, curio with item |
| `inventory_5`..`inventory_16` | dungeon | ui | **no** | same |
| `inventory_1`..`inventory_16` | combat | ui | **no** (D-075 review B1) | combat item use |
| `trinket_1`, `trinket_2` | dungeon | ui | **no** | not used by a plan yet |
| `walk_target_1`..`walk_target_3` | dungeon | play | **no**, and refused even if flagged until `WALK_MAP_TRANSFORM_CALIBRATED` | walk by map rank |
| `popup_dismiss_close` | popup | ui | yes (position; click result pending, D-073) | dialog_choice `close` |
| `popup_dismiss_continue` | popup | ui | **no** | dialog_choice `continue` |
| `loot_take_all` | popup | ui | yes | dialog_choice `take_all` |
| `next_or_return` | popup | ui | yes | dialog_choice `next`, navigate on a popup |
| `embark_or_prepare` | town | ui | yes (hamlet view) | navigate `prep`; plan additionally requires sub-screen `Hamlet` |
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
| `dungeon.camp` | dungeon_explore | play | - | M-ACT-7 | Hallway, Room |
| `dungeon.retreat` | dungeon_explore | COMMIT | - | M-ACT-6 | Hallway, Room, MapPanel |
| `dungeon.retreat_confirm` | popup | COMMIT | - | M-ACT-6 | PopupConfirm |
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
| `town.dismiss_confirm` | popup | COMMIT | - | M-ACT-11 | PopupConfirm |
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
| `town.spend_confirm` | town | COMMIT | - | M-ACT-10 | Blacksmith, Guild |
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
| `camp` | dungeon | camp button | |
| `abandon` | dungeon | retreat button, confirm dialog | two COMMIT clicks, two confirms |
| `enter_boss` | dungeon | boss door | |
| `meal` (`tier`) | camp | meal button (lookup `meals[tier]`) | |
| `camp_skill` (`hero`, `skill`, `target`) | camp | hero, skill, [target hero] | |
| `end_camp` | camp | end button | |
| `dialog_choice` (`button`, `index`) | popup | close / continue / next / take_all / ok / yes / no / choice n | |
| `navigate` (`screen`, `panel`) | town hamlet / popup / dungeon panel / prep stage | building hotspot, embark button, roster, back, panel switch, proceed | pure UI only (checked) |
| `recruit` (`offer`) | town | [stage coach], card, confirm | |
| `dismiss_hero` (`hero`) | town | [roster open], hero row, dismiss, confirm | |
| `treat` (`building`, `activity`, `hero`, `slot`) | town | [building], slot, hero, activity, confirm | disease/quirk picks not mapped (no plan) |
| `upgrade` (`building`, `node`) | town | [building], node, confirm | |
| `spend` (`kind` weapon/armour/skill, `hero`, `level`/`skill`) | town | [blacksmith or guild], hero, item, confirm | |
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

- **P-1 (top priority, user decision): widen `auto_eligible`.** Today `ActionKind::auto_eligible` is true only for combat `skill`/`move`/`pass` (design.md 7: everything else always needs the confirm key). With that floor, dungeon walking, popups, town and prep need one hardware confirm per click, which defeats "operation first". Proposal: allow a **setting** (default off) that makes the reversible out-of-combat kinds auto-eligible: `walk`, `navigate`, `choose_quest`, `set_party`, `equip`, `camp`; never any kind with a COMMIT click. Needs ADR/design.md 7 change and the user's recorded approval (ConfirmGate depth is already an open user decision).
- **P-2: CI exemption** for `SendInput` in `crates/dd-act/src/win/input.rs` only (plus a guard for `impl InputBackend for`, keyboard injection structures nowhere). Applied in this PR's `.github/workflows/ci.yml`; needs security sign-off.
- **P-3: `dd_ui::control::InputBackend` + `SafetyRoot::install_with_backend`.** The seal ("the only backend refuses everything") moves from a private trait to a documented single entry; every event still passes `Execution::send`.
- **P-4: a reversible `dismiss_popup` kind** (dd-core change). Without it a tutorial popup close is `dialog_choice`, which dd-core classes irreversible, so each popup costs one confirm even under P-1.
- **P-5: user-intervention detection** with `WH_MOUSE_LL` / `WH_KEYBOARD_LL` ignoring injected input (design.md 7), replacing the `GetLastInputInfo` interim rule. Needs `SetWindowsHookEx` in `win32/safety.rs`.
- **P-6: one confirm per plan** instead of per click for multi-click irreversible plans (treat, provision x N, abandon). A gate change; each click would still need its own badge.
- **P-7: keyboard path.** Walking by `A`/`D` and `Tab` may be the only way to move in a hallway if click-to-move does not exist (`M-ACT-3` decides). The backend refuses keys today; adding keys is a separate security-reviewed change.

## 9. Test plan and results

Unit tests in each module (53+ in `dd-act`, all on Linux): geometry and normalization round trips; the registry lookup (verified, unverified, region, unknown); every plan kind with positive and negative cases; a pseudo-random corpus of 120 000 actions over every screen and sub-screen asserting that each buildable plan satisfies the invariants and that the gate's policy makes every plan with a commit click confirm-only; `validate` mutation checks (each invariant broken by hand is caught); the actuator's negative tests listed in section 3, each also asserting that **no event reached the sink**; positive tests with the real registry (pass, skill then target across two observations). Mutation procedure used before the hand-off: delete one check at a time in `execute` (foreground, process, DPI, size, point owner, stale version, foreign version, profile_0, consent, badge version/number/dwell/age, user presence, rate limit, in-flight, stop, STOP file, screen, sub-screen) and confirm that the matching test fails (recorded in the PR).

Not testable on Linux and **unverified until the first run on the PC** (`M-ACT-0`): `SendInput` acceptance by the game, absolute-coordinate mapping on the real desktop, DPI awareness, `GetLastInputInfo`, `pid_at`, process image path, the permit/`actuate` wiring with a live gate (the gate itself is covered by `dd_ui::control` tests with a fake environment).

## 10. Measurements the head must take

See `docs/phase0-recon.md`, "User PC experiments for dd-act": `M-ACT-0` (window, DPI, `SendInput`, desktop mapping, process image), `M-ACT-1` (combat leftovers: enemy ranks 3-4, retreat, combat inventory), `M-ACT-2` popups, `M-ACT-3` dungeon movement, doors and the map transform, `M-ACT-4` curios, traps, obstacles, loot, `M-ACT-5` dungeon panels, hero portraits, inventory 5-16, `M-ACT-6` retreat, `M-ACT-7` camp, `M-ACT-8` hamlet and stage coach, `M-ACT-9` treatment buildings, `M-ACT-10` blacksmith, guild, nomad wagon, upgrades, `M-ACT-11` roster and dismissal, `M-ACT-12` prep: quest, party, trinkets, provisions, embark.
