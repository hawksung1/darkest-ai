# ADR 0001 - Implementation language (single language) and runtime structure

- Status: **Accepted** by the user on 2026-12-09 (the user asked the head to verify the ecosystem, choose Rust only if it is truly efficient, and proceed; the verification in `docs/research/language-verification.md` chose Rust). The items in `docs/HANDOFF.md` "Pending user decisions" that this ADR leaves open (e.g. burn `cpu` exception, LLM mode) stay open.
- Written: 2026-12-09. Revised: 2026-12-09 twice (see "Revision log" at the end).
- Related: `docs/research/language-verification.md` (verification evidence, benchmarks, reuse inventory), `docs/design.md` section 0 (fixed decisions), `docs/phase0-recon.md`, `docs/roadmap.md`, `docs/research/adr-0001-review.md` (independent QA review), `docs/research/save-inspection.md`, `docs/research/orak-dd1-state.md`.

Tags: [confirmed] read directly in a primary source (official docs, crate metadata, repository README, or the user's own files). [partial] secondary source or indirect evidence. [unverified] could not be checked. [inferred] judgment based on general knowledge or experience. Web content is summarized, not quoted. Versions and dates are as of the 2026-12 survey; some pages were read as stored copies (collected 2026-09 to 2026-12).

## 1. Context

Decisions fixed by the user (not to be reversed):
- Target: DD1 installed through Steam, run unmodified on Windows (developer PC: `F:\steam\steamapps\common\DarkestDungeon`).
- Language: "the lightest, most optimized language".
- **The whole project uses that one language**: save parser, game-data parser, state reading, overlay, input, simulator, inference and training. No other runtime (e.g. Java) as a product dependency, and not even as a dev-time comparison tool.
- Auto-play scope is the whole game (town, dungeons, combat). The final goal is finishing the game.
- Both advice mode and auto-play mode.
- Other people must be able to install and use it.
- Real-time decisions use local inference inside the shipped files by default; no API calls. An LLM is optional and off by default (the user does not want API costs).
- The local training GPU is weak, so training is CPU-first with small models.
- Play records must be collected by us or produced by self-play.
- Working language is English; i18n is set up from day one (see 4.8).
- The tool is read-only toward game files and saves.

Technical requirements that follow:

| # | Requirement | Note |
|---|---|---|
| R0 | **Single language** (runtime + dev tools + training) | The strongest constraint in this ADR |
| R1 | Screen capture (game window, a few to tens of fps) | Needed at least for "which screen is this" and UI positions; whether saves alone cover battle state is open (E3/E4, see 4.6) |
| R2 | OS input injection (click/key) + global hotkey (emergency stop) | The only way to act without modifying the game |
| R3 | Binary save (DSON) parsing + `.darkest` text data parsing | Read-only |
| R4 | Real-time overlay HUD (transparent, click-through, topmost) or a separate window | Advice display; see design.md section 11 for HUD requirements |
| R5 | Single-exe distribution, minimal install dependencies | Others must install it |
| R6 | Local ML inference (screen recognition, combat policy), CPU, no network | Small models |
| R7 | ML **training** (CPU-first, small MLP/CNN, RL) | Must be the same language because of R0 |
| R8 | Combat simulator, massively parallel runs | Main source of self-play data. Speed = amount of training |
| R9 | Agent team can write and test it reliably | A compiler/linter that catches mistakes helps |
| R10 | (Optional) LLM calls | Off by default; see 4.5 |

### 1.1 Interpretation of R0 (the user should confirm this reading)

- Calling Windows OS APIs (Win32/WinRT: capture, SendInput, low-level hooks, built-in OCR, Credential Manager, GDI/Direct2D/DirectWrite) from the chosen language counts as using the OS, not as "another runtime". The `windows` crate is pure Rust bindings to these APIs.
- Standard build tools (compiler, linker, the MSVC C runtime that every Windows Rust program links) do not count as dependencies.
- **Rule for bundled C/C++ inside Rust crates** (new in this revision):
  1. **Shipped exe (`dd-advisor`)**: the target is **zero bundled C/C++ code**. Every dependency must be pure Rust or Rust bindings to OS APIs. Any exception must be listed in the ADR with its size and reason and confirmed by the user before it is added.
  2. **Large native runtimes or toolkits are not acceptable in the shipped exe in any form**, whether downloaded, linked dynamically, or vendored and compiled at build time: ONNX Runtime, LibTorch, LLVM/MLIR, GLFW + OpenGL, and similar.
  3. **Dev-only binaries (`dd-train`, `dd-tools`)**: a vendored C/C++ library compiled at build time is an exception that needs a written reason here and user confirmation. Without that, dev binaries follow rule 1 too.
- Known cases under this rule (honest flags):
  - **burn `cpu` backend** (CubeCL CPU) **vendors LLVM/MLIR** and compiles it at build time; no system LLVM is needed [confirmed, cubecl-cpu README via QA review C4]; Windows support is not stated [unverified]. This is a large C++ toolkit, the same kind of thing rule 2 excludes. Decision: **never in the shipped exe.** For `dd-train` it is an *exception candidate*: use it only if the ML PoC shows a clear CPU training speed-up over `flex` **and** the user confirms the exception. Default: `flex` only.
  - **`egui_overlay`** builds bundled GLFW C sources (`glfw-sys-passthrough`, about 20K lines, last release 2023-01) and uses OpenGL; it has very few users and no release since 2024-11 [confirmed, QA review C10]. This is a **reason to avoid it**: it is not the overlay path (see 4.3) and is not a dependency of any workspace crate. At most a throwaway prototype outside the workspace.
  - **TLS for a remote LLM API** would pull in crypto code that is C/assembly in the common Rust stacks (`ring`, `aws-lc-rs`) [inferred]. This is one more reason the default LLM path is a localhost endpoint without TLS (4.5).

Reference [confirmed]: spire-advisor's decision server is not an LLM API but a local reinforcement-learning model (SpireNet, PyTorch `.pt` checkpoint) and needs no API key. The server is Python + torch + numpy and the game mod is C# (.NET 9). So spire-advisor itself is a two-language structure with a heavy Python runtime. Its training method and data are in the separate SpireNet project [unverified].

Game-side constraint: DD1 has no mod type that runs code inside the game [partial, phase0-recon section 1]. So the structure is one external program that reads saves and the screen and acts through OS input.

## 2. Candidate comparison (single-language view)

### 2.1 Ecosystem evidence per requirement

| Requirement | Rust | Python | C++ | C# (.NET) | Go |
|---|---|---|---|---|---|
| R1 capture | `windows-capture` 2.0.1 (MIT, Windows Graphics Capture + DXGI duplication, frame callback) [confirmed] | Python bindings of the same library exist [confirmed], mss/dxcam etc. | WGC/DXGI directly | WinRT capture directly [inferred] | robotgo: needs cgo + MinGW (pure-Go backend experimental) [confirmed] |
| R2 input/hotkeys | `enigo` 0.6.1 (depends on `windows ^0.61`; license shown on lib.rs only for an older version; no release for about 15 months) [partial], `global-hotkey` 0.11 (Windows needs a Win32 message loop) [unverified in QA review], or the `windows` crate directly | pydirectinput etc. [inferred] | direct | P/Invoke | robotgo (cgo) |
| R3 DSON | vendored and patched `ddsavelib` decoder (MIT OR Apache-2.0), see 3.1 | own parser | own parser | own parser | own parser |
| R4 overlay | Win32 layered window through the `windows` crate (pure Rust bindings) [inferred: standard Win32 technique]; `egui_overlay` 0.9.0 exists but bundles GLFW C + OpenGL (see 1.1) [confirmed] | tkinter/Qt [inferred] | Win32/D2D directly | WPF/WinForms easy [inferred]. Native AOT cannot use built-in COM etc. [confirmed] | weak GUI ecosystem [inferred] |
| R5 single exe | statically linked single exe is the norm [inferred] | PyInstaller bundles, tens to hundreds of MB, slow start [inferred]. spire-advisor asks users to install or bundle Python + torch [confirmed] | possible, build-chain burden | Native AOT single file, larger because the runtime is included [confirmed] | single exe if pure Go |
| R6 inference (same language) | burn: `flex` (pure Rust, no native deps) / `cpu` (CubeCL, LLVM JIT, vendors LLVM/MLIR) backends [confirmed]. candle: optimized CPU backend, inference-focused [confirmed] | PyTorch/NumPy (bring a C++ native runtime) | LibTorch C++ API (large DLLs) [inferred] | TorchSharp = LibTorch wrapper [confirmed] -> conflicts with R0 | see R7 |
| R7 training (same language) | burn 0.22.1 (2026-10-20, MIT/Apache-2.0, `autodiff` feature, optional `burn-train`; actively developed, breaking changes announced) [confirmed]. RL crates are all early and target older burn versions (see 2.3) | best (PyTorch, SB3 etc.) [inferred: widely known] | LibTorch C++ (possible but heavy, thin ecosystem) [inferred] | TorchSharp (brings LibTorch; CUDA packages are very large) [confirmed] | gorgonia: README marks the API unstable, docs target Go 1.13 -> looks stalled [partial] |
| R8 parallel simulator | native speed + Rayon data parallelism [inferred: widely known] | slow; parallelism needs multiprocessing (GIL) [inferred] | best | fast | fast (goroutines) |
| R9 agent-written code reliability | compiler catches type/memory errors strongly; slow compiles | fast to write, runtime errors show up late | memory-safety risk, frequent build-config mistakes | stable | simple |

### 2.2 Overall assessment

| Candidate | Meets R0 | Light/distribution | Windows integration | Inference | Training | Simulator | Verdict |
|---|---|---|---|---|---|---|---|
| **Rust** | yes (no external runtime besides OS APIs, under the 1.1 rule) | high | high | high (single exe with burn `flex`) | medium (burn usable; RL crates early; hand-written fallback possible, 2.4) | high | **Recommended** |
| Python | yes, but the runtime itself is heavy | low | medium | high (with torch) | best | low (parallel cost) | Fails "lightest" and distribution |
| C++ | yes | medium (build burden) | best | medium (LibTorch is heavy) | medium-low | best | High development cost and safety risk |
| C# | training needs LibTorch -> effectively no | medium | high | medium | medium (TorchSharp) | high | Not light; conflicts with R0 |
| Go | only by writing capture/input/ML ourselves | high | medium-low | low | low | high | Weak on core R1/R4/R7 |

Not compared in the table: Zig, Odin and Nim. They are light and native, but their Windows capture, input and ML ecosystems are thin and their communities are small, so most of R1/R2/R4/R7 would be written from scratch [inferred]. Rejected for that reason.

### 2.3 Can Rust alone do ML training and inference? (the core R0 risk)

**Confirmed facts**
- burn 0.22.1 (released 2026-10-20, MIT/Apache-2.0) offers autodiff (`autodiff` feature), a training crate (`burn-train`, optional), and weight save/load (`burn-store`) [confirmed; the `Learner` name itself was only partly confirmed]. CPU backends: `flex` (pure Rust, no native deps, also Wasm/no_std) and `cpu` (CubeCL, LLVM JIT, kernel fusion). **The `cpu` backend vendors LLVM/MLIR at build time; no system LLVM install is needed** [confirmed, QA review C4]; Windows support for it is not stated [unverified]. The LibTorch backend is deprecated as of 0.22. ONNX support is import only (converted to Rust code) with a limited operator set. The repository says it is in active development and breaking changes are expected.
- candle (MIT/Apache) lists training, but its focus is inference and optimizers live in a separate crate.
- Rust RL crates, all early (less than one year old) and **all targeting older burn versions than the one we would pin** [confirmed, QA review C11-C14, C17]:
  - thrust-rl 0.4.0 (2026-07-10; PPO family, A2C, DQN, SAC, behavior cloning; multi-agent parts experimental): depends on **burn ^0.21 with the NdArray backend**.
  - ember-rl 0.3.4 (2026-03-25; PPO/DQN, discrete actions; states it was developed with AI coding tools): depends on **burn ^0.20.1**.
  - rl4burn 0.1.1 (module list includes PPO, DQN, masked PPO, behavior cloning; CartPole only; date, license and burn version not shown) [partial].
  - **burn-rl 0.22.1** (2026-10-20) is published from the tracel-ai/burn repository at the same version as burn, enabled by burn's `rl` feature [confirmed, rev 2]. It contains interfaces only (`Environment`, `Policy`, `PolicyLearner`, `TransitionBuffer`, `AsyncPolicy`); burn-train's `rl` feature adds an off-policy learner and env runners. **Neither contains PPO.**
- Consequence: thrust-rl and ember-rl **cannot be linked next to a pinned burn 0.22** without pulling in a second burn version. They can be read as references, not used as dependencies. This answers the earlier open question about thrust-rl's backend and supports the default below.
- Rayon (1.12) is the standard Rust data-parallelism crate [confirmed: exists on docs.rs].

**Plan and remaining risks**
- **Default: write masked PPO directly on burn** (unchanged). RL crates are references for comparison only. Estimated size: a few hundred to about a thousand lines [inferred].
- `burn-rl` matches the pinned burn and has no native code [confirmed, rev 2]; the ML PoC decides whether its traits help our PPO loop or get in the way.
- Frequent burn breaking changes: pin the version (lockfile) and accept retraining/migration when the record format changes [confirmed: the repository mentions a migration path for older record formats].
- burn CPU training speed for a small MLP/CNN versus PyTorch CPU is [unverified] -> PoC (follow-up 7). The `cpu` backend stays excluded unless the user grants the 1.1 exception.
- Rust is weak for training analysis/visualization (plots, notebooks) [inferred]. Write logs as CSV/JSON and view them with a small Rust tool (an HTML report).
- Build cost: burn compiles slowly. The shipped `dd-advisor` uses burn with only the `flex` backend and no `autodiff`/`train` features; CI caches builds.

**Verification (rev 2, details in `docs/research/language-verification.md`; performance figures there are published/secondhand only, per the user's instruction not to run our own benchmarks):** the burn-flex authors report flex as the fastest pure-Rust burn CPU backend (faster than burn-ndarray and candle on their M3 Max benches); no published burn-vs-PyTorch CPU comparison exists, so that stays [unverified] for the ML PoC. Published simulator reports show native roguelike sims at 10^5-10^6 steps/s against about 1.5k env steps/s for the published Python DD1 sim. Compile checks (not benchmarks): burn with `std,flex,autodiff,optim,rl` builds on stable 1.97 with no C/C++ in its dependency graph; burn `cpu` pulls `llvm-sys`, `cmake`, `aws-lc-sys`. A Windows build could not be run in the sandbox (the proxy blocks the Windows std download); the Windows dependency graph was resolved and scanned instead, and CI now builds on `windows-latest`.

**Assessment:** At the scale this project needs (structured feature vectors -> small MLP policy; small CNN for screen-type and icon classification; CPU training), Rust-only training is **judged feasible, but the productivity and maturity risk is real** [inferred + facts above]. The PoC right after Phase 1 checks it early. Training and inference in the same language need no ONNX conversion (same model code + saved weights), and the simulator and training loop run in one process with no data-transfer cost.

### 2.4 Fallbacks

If the PoC shows burn-based training is impractical, the fallbacks are tried in this order.

| Option | Content | Pros | Costs | Who decides |
|---|---|---|---|---|
| P1 (default) | All Rust; masked PPO written directly on burn | R0 fully met; simple boundaries | Lower training productivity; tracking burn changes | - |
| **P1b (first fallback)** | All Rust, **no burn**: a small MLP and PPO hand-written in Rust (manual backprop for 2-3 dense layers, Adam, masked softmax), run in parallel with Rayon | Stays inside every user decision (R0, CPU-first, local); removes the burn-churn risk; at our scale a few hundred lines [inferred] | No autodiff (every layer change needs its own gradient code and gradient checks); CNNs are much harder by hand, so the screen-recognition CNN falls to the vision fallback below | Design team may switch to it; the user is informed |
| P2 (user choice) | Python allowed **for training only** (not shipped; simulator used through bindings; model passed as a file) | Best training ecosystem | **Breaks R0/U9** (training only), which the user marked as not to be reversed. Two languages to maintain; model format conversion and a Rust inference path needed | **User** |
| P3 (user choice) | No learned model: rules + search (simulator-based Monte Carlo / tree search) for combat decisions | Meets R0; no training infrastructure; CPU-friendly | Slower decisions; town/long-term planning stays rule-based; ceiling for clearing the game [unverified] | **User** |

- P3 can also be combined with P1/P1b (learned policy + short search); that stays open as a design option.
- **Vision fallback.** If the small screen-recognition CNN cannot be trained (under P1 or P1b), screen recognition falls back to **template matching plus color and layout rules** (fixed UI regions per calibrated resolution, icon templates, digit templates). This stays in Rust and needs no training. It must still follow 4.8 (no templates whose only signal is localized text).
- design.md section 4 and the roadmap use the same wording: P1b is the first fallback; P2 and P3 are proposals for the user to choose from.

## 3. Decision (accepted 2026-12-09)

**Use Rust as the single language** for the runtime, save/data parsers, simulator, training, inference and dev tools. Windows x64 only, single process. Deliverable: one `dd-advisor.exe` plus model weight files if needed.

- Inference/training: burn. The shipped exe uses the `flex` backend (pure Rust) with no training features. Training uses `flex`; the `cpu` backend only under the 1.1 exception. No external native runtimes such as ONNX Runtime (`ort`) or LibTorch.
- RL: masked PPO written directly on burn by default; existing RL crates are references. Fallback order in 2.4.
- Saves: read-only DSON parser in stable Rust, built by **vendoring the `ddsavelib` 0.1.1 decoder** (MIT OR Apache-2.0) with its notice, patched for stable Rust and for the fields it does not know. No Java tool in any form, and no parser in any other language.
- Reuse first: every capability is matched against existing crates before writing code; the reuse inventory and the minimum custom-code list are in `docs/research/language-verification.md` section 5.
- Overlay: Win32 layered window through the `windows` crate (4.3).
- Screen recognition must not depend on displayed game text (see 4.8). It relies on layout, icons, numbers and small classifiers (or templates, 2.4). OCR is a last resort for digits only: Windows built-in OCR (OS API; recognizer languages depend on installed language packs [confirmed]) or a Rust implementation. `ocrs` (Rust) is an early Latin-only release [confirmed], acceptable at most for digits.

### 3.1 Comparison with the head's initial opinion (Rust)

Agreement: Rust meets single exe, lightness, Windows API access and simulator speed. It is not the only language that could also do training under a single-language rule: C++ can, and at small-MLP scale hand-written training is possible in C#, Go or Zig too. Rust is chosen because it combines that with **no garbage collector or managed runtime, pure-Rust Windows bindings (`windows` crate), simulator speed, strong compiler checks for agent-written code, and a single static exe**, and because it has the most usable ML framework of the light options (burn).

Points that needed correction:
1. **ddsavelib is not a usable crates.io dependency, but it can be vendored.** No release since 2020-07 (0.1.1). Rev 2 correction: its crate metadata says `MIT OR Apache-2.0` (upstream repo MIT) [confirmed]; it fails on stable only because of two `#![feature]` gates that are stable today; with them removed it builds on stable 1.97 and decodes 72 of the 75 upstream fixture saves (3 fail on fields added later) [confirmed]. Decision: vendor its decoder into `dd-save` with the notice and patch the missing fields. ddsavelib carries little weight as a reason for Rust. The save format turned out simpler than assumed: field names are stored in plain text, so no name file is needed to recover them (4.6).
2. **The real reasons are "one language including training" and "simulator speed".** In CPU-first self-play, simulator throughput is the amount of training, and keeping simulator, training loop and inference in one language and one process removes conversion steps.
3. **The biggest risk is the maturity of the training ecosystem** (2.3). It was not in the initial opinion; the PoC checks it early, and the 2.4 fallbacks apply on failure.
4. **Cross-platform is not a goal.** Windows only, so Win32/WinRT are used directly.

## 4. Runtime structure

### 4.1 Process

Single process with separate threads. Nothing is injected into the game process.

```
dd-advisor.exe
 ├─ [UI thread]       Win32 message loop: overlay HUD window, tray icon, global hotkeys (RegisterHotKey),
 │                    low-level keyboard/mouse hooks (user-input detection, backup stop key)
 ├─ [observe thread]  save watcher (change notification -> copy -> decode) + screen capture (WGC frame callback) -> Observation
 ├─ [decide thread]   Observation -> legal actions -> Brain (rules / burn model / optional LLM) -> enforce_legal -> RankedActions
 └─ [act thread]      auto-play only: safety gate (incl. ConfirmGate) -> Actuator (SendInput) -> result check (against next observation)
        Connected by channels (mpsc). The emergency-stop flag is an atomic that every thread checks at every step.
```

- **Emergency stop.** The UI thread sets an atomic flag as soon as the stop hotkey arrives; the act thread checks it before every single input event (not only before every action). Input stops even if a decision takes long.
- **Release held input on stop.** One click or key press is several SendInput events (move, down, up). The Actuator tracks every key and mouse button it has pressed and not yet released. The stop path (and any error or panic path) sends the matching release events before the act thread parks. A test covers "stop between down and up".
- **User-input detection without self-triggering.** The tool's own SendInput events also count as input for APIs such as `GetLastInputInfo`, so those cannot be used. The UI thread installs low-level hooks (`WH_KEYBOARD_LL`, `WH_MOUSE_LL`) and ignores events that carry the injected flag (`LLKHF_INJECTED` / `LLMHF_INJECTED`). Any non-injected input pauses auto-play. The Actuator also tags its own events through the `dwExtraInfo` field so self-input can be told apart from input injected by other tools [inferred: standard Win32 behavior; verify in E6]. Hook callbacks only set flags and return, because Windows drops slow low-level hooks [inferred].
- **Stop keys.** Primary `Pause/Break`; a second key that laptops have (many laptops have no Pause key). `Ctrl+Alt+End` is not used (Remote Desktop uses it). Proposed second key: `Ctrl+Shift+Backspace` (provisional). E6 checks that both work while DD1 has focus and that DD1 does not use them. Because `RegisterHotKey` takes a key away from the game, the stop keys are also recognized in the keyboard hook as a backup.
- By default the decide thread does only local inference (no network). Only if the optional LLM is enabled does it make time-limited calls, falling back to the local Brain on failure or timeout.
- Training runs as a separate binary in the same workspace (`dd-train`). It is not shipped.

### 4.2 Cargo workspace

Skeleton created 2026-12-09 (rev 2) under `crates/`; placeholders only, no external dependencies yet.

| crate | Role | State |
|---|---|---|
| `dd-core` | Observation/Action/RankedAction types, `enforce_legal`, StateSource/Brain/Output traits; later feature-vector conversion, common errors, i18n catalog | ported from the Python draft, tested |
| `dd-data` | `.darkest`/`.json` game data parser (skill launch/target etc.), install path detection | placeholder |
| `dd-save` | read-only DSON parser (vendored ddsavelib), hashed-value name table, save folder detection, copy/backup management | placeholder |
| `dd-sim` | combat simulator (reuses `dd-data` rules), Rayon parallel batch runs | placeholder |
| `dd-brain` | rule Brain, model Brain (burn inference), optional LLM Brain, long-term strategy, value estimates | trivial baseline Brain |
| `dd-train` (bin) | self-play (PPO etc.), imitation learning, evaluation, value-head calibration; same process as `dd-sim` | placeholder |
| `dd-app` (bin `dd-advisor`) | shipped exe: config, overlay HUD, hotkeys, capture and screen recognition, Actuator (SendInput), ConfirmGate, thread wiring, logs | placeholder |

Planned splits when the code grows: `dd-vision` (capture, screen recognition, layout calibration) and `dd-act` (Actuator, coordinate mapping, safety gate, ConfirmGate) out of `dd-app`; a `dd-tools` bin for save/data dumps and labeling. Release profile: fat LTO, `codegen-units = 1`, strip, `panic = "unwind"` (needed to release held input on panic, 4.1); static MSVC CRT via `.cargo/config.toml`. Toolchain: stable with MSRV 1.97.

### 4.3 Overlay HUD

- **Primary: a plain Win32 layered window** created through the `windows` crate: `WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`, drawn with OS APIs (GDI or Direct2D/DirectWrite) or a pure-Rust rasterizer, updated with `UpdateLayeredWindow`. It follows the game window's position and size. It is click-through, never takes focus, and never moves or captures the real cursor.
- It carries the HUD defined in design.md section 11: the ranked-action box with percentages, the win-probability/value readout, and highlights anchored to on-screen game elements. Highlights need screen coordinates, so they depend on the `DisplaySetup` detection and layout calibration in `dd-vision`: normalized anchors per aspect ratio and game UI scale, calibrated at first run, multi-scale recognition (design.md 11.3-11.4).
- **Many graphics setups must be supported** (windowed, borderless, fullscreen; 4:3 to 21:9; up to 4K; DPI scaling; multi-monitor). The capture, overlay and input method is chosen per setup from the support matrix in design.md 11.3. Save-based advice does not depend on graphics settings and works in every setup; only highlights, screen recognition and auto-play input depend on capture/overlay/coordinates.
- The overlay must not appear in the tool's own capture. Per-window WGC capture of the game window may already exclude it; otherwise the overlay sets `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` (Windows 10 2004+) [inferred; verify in E5].
- **Fallback: a companion HUD window** (normal window; second monitor or side-by-side), for setups where the overlay cannot be shown. It shows the action list and readouts but no in-game highlights. If no capture method works, advice continues from save state only.
- `egui_overlay` is not used (1.1).
- **Exclusive fullscreen: unconfirmed, not ruled out.** Whether DD1's fullscreen is exclusive, and whether WGC capture and a click-through topmost overlay work over it, is unconfirmed and needs an experiment (E5b). Fallbacks: companion window, save-only advice, and a borderless recommendation with a setup helper that never writes game settings files (design.md 11.3). Windowed and borderless also need experiments (E5a) before auto-play is enabled in them.

### 4.4 ML inference and model files

- Model code is defined once in `dd-core`/`dd-brain`; training (`dd-train`) and inference (`dd-advisor`) share the definition. Weights use burn's record format (or our own simple format under P1b).
- The policy network has a policy head (action probabilities over the legal-action mask) and **value heads** for the win-probability scopes in design.md section 11 (fight, expedition; campaign later). Value heads are trained on simulator outcomes and calibrated against real logs; uncalibrated estimates are labeled as such in the HUD.
- Inference backend: `flex` (pure Rust). Target: one decision within tens of ms on one CPU core [inferred; to be fixed by the PoC]. The HUD shows the measured latency.
- Model files are embedded in the exe (if small) or placed in a `models/` folder next to it. If a burn version change alters the format, model and exe ship together.

### 4.5 Where decisions run: local by default, LLM optional

- **The default configuration makes no network calls at all.** Advice and auto-play must work fully without internet or an API key.
- The LLM is optional and off by default. **The supported LLM mode is a local LLM server that the user installs and runs themselves on `localhost`** (plain HTTP to loopback, no key, no TLS). Nothing LLM-related is shipped. Compatibility with specific local servers is [unverified].
- **The tool never stores an API key.** There is no config field for one. A remote API mode is not planned. If the user ever asks for it, the key is read only from an environment variable or Windows Credential Manager at the time of the call, and is never written to config, logs, backups or crash reports; it would also need a TLS stack, which falls under the 1.1 rule and needs user confirmation.
- With an LLM: per-call time limit, failure falls back to the local Brain, output must pass `enforce_legal`.
- Uses are limited to advice explanations and experiment comparisons; never on the required auto-play path.

### 4.6 State reading, read-only rule and save safety

New findings [confirmed, `docs/research/save-inspection.md`]: all 15 `persist.*.json` files of a town save parse fully against the public DSON spec; **field names are stored in plain text**, so no name file is needed for field names (only for some hashed values); hero rosters are nested DSON files; the advisor's semantic IDs (hero class, quirks, skills, buffs, monster class) are plain English strings, so save data is game-language independent. Battle state lives in `persist.raid.json` (plus `persist.map.json` for the map), which exist only while in a dungeon [confirmed from Orak's code and samples, `docs/research/orak-dd1-state.md`]. **When the game writes them during a battle is unknown, and the save lags the screen** (Orak waits a fixed time and rereads, and treats turn order from the save as unreliable).

- The save-timing experiment (E3/E4) is being run by an experiment runner on a fresh save slot. The state-reading approach for battle state (saves only, or saves plus screen recognition) is decided after its results (`docs/research/save-timing-experiment.md`). Screen recognition of the screen type and UI positions is needed either way (design.md section 3).
- Saves are never opened in the game folder: after a change notification the tool copies them to its own data folder and parses the copy (CLAUDE.md rule 1). A copy taken while the game is writing may be torn: the copy must decode completely, otherwise it is retried.
- Timestamped backups of the whole save folder go to the tool's data folder when auto-play starts and after each expedition. Restoring a backup is a manual user action with the game and Steam closed, because the save folder is synced by Steam Cloud and a restored file can be overwritten or cause a sync conflict (README).
- Before every input the act thread checks "is the game window in the foreground, and is the recognized screen the expected one"; otherwise it stops.
- DSON parser verification without Java: (1) unit tests against the public spec, (2) a ported ddsavelib decoding routine as a test-only reference (MIT notice). (1) and (2) come from the same spec, so they are not independent. **(3) comparison with values shown in the game (gold, hero names/levels, HP, stress) is the acceptance test.**

### 4.7 Training approach and data

Training runs in `dd-train` (Rust, CPU-first, small models); the shipped exe loads the resulting weights.

| Rank | Data source | What it gives | Pros | Cons/risks | Verdict |
|---|---|---|---|---|---|
| 1 | **Simulator self-play (RL)** | combat policy/value function, later extended to expeditions | unlimited data, no human data, parallel on all CPU cores with Rayon; thousands of fights per second may be possible [inferred] | simulator fidelity is the ceiling (monster desire rules, probabilities, status effects); must be checked against real logs; town/long-term planning is large to simulate, so later | **First** |
| 2 | **User's own play (advice-mode logs)** | (observation, action the user actually took, result) tuples; imitation learning, simulator validation, evaluation | real game distribution; only logging needed | small and slow; capped at the user's skill; the user's action must be inferred from observation changes (accuracy unknown) | **Second.** Local storage only, after consent |
| 3 | Video extraction (YouTube etc.) | other players' action sequences | variety of expert play | high cost (resolution/UI/language/mod differences, action inference, edited videos); downloading may raise platform terms/copyright issues [unverified: terms not reviewed]; uneven quality | **Low priority / optional** |
| - | Rule Brain self-data | rule Brain records in simulator/real game | cheap policy pre-training (imitation) | cannot exceed the rules | Initial value for rank 1 |

Design consequence of CPU training: observations are structured feature vectors (unit rank/HP/stress/status/skill availability etc.), not images, trained into a small MLP; illegal actions are masked with the same rules as the legal-action filter. The screen-recognition model is kept separate from the policy model and small.

### 4.8 i18n

Localization is deferred, but the mechanism exists from day one.
- **Tool UI strings**: every user-visible string (overlay HUD, tray menu, dialogs, log messages shown to users, README-referenced messages) goes through a message-key lookup. English is the default catalog compiled into the exe; locale files (e.g. `locales/<lang>.ftl` or similar) can be added later without code changes. Crate choice (a Fluent-based crate vs. a small in-house key/value catalog) is [unverified] and left to implementation; a small in-house catalog is acceptable to keep dependencies minimal.
- **Game-side identity**: heroes, classes, skills, monsters, items, quirks, dungeons and buildings are identified by the game's **internal English IDs** (as found in the data files and save fields), never by displayed text. Display names, if shown, are looked up from the game's own localization files by ID (`localization\` holds `.loc2` tables for 12 languages [confirmed, save-inspection section 6]; their format is [unverified]).
- **Consequence for vision**: recognizers must not read localized text to decide state or targets. Use positions, icons, colors, digits and IDs from saves. This keeps the tool working with any game language (the game ships many languages, including Korean). Templates containing text are not allowed as the only signal.
- **Logs and training data** store internal IDs only, so data collected on one game language is reusable on another.
- Advice explanations are generated from message keys + parameters (IDs, numbers), not free text, so they can be localized later. Optional LLM explanations are the exception and are labeled as such.

### 4.9 Input method and irreversible-action gate

- Input is keyboard/mouse through SendInput. Orak drives DD1 with a **simulated gamepad** (x360ce emulator + config) [confirmed, orak-dd1-state.md]. A virtual gamepad needs an emulator or driver installed outside our exe, so it is not the default; whether DD1 offers keyboard shortcuts that make mouse clicks unnecessary for some actions is [unverified] (E6).
- **ConfirmGate** (generic, in `dd-act`) exists from the first phase that injects input (roadmap Phase 3). Every action the Brain wants to execute is classified by kind; kinds on a deny-list require the user to press a confirm key before the Actuator acts. Default: **confirmation required**. The list grows in each later phase: dismissing a hero, selling or discarding items/trinkets, spending above a threshold, permanent upgrades, entering a boss or final dungeon, abandoning/retreating from an expedition, risky curio interactions, any dialog that is a permanent choice. Unknown action kinds are treated as deny-listed.
- DD1 has permadeath and autosave, so auto-play development and completion tests run on a spare or new save slot, never on the user's real campaign (roadmap Phases 3-5).

## 5. Consequences and risks

Benefits: one language across the whole pipeline, simple distribution (exe, no installer), local decisions with no API cost, fast capture/recognition loop, simulator speed for CPU self-play, no model conversion between training and inference, strong types to enforce invariants such as the legal-action filter.

Risks (highest first):
1. **Maturity of Rust ML training** (2.3): burn breaking changes, early RL crates that target older burn versions, unknown CPU training speed. Mitigation: pin versions, write PPO ourselves, early PoC, P1b fallback, then 2.4 proposals for the user.
2. **Screen recognition/input unverified** (E5a-E5g/E6): whether DD1 accepts SendInput, whether the overlay shows, especially in fullscreen and across resolutions, aspect ratios, DPI and monitors. Save-based advice is unaffected by this risk. If the game runs as administrator, Windows blocks input from normal-privilege programs (UIPI) [inferred: general Windows knowledge, not verified with this game]. The tool should not be run as administrator.
3. **Battle state timing** (4.6): if the save is written too rarely or lags too much, combat depends on screen recognition, which raises recognition risk.
4. **Simulator fidelity**: the ceiling of self-play. Comparison with real logs is mandatory.
5. Development speed: slower than Python, offset by compiler checks that reduce agent mistakes.
6. Windows Graphics Capture per-window capture (`CreateForWindow`) needs **Windows 10 1903 (build 18362) or later** [confirmed, Microsoft Learn via QA review C16]. On Windows 10 a yellow capture border is shown; turning it off (`IsBorderRequired`) needs build 20348+, user consent and a manifest capability [confirmed], so on Windows 10 the border stays.
7. Users need no Rust toolchain (shipped exe). Developers/CI need the Windows MSVC toolchain.

## 6. Follow-ups (outside this ADR; handled by the responsible team)

1. **Done 2026-12-09 (rev 2).** Harness switch: remove `pyproject.toml`; update `CLAUDE.md` commands (pytest/ruff -> `cargo test`/`cargo clippy`/`cargo fmt --check`) and the rule 5 exception (pip -> crates.io via cargo), `.github/workflows/ci.yml` (windows-latest build + pure-logic tests), `run-checks` skill, `harness-changelog.md`. (Harness team; meaning change, so head approval procedure.)
2. Replace procedures that use the Java tool (DarkestDungeonSaveEditor), e.g. `.claude/skills/dd1-save-inspection`, with a Rust `dd-tools` save dump. (Harness team)
3. **Done 2026-12-09 (rev 2).** Port the Python draft schema (state/brain/io) in `src/dd_advisor/` and `tests/test_legal.py` to `dd-core`, then delete the Python code (R0). (Implementation team)
4. **Partly done 2026-12-09 (rev 2):** workspace skeleton, MSRV/edition, release settings (static CRT, LTO), dependency audit of the planned crates (`docs/research/language-verification.md`). Open: pin burn when the first crate uses it. (Implementation team)
5. `dd-save` read-only DSON parser: vendor the ddsavelib decoder (notice kept), patch the 3 unknown fields, test against the 75 upstream fixtures (MIT) and the user's town saves, plus the in-game value acceptance test (4.6). (Implementation team)
6. Install/save path detection: Steam path from the registry -> `libraryfolders.vdf` -> app 262060 -> install folder, `userdata\<id>\262060\remote\profile_N`. Write it ourselves (registry via `windows` + a small VDF subset parser): `steamlocate` 2.1.1 (MIT) pulls `pest` -> `psm`/`stacker` assembly on Windows, which the 1.1 rule keeps out of the shipped exe; use it as a reference only. (Implementation team)
7. **ML PoC (top risk)**; rev 2 answered only `burn-rl` provenance (official, interfaces only) and the compile/dependency checks. All speed numbers are still to be measured on the user's desktop: (a) small MLP CPU training on burn `flex` on the user's desktop (`cpu` stays excluded, see 1.1), (b) masked PPO written directly on a toy environment until it converges, (c) Rayon parallel environment throughput, (d) `flex` inference latency, (e) check `burn-rl` (publisher, burn version, fit), (f) a value head trained on toy outcomes with a calibration check. Record failure criteria and results as an ADR amendment; on failure switch to P1b. (Implementation team + opus review)
8. Capture/input/overlay PoC: capture the DD1 window with `windows-capture`, SendInput click reception, overlay display and capture method per display mode, resolution, aspect ratio, DPI and monitor setup (design.md 11.3-11.5, experiments E5a-E5g), overlay excluded from capture, both stop keys, injected-flag filtering in low-level hooks, release of held input. Needs the user's PC -> add to E5/E6 in `docs/phase0-recon.md`. (Research team + user)
9. Update `docs/phase0-recon.md`: R3 becomes "ddsavelib: nightly/2020/no license metadata -> reference only, own parser; field names are plain text"; remove the Java tool from the E2 procedure. **Also update `docs/research/save-inspection.md` section 8**: its suggestion of a Python DSON reader and the Java jar route are superseded by the Rust `dd-save` parser (R0). (Research team)
10. Log format includes an "inferred user action" field (rank-2 data in 4.7). Local only, enabled after consent. (Implementation team)
11. `dd-sim` design doc: scope (combat -> expedition), monster desire rules, comparison with real logs, training-loop interface, outcome labels for value heads. (Design team)
12. Survey SpireNet's training approach (simulator structure, CPU/GPU needs) as a reference for our training design. (Research team)
13. i18n scaffolding (4.8): message-key lookup + English default catalog in `dd-core` or a small `dd-i18n` crate; lint/test that forbids hard-coded user-visible strings outside the catalog. (Implementation team)
14. Locate DD1 string tables (localization files) in the install folder and confirm they map internal IDs to display names; add to E1. (Research team + user)
15. Decide battle-state reading (saves only vs saves plus screen) after `docs/research/save-timing-experiment.md` (4.6). (Design team, after the experiment runner reports)

## 7. Sources consulted (summary, 2026-12)
- docs.rs: `ddsavelib` 0.1.1, `windows-capture` 2.0.1, `ort` 2.0.0-rc.15 (for comparison), `enigo` 0.6.1 (Cargo.toml), `global-hotkey` 0.11.0, `burn` 0.22.1, `thrust-rl` 0.4.0, `ember-rl` 0.3.4, `rl4burn` 0.1.1, `burn-rl` 0.21.0, `rayon` 1.12, cubecl-cpu README
- lib.rs: `egui_overlay` 0.9.0, `glfw-sys-passthrough`, `steamlocate` 2.0.1
- GitHub README: `robojumper/DarkestDungeonSaveEditor`, `tracel-ai/burn`, `huggingface/candle`, `robertknight/ocrs`, `pykeio/ort`, `go-vgo/robotgo`, `gorgonia/gorgonia`, `dotnet/TorchSharp`, `YuuLuo/spire-advisor`, `krafton-ai/Orak` (code read, not run)
- Microsoft Learn: `OcrEngine.AvailableRecognizerLanguages`, .NET Native AOT deployment, `IGraphicsCaptureItemInterop::CreateForWindow`, `GraphicsCaptureSession.IsBorderRequired`
- Project research: `docs/research/adr-0001-review.md`, `docs/research/save-inspection.md`, `docs/research/orak-dd1-state.md`

## Revision log

- **2026-12-09, rev 1** (after independent QA review `docs/research/adr-0001-review.md`; status stays Proposed):
  - Whole ADR translated to English (M6).
  - 1.1: explicit rule for bundled C/C++; burn `cpu` (vendored LLVM/MLIR) flagged as a dev-only exception candidate needing user confirmation; `egui_overlay` (GLFW C + OpenGL) flagged as a reason to avoid (M2).
  - 2.3: recorded that thrust-rl (burn ^0.21, NdArray) and ember-rl (burn ^0.20.1) target older burn versions and cannot be linked next to pinned 0.22; added `burn-rl` 0.21.0 to the PoC check; masked PPO on burn stays the default; closed the LLVM-install question (vendored) (M3, C4).
  - 2.4: added P1b (hand-written Rust MLP/PPO without burn) as the first fallback and a template/rule vision fallback; P2 and P3 are explicitly user choices (M1).
  - 2.2/3.1: removed the "only light candidate that can train" overclaim; one line on Zig/Odin/Nim (L1).
  - 4.1: emergency stop releases held keys/buttons; user-input detection via low-level hooks that ignore injected input; second stop key for laptops (M5, L4).
  - 4.3: plain Win32 layered window is the primary overlay; overlay carries the HUD (design.md section 11) (M2, head update on UI); many graphics setups supported via a per-setup choice of capture/overlay/input, exclusive fullscreen marked unconfirmed with fallbacks instead of excluded (head update on graphics setups).
  - 4.4: value heads for win-probability scopes; uncalibrated estimates labeled.
  - 4.5: no stored API key; supported LLM mode is a user-run localhost server; any remote key only from env var / Credential Manager, never written (M4).
  - 4.6: save findings (plain-text field names, battle state in `persist.raid.json`, unknown timing, save lags screen); save-timing experiment pending; Steam Cloud restore note; torn-copy retry; in-game values as acceptance test (L5, L8).
  - 4.9 (new): input method note (Orak uses a simulated gamepad); generic ConfirmGate from the first input phase; spare save slot for tests (H1).
  - 5: WGC needs Windows 10 1903+; capture border on Windows 10 (C16, L2).
  - 6: follow-ups 7, 8, 9 extended; follow-up 15 added (L7).

- **2026-12-09, rev 2** (language/ecosystem verification, `docs/research/language-verification.md`; status -> **Accepted** by the user):
  - Rust confirmed after comparison with Python, C#/.NET and C++/Go using published benchmarks and registry/dependency checks (no own benchmarks, per the user); scoring and reuse inventory in the research doc. Training speed vs PyTorch stays [unverified] until the ML PoC.
  - 2.3: `burn-rl` is the official 0.22.1 crate with interfaces only (no PPO); burn-train `rl` is off-policy only; verification numbers added. `ndarray` backend deprecated; `cpu` backend dependency graph confirmed native (LLVM, cmake, aws-lc).
  - 3 / 3.1: ddsavelib has `MIT OR Apache-2.0` metadata and builds on stable after removing two attribute lines -> vendor and patch instead of rewriting; reuse-first rule added.
  - 4.2: workspace skeleton created with seven crates (`dd-vision`, `dd-act`, `dd-tools` deferred as later splits); release profile keeps `panic = "unwind"`.
  - 6: follow-ups 1 and 3 done, 4 partly done, 5 and 6 updated (vendor ddsavelib; write Steam detection because steamlocate pulls assembly on Windows), 7 narrowed.
  - Known gap: no Windows build in the sandbox (proxy blocks the Windows std); covered by the new `windows-latest` CI job and the user's PC.
