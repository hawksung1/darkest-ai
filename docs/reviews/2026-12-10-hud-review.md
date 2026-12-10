# QA review: HUD / overlay v0 (`dd-ui`, `dd-app` advice + `dd-hud-demo`, `docs/design/dd-hud.md`)

Date: 2026-12-10. Reviewer: independent qa-reviewer (did not write this code). Code state: commit `e77491a` (= `publish/main`), clean tree.
Scope: `crates/dd-ui` (model, layout, renderer, text, i18n, display, anchors, hotkeys, `control` = ConfirmGate/EmergencyStop (D-050), `win32`), `crates/dd-app` (`advice::combat_model`, `bin/dd-hud-demo`), `docs/design/dd-hud.md`, and the matching parts of `docs/design.md` 7/11, `docs/roadmap.md`, `docs/windows-verification.md` 4, `docs/HANDOFF.md`, `docs/decision-log.md`.

Tags: **[code]** read in the code, **[data]** shown by running code in this review, **[src]** backed by a cited public source (paraphrased), **[guess]** reviewer judgement that still has to be checked on Windows.

## 0. What was run
- `cargo test -p dd-ui -p dd-app`: all pass (dd-ui 28 unit + 3 golden, dd-app 2). `cargo fmt --all --check`: clean. `cargo clippy -p dd-ui -p dd-app --features dd-ui/win32-typecheck,dd-app/win32-typecheck --all-targets -- -D warnings`: clean. There is no Windows build or run here, so every Win32 point below comes from reading the code plus the cited docs.
- Probes run as a throwaway integration test, deleted afterwards and not committed. They covered golden sensitivity to small model changes, NaN/inf/out-of-range probabilities, extreme sizes (1x1, 1x10000, 10000x1, 64x64, 100x30), NaN/inf/0/negative `LayoutOptions`, 60 notes at 720p, a 20,000-character label, and the Korean catalog without a fallback font.
- `dd-hud-demo --no-window` with `--rollouts 0/200/2000` took 0.07 / 0.07 / 0.13 s on the synthetic fight. With 200 rollouts it shows **"100%"** fight win.
- Font provenance: `sha256sum` of both `.otf` files matches `PROVENANCE.md` and matches the Debian `fonts-inter` 4.0+ds-1 files installed in this sandbox (`/usr/share/fonts/opentype/inter/`). The fontTools name table gives `Version 4.000;git-a52131595`, copyright "The Inter Project Authors", license description OFL-1.1 (nameID 13/14). **Provenance and SHA claims verified.**
- No-injection check: grep over all crates (except vendored `ddsavelib`) finds none of `SendInput`, `keybd_event`, `mouse_event`, `PostMessage`, `SendMessage`, `SetWindowsHookEx`, `OpenProcess`, `Read/WriteProcessMemory`, `CreateRemoteThread`, `LoadLibrary`, `SetWindowLong`, `SetForegroundWindow`, `AttachThreadInput`, `RegisterHotKey`, `SetParent`, `BitBlt`, `PrintWindow`. The only calls that touch the game window are read-only queries (`FindWindowW`, `IsWindow`, `IsIconic`, `GetClientRect`, `ClientToScreen`, `DwmGetWindowAttribute`, `GetWindowRect`, `GetWindowLongW(GWL_STYLE)`, `MonitorFromWindow`, `GetDpiForWindow`). **Confirmed: nothing is injected into, or opened in, the game process** [code].

## 1. Verdict
**Accept v0 as an advice-only demo for the user's Windows check (no blockers). It is not ready to ship as the product HUD, and D-050 is not yet ready to back any Actuator.**
- Win32 layer: I found no unsafety bug. GDI objects are selected and deselected in the right order and freed in `Drop`. `GetDC` and `ReleaseDC` are paired. `Overlay` holds raw handles, so it is `!Send` and `DestroyWindow` stays on the creating thread. `wndproc` cannot panic. The click-through and no-focus flags are correct by construction: `WS_EX_LAYERED|TRANSPARENT|NOACTIVATE|TOOLWINDOW|TOPMOST`, `SW_SHOWNOACTIVATE`, `SWP_NOACTIVATE`. With `LAYERED|TRANSPARENT` the system skips the window in hit testing, so no cross-process hit-test round trips happen. The demo cannot block the user's input or crash the game [code]. The real behaviour is still [unverified] until the user runs `docs/windows-verification.md` 4.
- Before the product HUD: fix M-1 to M-6. Before any Actuator: M-7 (the Phase 3 gate list in section 4). D-039: decide per M-8.

