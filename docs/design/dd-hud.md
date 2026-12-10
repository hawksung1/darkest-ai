# HUD / overlay design (v0)

Date: 2026-12-10. Status: v0 implemented in `crates/dd-ui` (model, layout, renderer, i18n, Win32 layer) and `crates/dd-app` (`advice` module, `dd-hud-demo` bin). Linux-tested; the Win32 layer is only type-checked here and compiled by CI `windows-latest`. **Behaviour on Windows is unverified** until the user runs `dd-hud-demo` (`docs/windows-verification.md` 4).
Inputs: design.md section 11, ADR 0001 4.3/4.8, reuse inventory (`docs/research/language-verification.md` 5), `docs/design/dd-brain.md`.
Tags: **[design]** our choice; **[unverified]** needs the user's PC; **[proposed]** needs user approval.

## 1. Pipeline
`Brain -> ranked_actions (enforce_legal) -> HudModel -> layout (normalized anchors, scale) -> Scene -> raster (tiny-skia + fontdue) -> premultiplied RGBA -> BGRA DIB -> UpdateLayeredWindow`.
Everything up to the RGBA bitmap is platform-neutral and tested on Linux. `HudModel` is pure data (catalog `Message`s, `Option` numbers; unknown = "n/a", CLAUDE.md rule 3). Advice from saves needs no screen access, so the panel works in every graphics setup; only highlights depend on calibrated anchors.

## 2. Window strategy [design]
- One Win32 popup window, extended styles `WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`, shown with `SW_SHOWNOACTIVATE`, moved with `SWP_NOACTIVATE`. `WM_NCHITTEST` returns `HTTRANSPARENT`, `WM_MOUSEACTIVATE` returns `MA_NOACTIVATE`. Result: mouse and keyboard go to the game or whatever is below; the overlay never takes focus, never touches the cursor, installs no hooks. `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` keeps it out of captures (best effort, Windows 10 2004+).
- Pixels: per-pixel alpha bitmap through `UpdateLayeredWindow(ULW_ALPHA)` from a 32-bit top-down DIB. No GPU, no Direct2D, no swap chain.
- Following the game: poll every 100 ms (`GetClientRect` + `ClientToScreen` for the client area, `DWMWA_EXTENDED_FRAME_BOUNDS` for the visible frame, `MonitorFromWindow`/`GetMonitorInfoW`, `GetDpiForWindow`, `IsIconic`). The overlay covers exactly the client rect; hidden while minimized or gone; re-rendered only when the size changes, moved when only the position changes. Event hooks (`SetWinEventHook` location changes) can replace polling later.
- DPI: the process calls `SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2)`, so all rects are physical pixels and multi-monitor/mixed-DPI coordinates (including negative ones) need no conversion. Layout scale comes from the client height; `min_scale = 0.85 * dpi / 96` keeps text readable in small windows on high-DPI monitors.
- Mode detection (`dd_ui::display::classify`): caption -> windowed; no caption and client == monitor -> fullscreen-like; else borderless window. Exclusive vs borderless fullscreen cannot be told from rects (E5b).

## 3. Graphics setups and fallbacks
| Setup | Plan | Status |
|---|---|---|
| Windowed, borderless | overlay over the client rect | [unverified] E5a |
| Fullscreen (fullscreen optimizations / flip model) | same overlay; usually composited | [unverified] E5b |
| True exclusive fullscreen | topmost layered windows may be hidden or force the game out of fullscreen. Fallbacks: (1) **companion window**: the same rendered panel in a normal, non-topmost window on a second monitor or beside a windowed game (no highlights); (2) save-only advice in that window; (3) advise borderless with in-game steps from the catalog | [unverified] E5b; companion window not built yet |
| Ultrawide 2560x1080 / 3440x1440 | panel anchored to the client corner; anchors relative to a frame (`AspectPolicy::Fit(16/9)` pillarbox or `Stretch`) chosen per setup after E5d | layout tested; game layout [unverified] |
| 720p .. 4K, 100-200 % DPI | panel scales with client height (same share of the screen), min scale per DPI | tested (goldens) |
- Optional **"make borderless" helper** [proposed, not built]: restyle the running game window (remove caption/border, fit to monitor) through Win32, nothing written to disk, undone on exit. It changes another program's window, so it needs E5g and user approval first.

## 4. Layout and coordinates
- `NRect` (0..1) relative to the game's reference frame; `FrameTransform::for_client(w, h, AspectPolicy)` maps to client pixels (stretch, or centered fit with bars). Same anchor -> same relative spot at every resolution (tested).
- `AnchorSet { name, trusted, aspect, entries }`, `AnchorId` = hero rank 1-4, enemy rank 1-4, skill slot 1-4, move, pass. **Highlights are drawn only from trusted (calibrated) sets**; the demo's placeholder set is untrusted and drawn only because the demo sets `draw_untrusted_anchors`, with a note "Demo highlight positions (not calibrated)".
- Calibration math: `fit_frame` = per-axis least squares from (expected normalized point, observed pixel point) pairs, with max residual; `accepted(tol)` gates highlights. Finding the observed points (recognition) is later work (design 11.4).
- Panel: default top-right corner, margin 2 % of client height, width 380 base px x scale (at most 42 % of client width), rows shrink so the panel fits 94 % of the height. A "move panel" hotkey cycles corners (to build).

