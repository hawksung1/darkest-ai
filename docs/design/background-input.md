# Background input: clicking the game while it is not in front (research, design, diagnostic probe)

Status: **proposed**. Branch `feature/bg-input-design`. Nothing here is accepted. The probe described in section 5 sends no input until (a) the investor decision proposed in section 7 is recorded by the CEO and (b) `security-reviewer` (independent, opus/high) signs off; then the user runs it on their own PC (rule 8, procedure E-BG in `docs/phase0-recon.md` 4d). Safety-relevant: never delegated to Codex.

Goal (investor request): the user keeps using the PC while the AI plays or is tested, like an embedded browser that receives clicks without taking focus.

Evidence tags: **[repo]** read in this repository at the time of writing; **[doc]** Microsoft/SDL documentation or well-known API behavior recalled from memory (**the research session's network allowed no Microsoft, Wikipedia, PCGamingWiki or other-repository host, so none of these was re-fetched; the URLs in section 1.5 are for the head to re-check before relying on any [doc] line**); **[inference]** deduced from [repo]/[doc]; **[guess]**; **[unverified]** needs the user's PC. Nothing below is measured on the game.

## 1. Research

### 1.1 What is known about how DD1 reads the mouse

- [repo] The game is a native C++ `Darkest.exe` under `_windows\win64\` (`docs/research/prior-art-and-data-sources.md` 2, item 5; install inventory). The install holds 41 `.hlsl` and 19 `.glsl` shader files, 64 `.bank` files and `.skel/.atlas` skeletal-animation files (`docs/research/game-install-inventory.md` section 1). [inference] A custom engine with a Direct3D path on Windows and an OpenGL path on other systems; **the engine and the input API on Windows are not recorded anywhere in the repo.** Community mods (a `version.dll` and a `dbghelp.dll` proxy, `docs/research/prior-art-and-data-sources.md` 3.5/3.6) show that code can run inside the process; their sources were not readable in this session.
- [repo] The game reacts to hardware-level synthetic mouse input while in front: the PC helpers use `SetCursorPos` + `mouse_event` and the 2026-12-12/13 play-tests show clicks working (`tools/pc-helpers/act2.ps1`, `docs/research/advice-mode-playtest.md`). [inference] This does NOT tell which API the game reads: window messages, DirectInput/raw input and `GetCursorPos` polling all see an injected hardware-level click.
- [repo] An experiment script already exists: `tools/pc-helpers/act_msg.ps1` (D-063, accepted 2026-12-12) posts `WM_MOUSEMOVE`/`WM_LBUTTONDOWN`/`WM_LBUTTONUP` to the game window. **No result of it is recorded anywhere in the repo** (searched docs, status, research, reviews, playtest). Live play afterwards went through `focus.ps1` (D-062), and FB-012 says the occluded game reads `screen=none` until focus is forced (`docs/status/feedback-backlog.md`). So whether the game accepts posted messages is **unknown**, not "known to fail".
- [guess] If the Windows build runs on SDL2 (the Linux/macOS ports probably do), its window class is `SDL_app` and it reads mouse buttons from window messages, which would make posted messages work; the probe logs the class name to settle this cheaply.
- Does the game process input or keep rendering while unfocused: [unverified]. Many engines pause or throttle on focus loss; the probe's "noise floor" (two captures 150 ms apart while the game is behind another window) shows whether it keeps animating.

### 1.2 How games read the mouse, and what each way allows

| How the game reads | Posted window messages | `SendInput` | Notes |
|---|---|---|---|
| Window messages in its own message loop (`WM_MOUSEMOVE`, `WM_LBUTTON*`), as SDL2, GLFW, Qt do | **work** [doc], unless the handler also asks the OS where the cursor is | work, but move the user's cursor | most likely for a 2D game [guess] |
| Handler calls `GetCursorPos`/`ScreenToClient` inside the handler | wrong place: the click lands where the USER's cursor is [doc, common engine pattern] | work | the main new hazard (T-B1), tested by the probe's hover |
| Raw Input (`WM_INPUT`) | posted fakes carry no valid input handle, ignored [doc] | work | |
| DirectInput 8 mouse, foreground cooperative level | ignored; devices are not acquired while unfocused [doc] | work (injected events are visible in the input stack) [doc] | background input then impossible by messages |
| Polling `GetAsyncKeyState`/`GetCursorPos` per frame | ignored (posting changes neither) [doc] | work | |

### 1.3 Techniques for input without taking the focus

Ranked in section 2; here what each needs and what stops it.

1. **Posted window messages** (`WM_MOUSEMOVE`, `WM_LBUTTONDOWN`, `WM_LBUTTONUP`; the diagnostic of section 5). [doc] Client coordinates in `lParam` (`y << 16 | x`), `wParam` carries the `MK_LBUTTON` flag while the button is down; delivered to the window's thread queue regardless of focus, z-order, occlusion or virtual desktop; neither the real cursor nor the async key state changes; blocked toward a higher-integrity window (UIPI); coordinates are in the TARGET's DPI context (a DPI-unaware window at 150 % sees logical pixels, so the probe accepts only the measured 100 % / 1280x720 case). Posting (not the blocking send variant, which can hang on a stuck window and stays forbidden by CI) is the right form. **Spoofing activation** (`WM_ACTIVATE`, `WM_SETFOCUS`, `WM_MOUSEACTIVATE`): lies to the game that it has focus; some engines then capture the mouse or clip the cursor to their window, which is a system-wide effect on the user. [guess/doc] Not recommended; not in the probe; if ever needed, a second, separately reviewed stage.
2. **UI Automation.** [doc] Needs the target to publish automation elements. A game that draws everything into one Direct3D/OpenGL window exposes only the window, so there is nothing to invoke. [inference] Infeasible. (CI also forbids `InvokePattern`/`UIAutomation` names today.)
3. **A second virtual desktop.** [doc] The "virtual desktops" of Windows 10/11 are one Win32 desktop in one session: posted messages still reach the window (this is the D-063 idea); `SendInput` goes to the foreground window of the CURRENT desktop and cannot reach the other one; DWM marks the windows of other desktops as cloaked (`DWMWA_CLOAKED`, already read by dd-ui). Whether DD1 keeps rendering while cloaked, and whether `PrintWindow` returns a live frame, is [unverified] (the probe logs `cloaked` and the noise floor).
   A separate Win32 desktop (`CreateDesktop`) or another **session** (second Windows account, loopback RDP, fast user switching): the game would have to be started there (Steam must run in that account/desktop), no display composition on a hidden desktop, and the emergency-stop and confirm hooks of dd-ui listen in ONE session. [inference] High effort, fragile.
4. **A VM, Windows Sandbox or a second machine.** [doc] A VM has its own input stack: the hypervisor's virtual mouse (VNC/QMP/RDP) gives real injected input to the guest with no relation to the user's desktop; the game is 2D, so 1280x720 under software Direct3D is plausible [inference, unverified]. Safety bonus: a guest that holds only a spare profile has **no `profile_0` at all** (Steam Cloud off), which removes the slot-identity risk (E7/R1) instead of mitigating it. Costs: Windows licence, Steam login and a copy of the game in the guest, a hypervisor tool, setup in hours (installing a hypervisor or VNC client needs the user's permission, CLAUDE.md rule 5). Windows Sandbox is ephemeral (reinstall on every start), needs Windows Pro/Enterprise and has limited GPU; worse than a persistent VM.
5. **Borderless window on a second monitor + focus-free click injection.** [doc] There is no focus-free `SendInput`: injected mouse input is routed by cursor position, moves the one system cursor, and a click normally activates the window under it (`WM_MOUSEACTIVATE`). A second monitor does not give a second cursor. [inference] It conflicts with the user's mouse exactly like D-061; no gain.
6. **Touch/pen injection** (`InjectTouchInput`, synthetic pointer devices). [doc] Injected touch is routed by position to the window under the point and is promoted to mouse messages; [guess] it also updates the system pointer position and activates the window, so it is not focus-free. Needs touch-injection initialisation and the same integrity rules. Little gain over `SendInput`.
7. **Inside the process** (a proxy DLL such as the community loaders in 1.1): posts events from within, no OS input at all, state readable in-process. [inference] Most deterministic, but it writes a file into the game folder and runs code in the game: against CLAUDE.md rules 1 and 5, AV-flagged per the repo's own notes, build-specific. Would need an investor decision; not recommended now.

### 1.4 Seeing the game while it is occluded or minimized

- `PrintWindow(PW_CLIENTONLY | PW_RENDERFULLCONTENT)` is what dd-ui already uses (`capture_window_client`). [doc] It asks the window to render into our bitmap; for a Direct3D/OpenGL window it relies on the DWM redirection surface (Windows 8.1+), which exists while the window is occluded but is not updated for a **minimized** window. [repo] The repo already treats identical consecutive background frames as stale (`frame_hash`, main.rs) and a uniformly black frame as a failure (win32.rs). Whether PrintWindow returns live frames of DD1 while occluded is [unverified]; the probe measures it (noise floor between two "before" captures).
- **Windows Graphics Capture** (`GraphicsCaptureItem` for a window, Windows 10 1903+) [doc] captures the composed content of a window even when other windows cover it; no frames for a minimized window; the yellow capture border can be turned off only on newer builds [doc, recalled]. `docs/design.md` already plans it. A candidate replacement if PrintWindow turns out stale.
- Minimized: [doc] most engines stop presenting; do not use. Keep the game non-minimized (covered, on another monitor or another desktop).

### 1.5 Sources to re-check (could not be fetched in this session)

Microsoft Learn (learn.microsoft.com/windows/win32): `winuser/nf-winuser-postmessagew`, `winuser/nf-winuser-printwindow`, `inputdev/wm-mousemove`, `inputdev/wm-lbuttondown`, `winuser/nf-winuser-injecttouchinput`, `api/dwmapi/ne-dwmapi-dwmwindowattribute` (DWMWA_CLOAKED), `dpi` articles on mixed-mode DPI, `winrt` Windows.Graphics.Capture; UIPI in "User Interface Privilege Isolation". SDL: `src/video/windows/SDL_windowsevents.c` (mouse messages, `GetMessageExtraInfo` pen/touch signature, `WIN_CheckAsyncMouseRelease`, capture handling) and the `SDL_app` class name. Community: the PC Gaming Wiki page of Darkest Dungeon (engine/input), and the sources of the `Blindest-Dungeon` and `DD1-Copilot` repositories (how they reach the game).

## 2. Ranking

Feasibility = chance it works for DD1 as a click path [guess for every number]. Risk = to the user's data and PC under our rules, not anti-cheat (none for single player). Effort = to get one reviewed, working path.

| # | Option | Feasibility | Risk | Effort | Verdict |
|---|---|---|---|---|---|
| 1 | Posted mouse messages (probe first, backend later) | 35-55 % (unknown input API; fails closed) | low: no cursor, focus or keyboard effect; new hazard "click lands at the user's cursor" is testable first | low (probe: this PR); backend: medium | **do first** |
| 2 | VM or second machine with hypervisor-injected input | 85-90 % | lowest: separate machine state, no `profile_0` in the guest | high (licence, Steam, tooling, user permission) | **fallback if 1 fails**, or primary if the user wants zero risk |
| 3 | Second Windows session / RDP loopback | 60 % | medium: our stop/confirm hooks are per session; second account | high | not now |
| 4 | Touch/pen injection | 40 % | medium: moves pointer, activates window | medium | little over SendInput |
| 5 | Windows Sandbox | 50 % | low | high, ephemeral | worse than 2 |
| 6 | In-process DLL | 90 % | high: writes to the game folder, AV, rule 1/5 | high | needs an investor rule change; not now |
| 7 | Second monitor + SendInput | 90 % works, 0 % solves the goal | medium | none | conflicts with the user's mouse |
| 8 | UI Automation | ~0 % | n/a | n/a | infeasible |
| + | Activation spoof (`WM_ACTIVATE` etc.) as an add-on to 1 | n/a | system-wide side effects possible | low | only if measurement shows need |

**Recommendation.** (1) Run the two-step `bg-probe` (cheap, read-mostly, fail-closed); it decides between (1) and (2) with data. If the hover reacts at the posted point (not at the real cursor) and the click works, implement the sealed background backend of section 3. If not, (2) with a VM is the path to "user free to use the PC"; keep (7)-style foreground play (D-061/D-062) meanwhile. Do not build (3)-(6) without a new decision. Independent of the outcome, move screen capture to a measured source (PrintWindow vs Graphics Capture) because FB-012 shows the occluded read is a blocker too.

## 3. Design: a sealed background backend (only after the probe is positive)

Today `dd-act` has one sealed `InputBackend` (`SendInputBackend`, `win::install`, tokens: `docs/design/dd-act.md` 1, T18). Proposed second variant, **the same trait, the same `Execution::send` seal, the same `SendToken`**, in its own file `crates/dd-act/src/win/background.rs` (the only file allowed to name the posting API there, a path-limited CI exemption like the `SendInput` one, to be proposed with the backend PR, not in this one). `win::install(config)` takes `BackendKind::{Foreground, Background}`; the kind comes from the user's own setting at start (never IPC, heartbeat or a file an agent can write), is off by default, is shown on the HUD while on, and a process never has both. Events map: `MoveTo` -> one posted move at the CLIENT point; `ButtonDown` / `ButtonUp` -> down/up with the last point; keyboard and other buttons are refused as today.

### 3.1 What stays exactly as it is (all gates)

Hardware confirm per commit click and the F10 start consent (single use); emergency stop (low-level hook, hotkeys) checked before and during every click; STOP file (twice per click, unreadable = present); single-step mode; spare slot only, slot number from the gate's armed guard, `profile_0` refused, other slots quiet; badge-before-click handshake (key, version, percent, dwell, presented <= 750 ms); one click in flight; rate limit floors; frozen plans, resolve-all-before-first-click; fresh `ScreenRead`; version checks; the held-input release on every exit path (here: a posted button-up is always attempted after a posted button-down, the same guard as `dd_ui::bgmsg::Session`, plus the gate's 2 s deadline); anomaly counter; input log (A8d); result check against the expected next screen (A8a) becomes MORE important, because a posted message gives no OS-level proof that the game saw it.

### 3.2 Checks that must be re-derived for background mode

| Foreground-mode check (dd-act T-row) | Background mode |
|---|---|
| T1 game in front, not minimized | **inverted for the backend choice:** the background backend refuses when the game IS in front (the user may be using it; real and posted input would mix) and when it is minimized or hidden; the foreground backend is unchanged. Switching backend is a restart, not a runtime change. |
| T2 process identity (pid + start time, image path) | kept, plus **target HWND identity**: the handle must belong to that process, be the main window found by `find_dd1`, same class name as measured; re-checked before every message (`Witness::check`) and inside the poster. |
| T3 `pid_at(point)` (the window under a SCREEN point is the game's) | **dropped, replaced:** there is no screen point; the message goes to the HWND, so occlusion cannot misdirect it. Replaced by: client point from the layout (1280x720 only), the client rectangle read live, display scaling 100 % (message coordinates are in the target's DPI context; other scalings stay refused until measured), point inside the client. `GetCursorPos` read-back (`CursorMoved`) is dropped (the cursor does not move) and replaced by the measured fact "the game ignores the real cursor" (M-BG-2); until it is recorded as a constant for the exe build, the backend cannot be installed. |
| T13 user idle >= 60 s | **dropped for the mouse** (user mouse use no longer conflicts; the game is behind other windows). Kept in spirit: any hardware input AIMED at the game (the game coming to the front) stops the Actuator within one click (`GameInFront` refusal between messages). Single-step/confirm: F10 today requires the game in front at the press (`StartKeyFilter`); in background mode the confirm gesture must work with another window in front, so it needs its own chord (F-keys are used by other programs, an accidental press must not consent) and a gate precondition change (`game_in_front` -> `target_ready(kind)`): a reviewed `dd-ui` change, listed as open question O-3. |
| Badge-before-click (D-070: shown before the click) | The badge is drawn by the overlay, which is hidden while the game is not in front (`--hide-in-background`, implied by `--capture-in-background`) and would cover the user's windows if forced topmost. Open question O-2 (investor): does "displayed" mean visible to the user? Proposed: the badge handshake stays (key, version, number, dwell are rendered into the presented frame and written to the input log), the overlay may stay hidden, and the HUD/companion shows the "next click" line when the user looks. Until decided, the background backend cannot be wired. |
| Capture | Must come from the window itself (PrintWindow or Graphics Capture), never the screen. Frames must be fresh (unchanged for N s = stale = refuse). |
| UIPI | If the game ever runs elevated, posting fails: refuse (the gate already refuses elevated tools). |

New threats:

| # | Threat | Control |
|---|---|---|
| T-B1 | The game reads `GetCursorPos` inside its handler: the click lands at the user's real cursor | probe hover with the real cursor parked elsewhere (M-BG-2); backend not installable until recorded; result check after every click |
| T-B2 | Mixed input: the user clicks the game while we post | `GameInFront` refusal before every message; a down is always released |
| T-B3 | Window handle reuse or a second game window | identity (pid, start time, image) before every message and in the poster; class name |
| T-B4 | Posted button-down left held in the game (user's real mouse misrouted if the game captures the mouse) | release always attempted; probe procedure leaves the mouse untouched and checks afterwards (open question in `tools/pc-helpers/README.md`) |
| T-B5 | Capture is stale or black while occluded, so the read-decide-click loop acts on an old screen | freshness check, `ScreenRead` age <= 1 s, refusing on identical frames |
| T-B6 | Activation spoof side effects | not used; any future use is its own review |

## 4. Open questions for the investor

- O-1 Run the probe at all (section 7).
- O-2 What "badge displayed before the click" means when the user is not watching (section 3.2).
- O-3 A distinct hardware confirm chord that works while another window is in front (replaces or complements F10).
- O-4 If the probe fails: is a VM / second machine acceptable (licence, Steam login, setup effort)?

## 5. The diagnostic: `dd-advisor bg-probe` (this PR)

Windows only, default off (a subcommand nobody runs by accident), outside `dd-act` and outside the gate. Code: `crates/dd-ui/src/bgmsg.rs` (core: permit, script, release guard; mocks, runs on Linux), `crates/dd-ui/src/win32/bgpost.rs` (the one OS call), `crates/dd-app/src/bgprobe.rs` (arguments, numbers, verdict, blockers, log; pure), `crates/dd-app/src/bgprobe_win.rs` (runner), dispatch in `crates/dd-app/src/main.rs`.

**Step (a) `--step hover`**: one `WM_MOUSEMOVE` (no button) to a normalized point (`--at X,Y` or a registry `--target`). Two window captures 150 ms apart (noise floor), the send, one capture 500 ms later. Only numbers are logged: mean absolute difference, share of changed pixels and maximum difference, inside the region (about 154x130 px around the point) and outside it, for "before vs before" and "before vs after"; plus the verdict (`likely_reacted`, `no_visible_reaction`, `inconclusive`; thresholds are unmeasured placeholders, the numbers are the data), the window class name, DPI, client size, cloaked flag, foreground state. No image is written or committed; the log is `logs/bg-probe/bg-probe.jsonl` (gitignored; the output folder may not be inside the save or game folders).

**Step (b) `--step click`**: separately confirmed (its own F10 press), only after a hover record of the SAME game process (pid and start time) with `likely_reacted` within 24 h, only on an allow-listed verified registry target (`popup_dismiss_close`, the tutorial popup's close X; or `hero_1`, a hero portrait in combat; harmlessness of `hero_1` is [unverified]), only if the screen reader says the matching screen is up (popup with the single close button; combat). `click` sends move, down, up (80 ms hold). No free coordinates for a click.

**Gates of the probe** (fail closed, each a named blocker in the log): trial not expired (2026-12-26, with the other trial rules); `--save-dir` names `profile_1` (never `profile_0`, not any other slot; textual and link-resolved check; nothing in it is read); the save folder is the one Steam detection reports; every other slot quiet since the probe started (names and times only, the D-064 listing, also checked after the send and logged); STOP file absent; one verified Darkest process and window; tool per-monitor DPI aware, display scaling 100 %, client exactly 1280x720; window visible, not minimized, **not in front**; process identity and image re-checked before each message; capture works; a **hardware F10 press** (the existing listen-only hook, injected events rejected) which becomes a single-use permit that expires after 30 s; the stop chords (Pause, Ctrl+Break, Ctrl+Shift+Backspace) or the STOP file abort before any message; a dead hook counts as stop. By construction it sends only three mouse messages, never a key, never moves the cursor, never changes focus or activation, never calls the blocking send variants.

What the probe cannot know: which slot the GAME has loaded (E7 is open); it trusts the user's statement plus "other slots quiet". The hover step is harmless in any slot; the click targets are UI-only. Residual risk R1 of `docs/design/f10-start.md` applies unchanged.

**Do not run** with `dd-advisor advise`, the PC helpers or any other F10 listener at the same time (one F10 would mean two things).

Tests (Linux, mock poster and witness): the three message numbers; point packing and range; permit range and client checks; hover = one message, click = move/down/up in order with the button flag; expiry (TTL boundary, clock backwards); every refusal posts nothing before the first message; refusal before the down leaves no button; the up is posted although the world changes after the down; failed move/down/up reporting; a panic during the hold and a poster panic on the up both end with a release; single use by construction (permit consumed, `compile_fail` doctest for the constructor); in dd-app: argument validation, `profile_1` only, allowed targets are verified registry entries, point/region mapping, frame diffs (identical, local change, small noise, mismatched frames), verdict cases, every blocker by name, the prior-hover rule (pid, start time, age, step, `sent`), JSON validity. CI guards (`.github/workflows/ci.yml`): the posting API only in `crates/dd-ui/src/win32/bgpost.rs` (and the old `act_msg.ps1`), exactly one call there with the caller's `msg`, no key/char/activation constants in that file, `bgpost`/`Win32Poster`/`bgmsg`/`bgprobe_win` named only in the listed files; every other forbidden API stays forbidden everywhere.

## 6. Unverified, only the user's PC can tell (E-BG, `docs/phase0-recon.md` 4d)

M-BG-0 class name and engine; M-BG-1 hover at the posted point while the game is covered, on a second monitor, on another virtual desktop; M-BG-2 the real cursor parked elsewhere (does the game use the posted point or the real cursor); M-BG-3 click on the popup close X; M-BG-4 noise floor (does the game keep animating and does PrintWindow return live frames while covered / cloaked / minimized); M-BG-5 the real mouse during the hold (misrouting); M-BG-6 125 %/150 % scaling and borderless/fullscreen (outside this probe's scope today).

## 7. Proposed decision (text for the CEO; NOT recorded here)

Proposed row for `docs/decision-log.md` (number to be assigned by the CEO; status `proposed` until the investor answers in the head session):

> | D-0xx | date | Investor decision on background input diagnostics. (1) `dd-advisor bg-probe` (design `docs/design/background-input.md`) may queue ONE `WM_MOUSEMOVE` (step hover) and, after a hover that visibly reacted, ONE left click (`WM_MOUSEMOVE`, `WM_LBUTTONDOWN`, `WM_LBUTTONUP`) to the verified Darkest Dungeon window while it is not in front, each step confirmed by its own hardware F10 press, spare slot `profile_1` only, never `profile_0`, logging numbers only. (2) CI exemption for the posting API limited to the single file `crates/dd-ui/src/win32/bgpost.rs` (path-limited like the `SendInput` exemption of D-083); keyboard, other buttons, activation/focus messages, cursor movement and the blocking send variants stay forbidden everywhere. (3) It does not enable background play: any background `InputBackend` for `dd-act` needs a separate decision after the probe's results and a security review. (4) Expires 2026-12-26 with the other trial rules unless renewed; ends earlier on the first results. | proposed | pending user (head-session chat) | docs/design/background-input.md; D-052; D-061; D-063; D-081; D-083 |

Needed before the first run on the PC: the recorded decision above, a `security-reviewer` sign-off of `bgmsg.rs`, `bgpost.rs`, `bgprobe.rs`, `bgprobe_win.rs` and the CI guards, and a verified CI build of the advisor (rule 5: only our own CI-built binary runs on the PC).