## 2. Findings

### Blockers
None for the current scope (overlay only; no input is sent). M-7 is a **blocker for Phase 3**: no Actuator may use `dd_ui::control` until M-7 is closed.

### Major

**M-1 Golden tests are too loose to catch wrong numbers or reordered rows** (`crates/dd-ui/tests/golden.rs:89-90`, design `dd-hud.md` 10). The test allows up to w*h/2000 pixels with a channel difference above 2 (0.05%). [data] The following changes all **pass** the golden test at 1080p:
- top action 46% -> 47%: 523 px differ, limit 1036
- fight 83% -> 84%: 224 px
- rows 6 and 7 swapped: 938 px
- mode pill Advice -> Auto-play: 753 px
- latency 3.4 -> 3.5 ms: 121 px
- "Move to rank 2" -> "rank 3": 51 px

At 4K they pass with an even wider margin. Only removing a whole "uncalibrated" badge was caught at every size. The design claim "real layout changes move many pixels" is wrong for exactly the content that matters. Fix:
- Add a **structural snapshot** of the `Scene` (text runs with content, rounded positions, rect list) compared exactly. That catches content and layout changes independent of float raster noise.
- Keep the pixel golden for raster regressions only, with a limit of about 20-50 px or 0.002%, and look at the max channel diff as well.
- Add a mutation test asserting that a 1-point probability change fails the comparison.
- Note that the goldens have never been confirmed to pass on CI `windows-latest`. Check that run.

**M-2 Rule Brain softmax shown as "policy %", and a heuristic shown as "value"** (`crates/dd-app/src/advice.rs:115`, `:164`). `combat_model` uses `ScoreKind::Probability` for `RuleBrain`. That Brain's numbers come from a softmax over hand-set heuristic scores with an arbitrary T = 0.25 (`dd-brain/src/rule.rs:18-39`, `docs/design/dd-brain.md` 11). The demo shows them as "45% / 45% / 3% ..." under "policy %". `docs/design.md` 11.1 says that for the rule Brain the box shows "rank order and n/a instead of a percentage". `docs/roadmap.md:46` says '"n/a" percentages while only the rule Brain exists'. The code contradicts both. `model.value = Some(d.value)` shows `heuristic_value` (party HP fraction minus enemy HP fraction) as "value +0.00". design.md 11.1 defines that readout as the value head's expected return with its scope. Fix:
- Let the Brain declare whether its scores are calibrated policy probabilities. Use `ScoreKind::RankOnly` for `RuleBrain`.
- Show `value` only for a value head, or label it with a separate catalog key such as "heuristic score". Otherwise show `None` -> "n/a" (rule 3 spirit).

**M-3 Fight P(win): variance, false precision and the policy it describes** (`crates/dd-app/src/advice.rs:69-100`, `:141-148`). Counting `wins / n` is correct, and replacing the RNG streams per rollout (`Streams::from_seed`) is right: the sim's own future RNG does not leak. Problems:
- With n = 200 the standard error is up to 3.5 points, so the 95% interval is about ±6.9 points at p = 0.5. The HUD prints a whole percent.
- 200/200 wins prints **"100%"**. The demo does this [data]. The 95% lower bound for 200/200 is about 98.5% (rule of three).
- The number is P(victory | every hero turn played greedily by the rule Brain, sim fidelity, full simulator state). That is not "if you follow the advice", which design 11.2's "under the current policy" leaves vague. The source line only says "200 sim rollouts".
- Rollouts that end in `Truncated`, `Retreat`, a `step` error or "no action" are silently counted as losses (`:90-95`). The last two are failures of the tool, not game outcomes.
- Because the seed is fixed, every call reuses the same random numbers. That is fine, since the display does not flicker, but it should be documented.