## 5. HUD content
- Title + mode pill (Advice / Single step / Auto-play / Stopped).
- Win probability per scope (fight / expedition / campaign): bar, percent or "n/a", **"uncalibrated" badge** whenever `calibrated == false` (always today), source line (value head / N sim rollouts / sample data).
- Ranked actions: top N (default 8) with rank, label (skill internal ID + "enemy/ally N", move, pass, retreat), policy % with a bar; header says "policy %" (or "rank order only" for rank-only Brains), never "chance to win".
- Status: value estimate, inference latency; notes (save-only, demo, last safety stop).
- Highlights: top 2 actions, rank 1 gold, rank 2 silver, badge "rank · %"; an anchor shared by two actions goes to the better one.
- The dd-app `advice::combat_model` fills this from the rule Brain on simulator state: rows via `ranked_actions` (enforce_legal), anchors from the simulator action index, fight P(win) from greedy rule-Brain rollouts (default 200, labeled "sim rollouts", uncalibrated). Expedition/campaign stay "n/a".

## 6. Hotkeys [proposed, defaults pending user approval]
| Action | Default |
|---|---|
| HUD on/off | `Ctrl+Shift+H` |
| Settings | `Ctrl+Shift+S` |
| Assist mode cycle (Advice -> Single step -> Auto -> Advice; never skips single step; never leaves Stopped) | `Ctrl+Shift+A` |
| Move overlay panel (cycle corners) | `Ctrl+Shift+O` |
| Confirm gated / single-step action | `Ctrl+Shift+Enter` |
| Emergency stop (not reassignable) | `Pause`, `Ctrl+Shift+Backspace` |
This set (from the head, 2026-12-10) **differs from design.md 11.6** (there S = single step, A = auto-play on/off, O = settings). Data only (`dd_ui::hotkeys::DEFAULT_HOTKEYS`); nothing registers hotkeys yet. The user picks one set; E6 checks DD1 does not use them.

## 7. i18n and fonts
- Fluent (`fluent-bundle` 0.16): `locales/en/hud.ftl` is the source catalog compiled in; `locales/ko/hud.ftl` is a stub (7 keys). Lookup order: locale -> English -> key. Isolation marks off (they would render as boxes). Numbers are formatted by the caller and passed as strings. Tests: catalogs parse, other locales use only English keys, every key the model/hotkeys use exists.
- Fonts: embedded Inter 4.0 Regular + SemiBold (OFL-1.1; provenance, hashes and license in `crates/dd-ui/assets/fonts/`). No Hangul: `FontSet::add_fallback` takes extra fonts per character; on Windows the demo adds `%WINDIR%\Fonts\malgun.ttf` for non-English locales (read at run time, never shipped). Checked on Linux with a local CJK font (scratch run, not a test).
- Game names stay internal IDs (CLAUDE.md); a localized name table from the game's string files comes later.

## 8. Modes, ConfirmGate, emergency stop (interfaces only)
`dd_ui::control`: `AssistMode`, `ConfirmGate::check(action, mode, stop) -> Allow | NeedsConfirm | Deny`, `DefaultGate` (stop or advice/stopped mode -> deny; unknown kinds -> deny; retreat/dismiss/embark/spend/abandon -> confirm; single step -> confirm; known combat kinds in auto -> allow), `EmergencyStop` (latched `Arc<AtomicBool>`, reset only by the user). No Actuator exists; nothing sends input (rule 6). These need an opus/high QA review before any Actuator uses them, and may move to an actuator crate.

## 9. Cost
CPU only. Rendering happens on model or size changes, not per frame: the panel is about 380x480 px at 1080p; the full-client bitmap is cleared and copied to the DIB once per change (about 8 MB at 1080p, 33 MB at 4K) [design; no own measurements, per user policy]. If 4K updates prove slow, split into a small panel window plus small highlight windows, or pass a dirty rect through `UpdateLayeredWindowIndirect`.

## 10. Tests
Unit tests next to the code (geometry, calibration fit, display classification incl. negative multi-monitor coordinates, catalogs, labels, gate, hotkeys, text measuring/ellipsis, layout bounds at 6 sizes x 4 corners, renderer invariants). Golden images `crates/dd-ui/tests/golden/hud_{1280x720,1920x1080,2560x1080,3840x2160}.png` (sample model with demo anchors), compared after a PNG round trip with a small tolerance (channel diff > 2 on at most 0.05 % of pixels) for Linux/Windows float differences; tests write nothing; `DD_UI_BLESS=1` regenerates. Win32 type check on Linux: `cargo clippy -p dd-ui -p dd-app --features dd-ui/win32-typecheck,dd-app/win32-typecheck --all-targets -- -D warnings` (also a CI step).

## 11. Open / next
- User PC: run `dd-hud-demo` (primary monitor, then `--follow-title` on the game window) in windowed, borderless and fullscreen; report the paste-back summary, whether the overlay showed, stayed click-through and never stole focus (E5a/E5b). DD1's window title is [unverified].
- Build: companion window, hotkey registration (after approval), panel move, tray/settings window, event-driven following, calibration from recognition, the "make borderless" helper only if approved.
