# Safety-gate review: ConfirmGate, permits, EmergencyStop, Actuator hook (2026-12-11)

Independent opus/high review of the M-7 rewrite of `crates/dd-ui/src/control.rs` (commit cb14e90, plus a969de2). This is the review that `docs/HANDOFF.md`, D-050 and `docs/design/dd-hud.md` 8/12 require before any Actuator. The reviewer did not write this code.

Inputs:
- `CLAUDE.md` rules 1, 2 and 6
- `docs/design.md` 7
- `docs/design/dd-hud.md` 6 and 8
- `docs/reviews/2026-12-10-hud-review.md` M-7 and section 4
- `crates/dd-ui/src/{control,hotkeys,model,lib}.rs`, `crates/dd-core/src/{action,legal}.rs`, `crates/dd-app`

Tags: [code] read in the source; [test] shown by a test in `crates/dd-ui/tests/safety_gate_vulns.rs`; [guess] not verified.

## 1. Summary and verdict

**Verdict: NO-GO for any Actuator, and no input injection of any kind.** The interfaces are much better than v0, and most of M-7 is closed at the type level. Six blockers remain. Two are concrete bypasses of the single-step confirmation and of single use (B-1, B-2), each shown by a failing test. The other four are design gaps: the gate's guarantees still rest on callers behaving correctly (B-3), on "user" gestures that code or injected input can produce (B-4), on a self-reported test-slot flag (B-5), and on the Actuator thread returning before held input is released (B-6). Today nothing sends input: no `SendInput`/`keybd_event`/`mouse_event`/`PostMessage` exists anywhere in `crates/` [code]. So the current HUD-only product is **not** at risk, and no finding blocks the overlay work.

Wiring: nothing in `dd-app` (or anywhere else) uses `dd_ui::control` yet. `SafetyRoot::install`, `install_panic_stop`, `Gate::new` and `actuate` have no non-test callers [code]. The hotkey/hook service that would feed `SafetyStatus` and call `EmergencyStop::trigger` does not exist. Everything below is therefore a review of the interfaces and of the obligations they place on future callers.

What is right [code]:
- The stop is lock-free (`AtomicU64`, SeqCst CAS), so it can be triggered from any thread. A hung actuator, a held gate lock or a hung precondition check cannot block it (`control.rs:107-119`).
- The epoch latch closes the trigger/reset race (`:165-180`).
- A reset never resumes automation: `effective` drops to Advice on any epoch change and clears pending requests (`:575-586`).
- There is no public `EmergencyStop` constructor and no `Default`. `SafetyRoot::install` runs once per process (`:220-225`).
- `Permit`, `ConfirmRequest`, `ConfirmPress` and `Execution` have private fields. `Permit` is not `Clone`. `Execution` borrows the gate, so it cannot outlive it.
- Requests are bound to gate id, action identity (kind and params, label ignored, `dd-core/src/action.rs:59-63`), state version, stop epoch, creation time and expiry. They are removed before validation, so every failed confirm also consumes the request (fail-closed, `:715`). Only the newest request is live.
- Poisoned gate lock leads to a triggered stop. A poisoned status mutex leads to a denial (`:317-326`, `:566-571`).
- Unknown kinds are denied. The confirm list is checked before the auto list. The irreversible floor cannot be removed through the API (`:381-389`).
- `SafetyStatus` defaults to "nothing satisfied". It rejects future heartbeats (`t <= now`) and uses saturating time arithmetic (`:300-303`).
- `actuate` calls `release_all_held` on every exit path through a drop guard, including unwind. The release profile keeps `panic = "unwind"` (`Cargo.toml` `[profile.release]`).
- No `unsafe` in `control.rs` or `hotkeys.rs`.

## 2. Findings

### Blockers (before the first Actuator)

**B-1 A permit minted in Auto stays valid after a mode change, so it runs in SingleStep without a confirm press** [test `auto_permit_must_not_run_after_mode_change`]. `Permit` binds gate, action, version, stop epoch and expiry, but not the mode it was minted under (`control.rs:470-476`). `begin` only checks that the *current* mode is SingleStep or Auto (`:798-804`). `cycle_mode` Auto -> Advice clears pending requests but does nothing to outstanding permits (`:644-648`), and neither does `set_advice` (`:597-603`). Sequence: Auto `Allow(p)`, then the user presses the cycle key twice (Auto -> Advice -> SingleStep) within the TTL. `actuate(p)` succeeds: input runs in SingleStep with no confirmation. Fix:
- Add a `mode_gen: u64` to `GateInner`, bumped on **every** mode change and on every stop epoch change.
- Bind permits and requests to it, and require equality in `begin`, in `take` and in `Execution::before_input`.
- A permit minted by `Allow` must also require `mode == Auto` at redemption.