Fix:
- Show a Wilson or Clopper-Pearson interval, or at least never print 0% / 100% from a finite sample (">98%").
- Return outcome counts. Exclude aborted rollouts from the denominator, and show "n/a" if any aborted (rule 3).
- Use the catalog text "{n} sim rollouts, rule Brain".
- Run rollouts off the UI thread. `latency_ms` (`:111`) measures only `ranked_actions` and not the rollouts, which will dominate on real content.

**M-4 Layout trusts public probability fields: NaN, inf and out-of-range values are drawn** (`crates/dd-ui/src/layout.rs:418-427`, `:524-536`, `:554-557`). `HudAction::from_ranked` sanitizes (`model.rs:110-112`), but `WinEstimate.p` and `HudAction.prob` are `pub` and layout uses them as they are. [data] They render as `"NaN%"`, `"inf%"`, `"170%"`, `"-30%"` and `"400%"`. An action prob of 4.0 draws a 1320-px bar far outside the 380-px panel. A win bar of infinite width is dropped silently by tiny-skia. Nothing panics, and extreme sizes and options do not panic either [data]. Future value heads will fill `WinEstimate.p` directly. Fix: sanitize in layout (non-finite -> "n/a", clamp to 0..=1, maybe flag out-of-range in debug builds), or make the fields private behind a checked constructor.

**M-5 `WDA_EXCLUDEFROMCAPTURE` has side effects the code and docs do not account for** (`crates/dd-ui/src/win32.rs:280-281`, design `dd-hud.md` 2):
- (a) On Windows builds before 10 2004 the flag does not fail: it **behaves like `WDA_MONITOR`** [src: Microsoft docs, SetWindowDisplayAffinity remarks]. The overlay covers the whole client area, so every screenshot or stream there would show a black rectangle over the entire game. The comment "failure is ignored" and the design's "best effort" do not hold.
- (b) On current Windows the HUD is missing from the user's own screenshots, recordings and streams. `docs/windows-verification.md` 4 asks the user for "a screenshot" as evidence, and that screenshot will not show the overlay. A working overlay could then be read as "did not show".
- (c) A topmost, transparent, layered window over a game that also hides itself from capture is the typical signature of external "ESP" overlays. DD1 has no anti-cheat, but users who run the tool next to protected games could have it flagged by heuristics [guess].

Fix:
- Default **off**; make it an opt-in setting.
- Set it only on build >= 19041, and read it back with `GetWindowDisplayAffinity`.
- For our own later recognition, capture the game **window** (window capture excludes other windows) rather than hiding the overlay from screen capture.
- Change the verification step to ask for a phone photo, or to run with exclusion off.

**M-6 Overlay floats above other apps when the game is not in front; z-order is asserted only on rect changes** (`crates/dd-ui/src/win32.rs:448-491`, `:379-387`). `run_for` follows the game's rect but never checks:
- whether the game is the foreground window,
- whether it is visible (`IsWindowVisible`),
- whether it is cloaked (`DWMWA_CLOAKED`, e.g. another virtual desktop).

When the user switches to a browser over the game, the topmost HUD panel and highlight boxes stay drawn on top of the browser. They are click-through, but they hide content. That conflicts with the HANDOFF requirement that the user can keep using the PC. `SetWindowPos(HWND_TOPMOST)` runs only when the rect changes, so a game that makes itself topmost (common in fullscreen) can cover the HUD until the next move. Fix:
- Hide when the foreground window is neither the game nor one of our own windows, and when the game is invisible or cloaked.
- Re-assert topmost on foreground changes.
- Use `SetWinEventHook(EVENT_SYSTEM_FOREGROUND / EVENT_OBJECT_LOCATIONCHANGE, WINEVENT_OUTOFCONTEXT)`. That is out-of-context, so still no injection.
- Do **not** make the overlay a cross-process owned window. That ties the two threads' input queues, so a stall on our side could freeze the game [guess, widely reported Win32 behaviour; verify before relying on it].

**M-7 ConfirmGate / EmergencyStop: sound conservative defaults, but not yet a safety mechanism (D-050)** (`crates/dd-ui/src/control.rs`). What is right [code]:
- Stop or Advice/Stopped mode -> deny.
- Unknown kinds -> deny (fail-closed, stricter than design.md 7).
- The confirm list is checked before the auto list, so a kind on both needs confirmation.
- SingleStep always needs confirmation.
- `cycle()` never skips SingleStep and never leaves Stopped.
- The stop is a latched `Arc<AtomicBool>` with SeqCst ordering.
- The release profile keeps `panic = "unwind"` so drop guards can release keys (`Cargo.toml:59-61`).