**B-2 Single use per permit, but not per state: the same action can run twice on one state version, and versions can go backwards** [test `at_most_one_execution_per_state_version`]. In Auto, `propose` mints a fresh permit on every call (`:689-695`). Two calls with the same action and version give two permits, and both execute. `StateVersion` is a `pub` tuple struct (`:399`) supplied by the caller at `propose`, at `confirm_action` and at `actuate`. The gate neither records nor orders versions, so `StateVersion(4)` is accepted after 5 was executed. The binding therefore only holds if the caller supplies honest, fresh versions. With saves-only reading the version may well **not** change after an in-battle action (battle-time save timing is unknown, HANDOFF E3/E4). A loop that re-proposes before it re-observes the game would then repeat the input. Fix:
- The gate records `last_executed: Option<StateVersion>` and refuses any permit, request or redemption with `version <= last_executed` (strictly monotonic, at most one execution per observed state).
- Better: the gate reads the version itself from a sealed `StateClock` that only the observation pipeline advances, instead of trusting arguments.
- Make the `StateVersion` field private.

**B-3 Enforcement is still largely honor-system (M-7 (a) moved down one level)** [code; the test file's `AlwaysReady` shows it]:
- `SafetyPreconditions` is a public, unsealed trait. `Gate::new` (`:543`) is public, takes any implementation and any `KindPolicy`, and can be called any number of times. Any crate can build a gate whose preconditions always pass, as the review's own tests do in four lines. Several gates means several independent modes, while the HUD shows only one.
- `Execution::before_input` (`:843`) is a check the Actuator is *asked* to call before every event. Nothing makes it call it, and nothing stops an Actuator from sending input outside `perform` (in `new`, in `release_all_held`, or from another thread).

Fix:
- Seal the precondition trait (private supertrait). The gate's preconditions become the crate's own `SafetyStatus`, fed only by the hotkey/hook service capability.
- Create the one gate in `SafetyRoot::install` (or require a `&GateLicense` from it), so there is exactly one gate per process.
- Invert the Actuator API: the OS input function lives only in `dd-act`, behind `Execution::send(&self, event) -> Result<(), GateError>`. That method performs the before-input checks itself and records held keys and buttons. The Actuator then describes events and never calls `SendInput`.
- Enforce this with `clippy.toml` `disallowed-methods` for `SendInput`/`keybd_event`/`mouse_event`/`PostMessage*`/`SendMessage*` everywhere except that module, plus a CI grep.

**B-4 "User" gestures can be produced by code or by injected input**:
- `ConfirmKey::press(at)` (`:196-201`) takes an arbitrary caller-chosen time and can be called any number of times by any holder. Two consequences: the `StalePress` check (`:725`) is only as good as the caller's timestamp, and any code that has `&ConfirmKey` (the auto loop, for instance) can confirm its own requests.
- `StopReset::request` and `confirm_by_user` (`:157-180`) can be called back to back in one expression (the unit tests do exactly that, `:1286-1288`). Nothing requires a user gesture, a minimum delay or that the request came from the settings window.
- The planned hotkey mechanism, `RegisterHotKey`, also fires for synthesized keystrokes [guess, standard Win32 behaviour; check in E6]. A future Actuator, or any other program, that types the Confirm chord would confirm its own action. One that clicks the reset dialog's button would clear the stop.

Fix:
- Accept Confirm and reset gestures only from the low-level hook path, which rejects `LLKHF_INJECTED`/`LLMHF_INJECTED` events. Stamp presses with the OS event time (`KBDLLHOOKSTRUCT.time`, mapped to `Instant` once), not with "now at processing".
- Make `ConfirmPress` and a new `UserGesture` constructible only inside that hook module.
- `confirm_by_user` takes a `UserGesture` dated at least ~1 s after `request`. Reset is allowed only while no stop chord is held.
- The Actuator's event vocabulary must never contain the stop, Confirm or cycle chords. Refuse them in `Execution::send`.

**B-5 The spare-slot rule ("only test in a spare save slot, never `profile_0`") is a self-reported boolean** (`SafetyStatus.test_slot`, `:280-282`, all fields `pub`). Anything holding the `Mutex<SafetyStatus>` can set it, and nothing derives it. Even a correct derivation from `dd-save`'s `ProfileSelector` (which refuses `profile_0` on resolved paths) only proves which profile **we read**, not which profile **the game has loaded**. The game can be running the real campaign while we read `profile_1`. Fix:
- `test_slot` becomes a private fact computed by a `TestSlotGuard`. The guard takes a user-designated allow-list of slot ids, with `profile_0` hard-denied in development builds. It checks that the slot resolves through `ProfileSelector`.
- The guard also checks, continuously, that the game writes only to that slot. Snapshot the mtimes and sizes of every `profile_*/persist.*` file at auto-play start. Any write outside the designated slot, and any write at all to `profile_0`, triggers the stop. The designated slot must have been written by the game in this session (dungeon load writes `persist.map/raid/roster` within ~20 ms [reported, E3]) before the first permit.
- This needs an E-experiment on the user's PC (rule 8): which files the game touches when a slot is loaded.

**B-6 Release of held input depends on the actuator thread returning** (`:879-907`):
- `release_all_held` runs only when `perform` returns or unwinds. If `perform` blocks (a hung `SendInput`, a sleep, a deadlock), a stop on another thread latches correctly but nothing releases a held key or button until the thread wakes.
- `ReleaseOnDrop` does not latch the stop on unwind. `install_panic_stop` (`:239`) is never called by anything. A later `std::panic::set_hook` anywhere (a library, a test harness) silently removes it.
- `release_all_held` "must not panic", but a panic there during unwind aborts the process with keys held.
- A future `panic = "abort"` profile would remove all release guarantees without notice.

Fix:
- Keep the set of held keys and buttons in a gate-owned registry (filled by `Execution::send`, B-3).
- Run a stop subscriber or watchdog thread that, on trigger **or** after a per-`perform` deadline (e.g. 2 s), sends the key-up/button-up events for that registry itself.
- Latch the stop in the drop guard when `std::thread::panicking()`.
- Have `SafetyRoot::install` install the panic hook (and check it at each permit by a hook-generation counter, or document it loudly).
- Add `#[cfg(panic = "abort")] compile_error!(...)` in the Actuator crate.
- Document the residual risk: if the process is killed, keys stay logically down until the next physical press [guess].

### Major

**M-1 Expiry trusts the caller's clock** [test `expired_permit_with_stale_caller_clock`]. `propose`, `confirm_action`, `confirm_auto`, `cycle_mode` and `actuate` all take `now: Instant` from the caller. Only `before_input` reads `Instant::now()` (`:849`). A loop that captured `now` once keeps an expired permit alive forever. `Instant` is monotonic, so there is no wall-clock rollback, but a stale argument *is* a rollback. Fix: the gate reads an injected `Clock` (`Instant::now` in production, a fake clock in tests) and never takes `now` as an argument. Also, `confirm_action` re-arms the permit's expiry from the confirm time (`:763`), so the action can run up to 2 x TTL after it was shown. Cap the permit expiry at `request.expires`, or use a much shorter permit TTL (e.g. 1 s).

**M-2 Leaving Auto does not halt an action in progress** [test `leaving_auto_halts_the_running_action`]. `before_input` checks the stop epoch and preconditions, not the mode (`:843-851`). After `set_advice` or the cycle key, the remaining events of the running action are still sent. The user expects "back to advice" to mean "no more input". Fix: check `mode_gen` (B-1) in `before_input`.

**M-3 An Actuator failure or panic leaves automation running** [test `actuator_failure_or_panic_stops_automation`]. After `ActuateError::Failed` (partial input may have reached the game), the gate stays in Auto, and the next `propose` gets `Allow`. A panic in `perform` latches the stop only if the app remembered `install_panic_stop`. design.md 7 "Result check" asks to stop, not retry. Fix: in `actuate`, any `Failed`, any precondition failure after the first event, and any unwind trigger the stop (or at least drop to Advice and record a "last safety stop" note for the HUD).

**M-4 The irreversible floor is spelling-sensitive and incomplete; kinds are untyped** [test `floor_is_not_bypassed_by_spelling`]. `CONFIRM_FLOOR` (`:333`) compares exact strings:
- `with_auto("Retreat")` or `"retreat "` makes that spelling auto-ok. If any enumerator or brain ever emits it, it runs without confirmation.
- The floor lacks most of design.md 7's deny-list: selling/discarding items and trinkets, permanent upgrades, entering a boss or final dungeon, risky curios, permanent dialog choices. `with_auto(any)` (`:369`) lets settings make any of these auto-ok.
- M-7 (e) is still open: no typed kinds and no context, so a dungeon-walk `"move"` or a camp `"skill"` would be auto-ok.

Fix: a `#[non_exhaustive]` typed `ActionKind` + `Context` in `dd-core` with an exhaustive `match` for the floor. Settings may only add to the confirm side; the auto side is code-only (`with_auto` stays test-only or `pub(crate)`). Until then, normalize (ASCII-lowercase, trim) and deny any kind that is not exactly lowercase and trimmed.

**M-5 The user does not see what they confirm; "shown" is approximated by "created"** [test `confirm_text_shows_what_will_run`]:
- The request binds kind and params, but its message is `gate-needs-confirm` with only `action = kind` (`:613`, `locales/en/hud.ftl:56`). The user is asked to confirm "skill", not "Smite on rank 1". The binding to "the exact displayed action" holds for the data, not for what the user sees.
- `created` is stamped at `propose`. If the HUD renders the new request 100 ms later, a press made in that gap (aimed at the previous request, which was just withdrawn) confirms the new one.
- `HudModel` has no field for a pending request, and `HudModel.mode` (`model.rs:128`) is a free `pub` copy that can disagree with `Gate::mode()`.

Fix:
- The message carries the action's label key and every target.
- Add `Gate::mark_shown(req_id, at)`, called by the renderer after the frame containing the request is presented. Accept presses only from `shown_at + ~300 ms` (minimum dwell).
- The HUD reads its mode pill and pending request from the gate each frame.

**M-6 Rule 2 (`enforce_legal`) is not enforced at the gate.** `propose` accepts any `Action` (`:670`). Nothing proves the action came out of `enforce_legal` for the current observation. Fix: `dd-core` returns a `LegalAction` newtype (private field, constructible only by `enforce_legal`, carrying the observation's version), and `propose` takes only that. This also gives B-2 its version source.

**M-7 Foreground and screen checks are cached facts.** `game_foreground` is a `pub bool` in a status struct (`:279`), checked before each event only as fresh as its last writer. design.md 7 asks "before every input: game window in front **and the recognized screen is the expected one**". There is no screen-recognition precondition at all. Fix: per event, compare `GetForegroundWindow()` with the tracked game window live (inside `Execution::send`). Add a recognized-screen precondition with its own freshness timestamp. Make `SafetyStatus` fields private, writable only through the service capability.

### Minor

- **m-1 TTL overflow panics inside `propose`** [test `huge_ttl_does_not_panic`]. `Gate::new` accepts `Duration::MAX`; `now + self.ttl` (`:625`, `:694`, `:763`) panics while the gate lock is held. It fails closed only by accident (poisoned lock leads to a stop). Fix: clamp TTL to `(0, DEFAULT_TTL]` in `new` and use `checked_add` with a deny result.
- **m-2 The reset/trigger race test is weaker than it looks** (`control.rs:1328-1340`). In every interleaving the trigger leaves the stop latched, so `is_stopped() || res.is_ok()` is always true, `assert_ne!(epoch, before)` is trivially true, and the `if !is_stopped()` branch is dead. A reset that blindly stored "not stopped" after the trigger would still pass the loop (the single-threaded part above it does catch that bug). Fix: assert `r.stop.is_stopped()` unconditionally after `join`.
- **m-3 Missing negative tests**:
  - Poisoned gate lock triggers the stop.
  - Poisoned `Mutex<SafetyStatus>` denies.
  - Preconditions lost **during** `perform` stop the next event (only the stop is tested mid-perform).
  - `confirm_auto` with an expired request, a stale press or a stop.
  - `propose` while stopped (only `cycle_mode` is checked).
  - `set_advice` invalidates permits (B-1).
  - `compile_fail` doctests proving `Permit`/`ConfirmPress`/`Execution` cannot be constructed or cloned outside the module (no new dependency needed).
- **m-4 Usability that can turn into unsafe workarounds**: every `NeedsConfirm` clears all pending requests (`:630`). An auto loop that re-proposes at observation rate withdraws the request the user is about to confirm, and the press fails with `UnknownRequest`. Make `propose` idempotent for the same action and version (return the live request).
- **m-5 Placement**: the gate still lives in the rendering crate (review M-7 suggestion). Move it to `dd-act` with the Actuator. `dd-ui` should only display gate state.
- **m-6 Power and focus events**: invalidate all permits and requests (bump `mode_gen`) on system resume, session lock and game-window focus loss. Whether `Instant` advances across sleep on Windows is not checked here [guess].
- **m-7 Arithmetic**: epoch wraps after 2^63 triggers (`:113`) and `next_id` after 2^64 requests, which is not reachable. There are no other integer or time overflows besides m-1. `HEARTBEAT_MAX_AGE` uses saturating arithmetic.

## 3. Go/no-go checklist for the first Actuator

All must be true. Each needs a test (unit, plus E6 on the user's PC where marked) and an independent re-review of the gate + Actuator diff.

1. [ ] B-1 fixed: permits and requests bound to a mode generation; mode change and focus loss invalidate them; `before_input` checks it (M-2).
2. [ ] B-2 fixed: at most one execution per state version, strictly monotonic versions, version source owned by the observation pipeline (with M-6 `LegalAction`).
3. [ ] B-3 fixed: one gate per process from `SafetyRoot`, sealed preconditions, `Execution::send` is the only path to the OS input API, enforced by `clippy.toml` disallowed-methods plus a CI grep.
4. [ ] B-4 fixed: Confirm and reset accepted only from the low-level hook with the injected flags rejected, OS-time stamped, minimum dwell; the Actuator can never send stop/Confirm/cycle chords. E6: injected Ctrl+Shift+Enter does **not** confirm; injected Pause **does** stop (fail-safe direction).
5. [ ] B-5 fixed: test-slot guard (allow-list, `profile_0` hard-denied, live check that the game writes only the designated slot, any `profile_0` write leads to a stop). An E-experiment documents the per-slot write pattern.
6. [ ] B-6 fixed: gate-owned held-input registry, a stop/watchdog thread that releases on trigger and on a per-perform deadline, stop latched on unwind, panic hook installed by `SafetyRoot`, `compile_error!` under `panic = "abort"`. E6: stop while a button is held releases it within 100 ms even with `perform` blocked.
7. [ ] M-1 gate-owned clock, permit expiry capped at request expiry.
8. [ ] M-3 failure/panic leads to a stop; M-4 typed kinds + context + full design.md 7 floor; M-5 full action text + `mark_shown` + dwell; M-7 live foreground + recognized-screen precondition.
9. [ ] The hotkey/hook service exists. It registers every stop chord (D-039, user-approved) and feeds a heartbeat; a missing heartbeat denies (test kills the thread).
10. [ ] design.md 7 devices that are not in this module, all present: user-intervention detection via LL hooks ignoring injected input plus our `dwExtraInfo` tag; result check leading to a stop; rate limit; per-session spend caps; save-folder backup at start (outside the game folder); full logging.
11. [ ] Not elevated (checked, not assumed); the game not elevated either.
12. [ ] All `#[ignore]` tests in `crates/dd-ui/tests/safety_gate_vulns.rs` un-ignored and passing; m-2/m-3 tests added.
13. [ ] User approval of D-039 (hotkeys), D-050, and HANDOFF pending decision 6 (how far irreversible actions may run without confirmation). The first runs are SingleStep only, on a spare slot, with the user present.

## 4. Verdict

No-go. Interface-level M-7 items (a)-(d), (f) are addressed in shape. B-1 and B-2 are real bypasses in the current code. B-3 to B-6 mean the gate cannot yet *enforce* what it promises against a buggy Actuator or app loop. (e) typed kinds and (g) the spare-slot rule are not really closed (M-4, B-5). D-050 stays **proposed**; this review does not justify accepting it. The HUD/advice work may continue unaffected, since nothing sends input.

## 5. Tests added

`crates/dd-ui/tests/safety_gate_vulns.rs`: 8 tests, all `#[ignore]`. Each asserts the secure behaviour and **fails today** (checked with `cargo test -p dd-ui --test safety_gate_vulns -- --ignored`: 0 passed, 8 failed, each at its security assertion). They cover B-1, B-2, M-1, M-2, M-3, M-4, M-5 and m-1. B-3 is shown by the `AlwaysReady` helper the tests themselves need. B-4 to B-6 need APIs that do not exist yet and are described above. No production code was changed.

## 6. Fix status (2026-12-11, by the safety-interface owner; not an independent review)

The fixes below are **claimed by the implementer** and need the independent opus/high re-review this review asks for. D-050 stays **proposed**; the verdict above stays no-go until that re-review. Design summary: `docs/design/dd-hud.md` 8.

| Finding | Status | How |
|---|---|---|
| B-1 | fixed (interface) | Mode generation bumped on every mode change/stop/`set_advice`/`invalidate_all`; requests, permits and executions bound to it; Allow permits need Auto at redemption. `vuln_b1_*` |
| B-2 | fixed (interface) | `dd_core::StateClock`/`StateVersion` (unforgeable, monotonic, per clock); gate refuses foreign, non-current and already-executed versions; one permit per version per generation; one live permit. `vuln_b2_*` |
| B-3 | partly | One gate per process from `SafetyRoot::install` (no public constructor); preconditions sealed (no public trait); `Execution::send` is the only path to a sealed backend that refuses everything. Open: `clippy.toml` `disallowed-methods` + CI grep for `SendInput`/`keybd_event`/`mouse_event`/`PostMessage*`/`SendMessage*`, and moving the gate to `dd-act` (m-5) |
| B-4 | fixed (interface), E6 open | `UserGesture` only from the `GestureFilter`, fed only by the `WH_KEYBOARD_LL` procedure; injected/tagged events, injected modifiers, stale OS time, repeats and presses while DD1 is not in front never confirm; reset needs two gestures >= 1 s apart and no held stop key; Actuator cannot send modifier/Windows/stop keys. Driver-level injection is a documented residual risk |
| B-5 | fixed (interface), E-experiment open | `SlotControl`/`TestSlotGuard` over `dd-save` detection + `ProfileSelector`; `profile_0` hard-denied; any write outside the slot latches the stop; slot must be written by the game first. Which files the game touches per slot load still needs the PC experiment (rule 8) |
| B-6 | fixed (interface), E6 open | Gate-owned held registry, watchdog (stop / mode change / 2 s deadline) releasing while `perform` blocks, drop guard on return/unwind, stop latched on panic, panic hook installed by `SafetyRoot`, `compile_error!` under `panic = "abort"` |
| M-1 | fixed | Gate reads its own `Instant`; TTL clamped; permit <= 1 s and <= request expiry |
| M-2 | fixed | `send` checks the generation before every event; watchdog releases on a mode change |
| M-3 | fixed | Backend failure, forbidden input, preconditions lost after the first event, deadline and panic latch the stop (`GateView::last_safety_stop`) |
| M-4 | fixed | `dd_core::ActionKind` (canonical spelling only, exhaustive `is_irreversible`/`auto_eligible` with phase); auto side code-only |
| M-5 | mostly | Text shows kind + every parameter + state version; `mark_shown` + 300 ms dwell; `Gate::view()` and `HudModel::sync_from_gate`. Open: the HUD does not draw the pending request yet |
| M-6 | fixed | `propose` takes only `LegalAction` (made only by `enforce_legal_at`) |
| M-7 | fixed (interface) | Foreground + game elevation read live from the OS per check; recognized-screen precondition with freshness and phase; facts private |
| m-1 | fixed | clamp + `checked_add` |
| m-2 | fixed | race loop asserts the stop is latched after every join |
| m-3 | fixed | negative tests listed in `dd-hud.md` 8; `compile_fail` doctests for `UserGesture`, `Permit` clone, `StateVersion`, `LegalAction` |
| m-4 | fixed | `propose` idempotent for the live request |
| m-5 | open | gate still in `dd-ui` |
| m-6 | partly | `Gate::invalidate_all` exists; wiring to focus/lock/resume events is open |

Checklist (section 3) progress: 1 [x] interface (focus-loss wiring open); 2 [x]; 3 [ ] partly (disallowed-methods/CI grep, `dd-act` open); 4 [ ] interface done, E6 open; 5 [ ] interface done, slot-write experiment open; 6 [ ] interface done, E6 open; 7 [x]; 8 [ ] M-3/M-4/M-7 done, M-5 HUD drawing open; 9 [ ] (no hook/hotkey service thread yet; heartbeat-death test exists); 10 [ ] (intervention detection, result check, rate limit, spend caps, backup, logging not built); 11 [ ] code checks own and game elevation, E6 open; 12 [x] (all 8 converted and passing, m-2/m-3 added); 13 [ ] user approvals pending.