Gaps that must be closed before any input automation:
- (a) **The gate is advisory.** `check(action, mode, stop)` takes the mode from the caller and returns an enum. Nothing forces an Actuator to call it or to honour the answer. Required: an unforgeable, single-use `Permit` minted only by the gate. Bind it to the action, the observation/state version and an expiry. The Actuator API accepts only a `Permit`, and re-checks the stop flag right before **every** input event (design 7).
- (b) **`NeedsConfirm` has no binding.** A confirm-key press is not tied to the action and state that were displayed, so the state can change between showing and confirming (TOCTOU). The Permit must carry the hash of the displayed action and the state version.
- (c) **EmergencyStop.**
  - There is no release-held-input path (design 7 "Release held input"). Add a stop subscriber, or an Actuator-owned RAII guard per held key/button that sends the release on stop, error and unwind.
  - `reset_by_user` is `pub`, so any code can clear the stop. Restrict it to a capability type held only by the settings UI.
  - `trigger` and `reset` race: a reset initiated before a new trigger can clear that trigger. Use an epoch counter: trigger increments; reset `compare_exchange`s only the epoch the user saw.
  - `EmergencyStop::new()` / `Default` let a component create its own stop that no hotkey is wired to, which is a silent bypass. Create the stop once, in the hotkey service, and hand out clones.
  - A stop should also force `AssistMode::Stopped`, and a reset should return to Advice, not to Auto. Today the two states are separate.
- (d) **Fail-closed preconditions are missing.**
  - Refuse SingleStep/Auto if either stop chord, or the Confirm chord, failed to register.
  - Refuse if the stop hook/hotkey thread has no fresh heartbeat.
  - Install a panic hook that triggers the stop.
- (e) **Kinds are free-form strings** (`control.rs:80-89`) that `dd-core` never defines. A typo is fail-closed, which is good. But a future dungeon-walk `"move"` or a camp `"skill"` reusing an auto-ok kind would be auto-allowed, while design 7 gates "entering a boss or final dungeon". Use a typed action-kind enum in `dd-core` with an exhaustive match, plus a context (combat / dungeon / town / camp).
- (f) **The lists are public and mutable** (`auto_ok`, `confirm`). A settings file could remove an irreversible kind (fail-open). Keep a non-removable irreversible floor in code; settings may only add.
- (g) **The spare-slot rule is missing** (design 7 "Spare save slot", HANDOFF: `profile_0` never touched). Auto/SingleStep must require that the active profile is a user-designated test slot during development.

The rest of the Phase 3 list is in section 4. Suggested placement: move this module to the actuator crate (`dd-act` per design.md 7). A rendering crate should only display gate decisions.

**M-8 Hotkeys (D-039): both proposed sets collide with common global defaults, and the stop chords are too exact** (`crates/dd-ui/src/hotkeys.rs:58-74`):
- Both the head's set and design.md 11.6 use `Ctrl+Shift+S` and `Ctrl+Shift+O`. These are AMD Software (Adrenalin) defaults: **Save instant replay** and **toggle performance overlay** [src: AMD FAQ DH3-038 for Ctrl+Shift+O/L; tutorialtactic AMD shortcut list for Ctrl+Shift+S]. `RegisterHotKey` fails if another program got the chord first, and a global registration swallows the chord in every app, e.g. Chrome's `Ctrl+Shift+A`/`O` and Excel's `Ctrl+Shift+Enter` [guess, common app defaults].
- For the stop: `RegisterHotKey(VK_PAUSE, no modifiers)` does not fire while the user holds Shift or Ctrl, and Ctrl+Pause arrives as `VK_CANCEL` (Ctrl+Break) [guess, standard keyboard behaviour; check in E6]. A panicking user may well be holding a modifier.

Recommended resolution in section 3.

### Minor

**m-1 DPI handling is incomplete** (`win32.rs:156`, `dd-hud-demo.rs:197`, `win32.rs:448`):
- `min_scale` is computed once at start.
- A monitor change that keeps the physical size triggers no re-render.
- `GetDpiForWindow` on a **DPI-unaware** window (DD1 is likely unaware [guess]) returns 96 whatever the monitor.
- `run_for` / `Overlay::new` do not ensure per-monitor-v2 awareness themselves. A caller that forgets gets virtualized coordinates.
- Whether `GetClientRect` of an unaware window, read from a PMv2 process, gives physical or logical size is [guess]. Cross-check it against `DWMWA_EXTENDED_FRAME_BOUNDS`.

Fix: use the DPI of the monitor (`GetDpiForMonitor`), re-render on DPI change, assert the awareness context in `Overlay::new`, and add 125%/150% scaling runs to E5.

**m-2 Any present error ends the overlay** (`win32.rs:479`, `dd-hud-demo.rs:206`). A transient `UpdateLayeredWindow`/`CreateDIBSection` failure (display change, lock screen, low memory) aborts `run_for`. So does a failed render, because `unwrap_or_default()` produces an empty Vec and `present` then rejects it as "bad size". The product needs hide-and-retry. Nit: if `CreateDIBSection` ever returned a bitmap with null `bits`, that bitmap would leak (`win32.rs:324`).

**m-3 Message loop** (`win32.rs:405-418`, `:488`). `PeekMessage` plus `sleep(100 ms)` makes cross-thread sent messages (e.g. broadcast `WM_SETTINGCHANGE`) wait up to 100 ms. Use `MsgWaitForMultipleObjectsEx` with a timeout. The 100 ms polling also makes the HUD lag behind window drags; the design already notes this.

**m-4 Window identity** (`win32.rs:99-104`, `:106-114`). `FindWindowW` by exact title can pick another program's window. After the game exits, its handle value can be reused. Check the process image or class name, and the PID, on each poll.

**m-5 A guessed value in the fallback.** `primary_monitor_rect()` returns 1920x1080 if `GetMonitorInfoW` fails (`win32.rs:193`). Return `None` or an error (rule 3).

**m-6 Ellipsize is quadratic and not grapheme-safe** (`text.rs:127-142`). A 20,000-character label took **5.5 s** in a release build [data]. Use a binary search over prefix widths, or one pass with cumulative advances. Cutting by `char` can split combining marks, ZWJ emoji or decomposed Hangul jamo. Cut on grapheme clusters (dependency check per CLAUDE.md first) or at least never before a combining mark.

**m-7 Overflow and options not validated** (`layout.rs:286-301`, `:608-620`, `:281-284`):
- Rows shrink to 1, but notes and win rows are never dropped. 60 notes at 720p leave 23 text runs below the clipped panel [data].
- `user_scale = inf` gives `panel.y = inf`; negative margin or width fraction puts the panel at x = 2905 on a 1920-px client [data].

Drop the lowest-priority lines when they do not fit, and validate `LayoutOptions` when settings load.

**m-8 Glyph cache grows without bound** (`render.rs:188`). It is keyed by `(font, glyph, px bits)`, so every new scale (resizes, DPI changes) adds bitmaps that are never evicted. Clear it on scale change or cap it.

**m-9 i18n fallback for missing glyphs.** Without a Hangul font, the `ko` catalog draws 7 text runs as missing-glyph boxes [data]. Only the demo loads `malgun.ttf`, and only on Windows. The goldens cover English only. If a resolved string has glyphs no loaded font covers, fall back per key to English. Add a `ko` layout test with a test font, or one that checks the fallback chain. The key-level fallback itself (locale -> en -> key, Fluent errors -> next bundle) is correct [code].

**m-10 Highlight badge edge cases** (`layout.rs:328-336`, `model.rs:216`). Badges for anchors near the top are placed at negative y, off-screen. `rank: (i + 1) as u8` wraps above 255 (theoretical).

**m-11 The OFL text is not shipped visibly** (`text.rs:14`, `.github/workflows/ci.yml` artifact list). `FONT_LICENSE` is used only in a test, and `windows-tools` ships no `OFL.txt`. The fonts' own name table carries the OFL notice, which arguably satisfies the license. Conservative fix: add `OFL.txt` to the artifact and a `--licenses` output or About entry.

**m-12 Docs vs code consistency:**
- design.md 7 says unknown kinds are "deny-listed" (= confirm). The code denies them outright: stricter, so update the doc.
- design.md 7 puts the gate in `dd-act`; the code has it in `dd-ui` (see M-7).
- design.md 11.1 wants a short reason per row; `HudAction.reason` is never rendered.
- `dd-hud.md` 2 says capture-exclusion failure is ignored (see M-5).
- `dd-hud.md` 10 claims about the golden tolerance (see M-1).
- `roadmap.md:46` vs the code (see M-2).
- `windows-verification.md` 4 asks for a screenshot (see M-5).
- HANDOFF "Commits up to 3ace9fc are on `publish/main`" is stale: `publish/main` is `e77491a`.
- Integer overflow in rect math: not reachable with OS-supplied coordinates. Minimized windows (-32000) are filtered by `IsIconic`, and sizes are checked before use. Nit: `ScreenRect::width/height` would panic on overflow in debug builds; use i64 or saturating subtraction.

## 3. D-039 recommended resolution (for the user's decision)
1. **Adopt the head's semantics.** Use a mode cycle that never skips Single step, plus one Confirm key. Do **not** adopt design.md 11.6's "S runs the top action once". Under the head's model exactly one key (Confirm) ever causes input, and no single mistyped chord acts. Also require Confirm to *enter* Auto, so a double press of the cycle key cannot start auto-play.
2. **Replace S and O** (AMD defaults, M-8). Candidates are Settings `Ctrl+Shift+K` (also from the tray) and Move panel `Ctrl+Shift+P`. E6 must check them against DD1, AMD/NVIDIA/Xbox Game Bar/Steam/Discord/OBS defaults on the user's PC. Keep H (toggle), A (assist cycle) and Enter (confirm). All are rebindable except the stop.
3. **Register non-stop chords only while DD1 is in the foreground** (register on foreground gain, unregister on loss). They then never swallow the same chord in browsers or office apps.
4. **Stop:** register `VK_PAUSE` with every modifier combination, plus `VK_CANCEL` (Ctrl+Break), plus `Ctrl+Shift+Backspace`. Keep a low-level-hook backup (design 7). If any stop or Confirm registration fails, Single step and Auto stay disabled (fail-closed) and the HUD says why.

## 4. Phase 3 gate: what must exist before any input automation (from M-7 and design.md 7)
- Actuator accepts only gate-minted, single-use, state-bound Permits. It checks the stop before every input event.
- RAII release of held keys/buttons on stop, error and unwind. A panic hook triggers the stop.
- Stop epoch (no reset/trigger race). Reset only through the user capability. One stop instance created by the hotkey service.
- Fail-closed preconditions:
  - stop and Confirm chords registered, hook heartbeat fresh;
  - game is in the foreground and the screen is recognized as expected;
  - designated test slot (never `profile_0`);
  - not elevated.
- User-intervention detection with low-level hooks that ignore injected input (`LLKHF_INJECTED`/`LLMHF_INJECTED` plus our `dwExtraInfo` tag). Result check (mismatch -> stop). Rate limit. Session spending caps. Save backup at start. Full logging.
- Typed action kinds plus context in `dd-core`, an irreversible floor that settings cannot shrink, and the deny-list growth listed in design.md 7.
- An independent opus/high review of the Actuator and gate together, plus E6 on the user's PC (SendInput reception, both stop chords with DD1 focused, injected-flag check).

## 5. Sources (paraphrased, nothing quoted at length)
- Microsoft Learn, SetWindowDisplayAffinity (remarks: WDA_EXCLUDEFROMCAPTURE from Windows 10 2004; on earlier versions it acts like WDA_MONITOR; only while DWM composes; not a security boundary): https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowdisplayaffinity
- AMD support FAQ DH3-038 (default hotkeys Ctrl+Shift+O performance overlay, Ctrl+Shift+L logging): https://amd.com/en/resources/support-articles/faqs/DH3-038.html
- AMD Radeon Software shortcut list (Ctrl+Shift+S save instant replay, Ctrl+Shift+E/J/U/R/C/M/G others): https://tutorialtactic.com/blog/amd-radeon-software-shortcuts/
