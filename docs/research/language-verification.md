# Language and ecosystem verification (single-language rule)

- Date: 2026-12-09. Author: language/ecosystem verifier (assigned by the head after the user asked to "pick Rust only if it is truly efficient, verify library support, reuse open source wherever possible").
- Inputs: ADR 0001, `docs/design.md`, `docs/roadmap.md`, `docs/research/training-speedup.md`, `docs/research/prior-art-and-data-sources.md`, `docs/HANDOFF.md`, `docs/decision-log.md`.
- Method: crates.io API metadata (version, license, release date, downloads) pulled on 2026-12-09; crate sources read from the cargo registry; dependency graphs resolved with `cargo tree` for `x86_64-unknown-linux-gnu` and `x86_64-pc-windows-msvc`; compile checks only; performance claims from **published sources** (section 2, all secondhand); PyPI metadata for the Python stack; NuGet pages for TorchSharp.
- Tags as in ADR 0001: [confirmed] read in a primary source or checked by compiling today; [secondhand] a number reported by someone else; [partial] secondary or indirect; [inferred] judgment; [unverified] could not be checked.
- **Verdict: Rust** (section 7). ADR 0001 is accepted with the corrections listed in section 8.

## 1. Environment and limits of this verification

| Item | Value |
|---|---|
| Machine | Linux sandbox, `nproc` = 2 (Intel Xeon @ 2.30 GHz, AVX2 + AVX-512F + FMA), 7 GB RAM |
| Toolchain | rustc/cargo 1.97.0 stable (2026-07), Python 3.13.18 + NumPy 2.5.3 (OpenBLAS 0.3.34) for the comparison |
| Network | crates.io and PyPI reachable. **static.rust-lang.org is denied by the proxy policy (HTTP 403)**, so the Windows standard library (`rust-std` for `x86_64-pc-windows-gnu`/`msvc`) and `rust-src` could not be installed. `cargo check --target x86_64-pc-windows-*` was therefore **not possible** [confirmed]. api.nuget.org is denied too. The GitHub API is not enabled for this session; two github.com page fetches hit the fetch service's rate limit (jjong0/dd-overlay could not be re-read today). |
| Substitute evidence for Windows | `cargo tree --target x86_64-pc-windows-msvc` (resolves the real Windows dependency graph, no std needed), scan for C/assembly build steps (`cc`, `cmake`, `bindgen`, `*-sys` with native code), feature lists of the `windows` crate, docs.rs build history (windows-capture builds for `x86_64-pc-windows-msvc`). **A real Windows build is still unverified**; the new CI job on `windows-latest` and the user's PC close this (section 9). |

No performance numbers in this document are our own measurements (section 2).

## 2. Performance evidence (published sources only)

Per the user's instruction (2026-12-10), this decision rests on **published benchmarks and other people's reports**, not on our own measurements. All numbers in this section are **secondhand**: they come from the cited authors, on their hardware, and are not reproduced by us.

| Source (date read) | What it reports | Relevance |
|---|---|---|
| burn-flex README, docs.rs, https://docs.rs/crate/burn-flex/0.21.0/source/README.md (read 2026-12-10) | burn-flex is a from-scratch pure-Rust CPU backend replacing burn-ndarray (std/no_std/Wasm, rayon multi-threading, portable SIMD incl. AVX2/AVX-512). On an Apple M3 Max the authors report square matmul 1.4-3.1x faster than burn-ndarray and "as fast or faster" than candle-core across their bench files (batched matmul 8-11x). **No comparison with PyTorch is published.** [secondhand] | Our nets are matmul-bound MLPs; flex is the maintained, fastest pure-Rust CPU path in burn. Speed relative to PyTorch CPU stays **[unverified]** until the ML PoC on the user's PC. |
| burn crate docs 0.22.1, https://docs.rs/crate/burn/0.22.1 (read 2026-12-09 from the crate source) | `ndarray` and `tch` backends deprecated; `flex` is the pure-Rust CPU backend; `cpu` is CubeCL (LLVM). [confirmed, docs] | Backend choice. |
| mini-spire blog, https://rhp.bearblog.dev/mini-spire/ (cited in `training-speedup.md`, 2026-12) | Native C++ Slay the Spire fight: about 145k env steps/s alone vs about 4.3k steps/s during SB3 maskable-PPO training on an M1 CPU. [secondhand] | A native simulator is fast; **training (network + framework), not the env, is the bottleneck**. |
| bluefireF5ran/darkest-dungeon-rl-sim (Python DD1 sim, cited in `prior-art-and-data-sources.md`) | About 1,400-1,500 env steps/s with 12 envs in Python; 12M steps took about 2-3 h. [secondhand, author's numbers] | The only published DD1-specific simulator speed: a pure-Python DD1 sim is roughly two orders of magnitude below native-sim figures in the next rows. |
| sts_lightspeed README, https://github.com/gamerpuppy/sts_lightspeed (cited in `training-speedup.md`) | About 1M random playouts in 5 s on 16 threads (C++). [secondhand, hardware not named] | Native roguelike sims reach 10^5-10^6 playouts/s. |
| PufferLib 2.0 (RLJ 2025), https://rlj.cs.umass.edu/2025/papers/RLJ_RLC_2025_151.pdf (cited in `training-speedup.md`) | Native C envs above 1M steps/s per core; their speed comes from native envs writing into preallocated arrays, **not from Python**. [secondhand] | Even the fastest Python RL stack moves the simulator into a native language, i.e. a second language under our rule. |
| PyPI metadata (2026-12-09) | CPU `torch` 2.15.0 Windows wheel 127 MB; PySide6-Essentials 6.12.1 81.9 MB (LGPL-3.0/GPL-2.0); NumPy 2.5.5 12.9 MB. [confirmed, registry metadata] | Install weight of a Python product. |
| nuget.org (2026-12-09) | `TorchSharp-cpu` 0.107.0 depends on `libtorch-cpu` 2.10.0; `libtorch-cpu-win-x64` 2.10.0 is a 76 MB package of native LibTorch DLLs. [confirmed, package pages] | Install weight of a .NET product with training. |

Reading: published evidence says (1) simulator speed in a native language is 10-100x+ above Python, and serious Python RL stacks get speed by writing the env natively; (2) at small model sizes the RL training step dominates, and burn's flex backend is the maintained fast pure-Rust path, but **no published burn-vs-PyTorch CPU comparison exists**, so training speed parity is an open risk checked by the ML PoC (ADR follow-up 7, benchmark B3 in `training-speedup.md`) on the user's machine.

Non-authoritative note: during this verification a scratch PoC was also built in `/tmp` before the instruction above arrived. Its numbers are **not used** for the decision and are not reproduced here. What it did establish is non-numeric and is kept: burn 0.22.1 with `std,flex,autodiff,optim,rl` compiles and runs a forward+backward+Adam MLP on stable Rust 1.97 with no C/C++ in its dependency graph; a hand-written MLP's manual gradients pass a numerical gradient check; a zero-allocation, seeded toy sim is bit-reproducible. These are compile/correctness checks, not benchmarks.

## 3. Ecosystem verification per capability

Versions, licenses and dates are from the crates.io API on 2026-12-09 [confirmed] unless marked. "Win C?" = whether the crate's Windows dependency graph compiles C/assembly.

| Capability | Crate / option | Version (date) | License | Maintenance signal | Win C? | Finding |
|---|---|---|---|---|---|---|
| ML framework | **burn** (+ `burn-flex`, `burn-autodiff`, `burn-optim`) | 0.22.1 (2026-10-20); 0.23.0-pre.3 (2026-11-30) | MIT OR Apache-2.0 | 2.7M downloads, 1.35M recent; active, pre-1.0 with breaking changes | no (`flex`) | Compiles on stable 1.97 (compile check). New 0.22 API: models have no backend type parameter (`Device::flex()`, `device.autodiff()`). `ndarray` and `tch` backends are deprecated. Optimizers: Adam, AdamW, SGD, RMSprop, Lion, Muon and more [confirmed, source]. |
| ML: CubeCL CPU backend | burn `cpu` | 0.22.1 | MIT OR Apache-2.0 | - | **yes** (LLVM, cmake, aws-lc) | Excluded. |
| ML: alternative | candle-core / candle-nn | 0.11.1 (2026-10-31) | MIT OR Apache-2.0 | 13.4M downloads | not checked | Inference-first; fallback only. |
| ML: LibTorch | tch | 0.27.0 (2026-11-10) | MIT/Apache-2.0 | active | LibTorch | Excluded (native runtime). |
| ML: stale | dfdx | 0.13.0 (**2023-07-27**) | MIT OR Apache-2.0 | 8k recent downloads | - | Rejected: no release for 3 years. |
| ONNX inference | tract-onnx | 0.23.11 (2026-11-27) | MIT OR Apache-2.0 | active, pure Rust | not checked | Not needed: same-language weights, no ONNX step. Fallback only. |
| ONNX inference | ort | 2.0.0-rc.15 (2026-10-19) | MIT OR Apache-2.0 | active | ONNX Runtime | Excluded (native runtime). |
| Matmul kernel | matrixmultiply | 0.3.11 (2026-07-14) | MIT/Apache-2.0 | 186M downloads | no | Kernel for the P1b hand-written MLP. Alternatives: gemm 0.19.0 (MIT, used by burn-flex), faer 0.24.4 (MIT). |
| Arrays | ndarray | 0.17.2 (2026-01-10) | MIT OR Apache-2.0 | 161M downloads | no | Optional for tooling; not needed for the core path. |
| RL interfaces | **burn-rl** | 0.22.1 (2026-10-20) | MIT OR Apache-2.0 | **published from the tracel-ai/burn repo**, same version as burn | no | **Correction to ADR 2.3:** it is the official Burn crate and matches 0.22. Content (read): `Environment`, `Policy`, `PolicyLearner`, `TransitionBuffer`, `AsyncPolicy` (auto-batching), about 1,200 lines. **No PPO.** |
| RL training loop | burn-train `rl` feature | 0.22.1 | MIT OR Apache-2.0 | official | no (with `default-features = false`; its default `sys-metrics` pulls `nvml-wrapper`) | Off-policy learner, env runners (sync/async), checkpointing, metrics; about 2,500 lines. **No PPO** (PPO is on-policy). |
| RL algorithms | thrust-rl 0.4.0 (2026-07-10, 94 downloads), ember-rl 0.3.4 (2026-03-25, 300), rl4burn 0.1.1 (2026-03-17, MIT, 126), border-core 0.0.8 (2025-05-17) | - | MIT OR Apache-2.0 / MIT | very few users | - | Not dependencies (older burn, tiny user base). License allows porting pieces (e.g. masked PPO loss) with notice. |
| Data parallelism | **rayon** | 1.12.0 (2026-04-14) | MIT OR Apache-2.0 | 735M downloads | no | Standard; compiles here. |
| RNG | **rand** 0.10.5 (2026-12-09), **rand_pcg** 0.10.3, rand_xoshiro 0.8.2 | - | MIT OR Apache-2.0 | very high | no | Named, portable PRNGs for deterministic sims. |
| Win32/WinRT bindings | **windows** | 0.101.0 (2026-11-30) | MIT OR Apache-2.0 | Microsoft, 453M downloads | no | Features present [confirmed, Cargo.toml]: `Win32_UI_WindowsAndMessaging`, `Win32_UI_Input_KeyboardAndMouse`, `Win32_Graphics_Gdi`, `Win32_Graphics_Direct2D`, `Win32_Graphics_DirectWrite`, `Win32_Graphics_Dxgi`, `Graphics_Capture`, `Win32_System_WinRT_Graphics_Capture`, `Media_Ocr`, `Win32_System_Registry`, `Win32_Security_Credentials`, `Win32_UI_Shell`. |
| Screen capture | **windows-capture** | 2.0.1 (2026-08-08) | MIT | 3.6M downloads, 2.5M recent; docs.rs builds for `x86_64-pc-windows-msvc` succeeded on 2026-08, 2026-10 and 2026-12 [confirmed, docs.rs builds page] | no (40 crates) | WGC + DXGI duplication with frame callbacks. Pins `windows` 0.62. |
| Screen capture | xcap | 0.9.11 (2026-11-28) | Apache-2.0 | 3.5M downloads | no (48 crates) | Cross-platform; not needed (Windows only). |
| Input | enigo | 0.6.1 (2025-08-28) | MIT | 4.5M downloads | no (21 crates) | Supports scancodes and a `dwExtraInfo` value on injected events [confirmed, source]. Pins `windows` 0.61. |
| Hotkeys | global-hotkey | 0.11.0 (2026-12-03) | Apache-2.0 OR MIT | tauri-apps, 9.4M | no (17 crates) | Wraps `RegisterHotKey`; we also need low-level hooks, so direct Win32 is simpler. |
| Tray icon | tray-icon | 0.28.0 (2026-12-03) | MIT OR Apache-2.0 | tauri-apps, 52.8M | no (20 crates) | Candidate. |
| Overlay drawing | tiny-skia 0.12.0 (BSD-3-Clause), fontdue 0.9.5 (MIT/Apache/Zlib), ab_glyph 0.2.32 (Apache-2.0) | - | permissive | high | no | Pure-Rust 2D rasterizer and font rasterizers for the layered-window HUD. OS alternative: Direct2D/DirectWrite through `windows`. |
| GUI window | egui / eframe | 0.38.0 (2026-12-01) | MIT OR Apache-2.0 | 28M+ downloads | no (230 crates; renders through OpenGL via `glow`, or `wgpu`) | Candidate for a companion/settings window only. `egui_overlay` 0.9.0 (2024-11-03) stays rejected (bundled GLFW C). |
| GPU | wgpu | 31.0.1 (2026-12-05) | MIT OR Apache-2.0 | active | no | Not needed. |
| Images | **image** 0.25.10 (MIT OR Apache-2.0), **imageproc** 0.27.0 (MIT, includes template matching) | - | permissive | high | no | Vision fallback (templates, colour/layout rules). `template-matching` 0.2.0 (2023) rejected. `opencv` 0.102.0 excluded (native OpenCV). |
| OCR | Windows `Windows.Media.Ocr` via `windows` feature `Media_Ocr` (OS API) | - | OS | - | no | Digits-only last resort (languages depend on installed packs). |
| OCR | ocrs 0.14.0 + rten 0.28.0 | 2026-11-08 | MIT OR Apache-2.0 | active | not checked | Pure Rust; needs model files. Option, not default. |
| Serialization | **serde** 1.0.230, **serde_json** 1.0.157 | 2026-12 | MIT OR Apache-2.0 | very high | no | Config, logs, data dumps. Binary formats: postcard 1.2.0 or bincode 3.0.0; burn's own record format (`burn-store`) for weights. |
| Config | **toml** 1.2.3 | 2026-11-25 | MIT OR Apache-2.0 | very high | no | `config` 0.15.27 / `figment` 0.10.19 not needed. |
| App folders | **directories** 6.0.0 | 2025-01-12 | MIT OR Apache-2.0 | 89M | no (`dirs-sys` is pure Rust over `windows-sys`) | Known folder paths. |
| i18n | **fluent-bundle** 0.16.0 | 2025-05-22 | Apache-2.0 OR MIT | Project Fluent (Mozilla), 28M | no (27 crates) | Message keys + `.ftl` catalogs; English catalog embedded with `include_str!`. Alternatives: fluent-templates 0.15.1, rust-i18n 4.2.4 (MIT), i18n-embed 0.16.0. |
| CLI | **clap** 4.6.10 | 2026-11-24 | MIT OR Apache-2.0 | very high | no | dd-train / dev tools. |
| Logging | **tracing** 0.1.44 + **tracing-subscriber** 0.3.23 | - | MIT | very high | no | Or `log` 0.4.35 + `env_logger` 0.11.13. |
| Errors | **thiserror** 2.0.21, **anyhow** 1.0.105 | - | MIT OR Apache-2.0 | very high | no | - |
| File watching | **notify** 9.0.0 | 2026-11-21 | CC0-1.0 | 222M | no (13 crates) | Save-folder change notifications. |
| Steam path | steamlocate 2.1.1 | 2026-08-13 | MIT | 286k | **yes**: on `x86_64-pc-windows-msvc` it pulls `keyvalues-parser` -> `pest` 2.9.7 -> `pest_stack_guard` -> `psm`/`stacker`, which are unconditional there and compile assembly via `cc` [confirmed, cargo tree + Cargo.toml] | Not in the shipped exe. Write our own: registry value via `windows` + a small VDF subset parser (steamlocate as an MIT reference). |
| IPC / TCP | std::net (localhost HTTP for the optional LLM); interprocess 2.4.11 (0BSD OR Apache-2.0) if pipes are needed | - | - | - | no | tokio not needed. |
| DSON saves | **ddsavelib** | 0.1.1 (**2020-07-20**) | **MIT OR Apache-2.0** (crate metadata) [confirmed]; repo LICENSE MIT (Copyright 2018 robojumper) | upstream repo still has the Java editor and `rust/ddsaveedit` | no (deps: byteorder, dtoa, itoa, once_cell, string_cache) | **Correction to ADR 3.1:** crate metadata does carry a license. It fails on stable only because of two `#![feature]` gates (`try_reserve`, `or_patterns`), both stable today. With those 2 lines removed it **builds on stable 1.97 and its doc test passes** (compile/correctness check); a decode smoke test over the 75 `persist.*.json` fixtures in the upstream repo's `src/test/resources` (MIT): **72 decoded, 3 failed** with `UnknownField` (`added_buffs`, `dead_hero_entries`, `valid_additional_mash_entry_indexes`), edge cases added upstream after 2020. About 2,400 lines. |
| DD1 game data (`.darkest`) | none on crates.io | - | - | - | - | Write our own (format is simple, see `game-install-inventory.md`). |

### 3.1 DD1-specific repositories (license decides reuse)

| Repository | Language | License | Decision |
|---|---|---|---|
| robojumper/DarkestDungeonSaveEditor | Java + Rust (`rust/ddsaveedit`: ddsavelib, ddsaveedit, wasm) | MIT [confirmed, LICENSE file] | **Vendor** ddsavelib's decoder into `dd-save` with the MIT/Apache notice; use the 75 fixture saves as test data with the MIT notice. Read path only. |
| jjong0/dd-overlay | Rust + Tauri + React | no license file [from `prior-art-and-data-sources.md`; could not be re-read today because of the fetch rate limit] | **Ideas only**: combat calculator, rollout advisor, save-timing observation. Copy nothing. |
| BigOrange-001/DD-Steward | Rust (`crates/`), 2 commits | none shown [confirmed, repo page today] | Ideas only. |
| bluefireF5ran/darkest-dungeon-rl-sim | Python | no license file [prior-art doc] | Ideas only (observation/action design, training numbers). |
| krafton-ai/Orak (DD1 module) | Python | MIT [prior-art doc] | Logic may be ported with notice; mostly reference. |
| kgleken/DarkestDungeonBot | Python | MIT [prior-art doc] | Reference only. |
| darkestdungeon.wiki.gg | text | CC BY-NC-SA 4.0 | Derive numbers and cite; never paste text. |

## 4. Alternatives under the one-language rule

Scores 1 (poor) to 5 (best), judged for this project: CPU-bound simulator, small MLPs, Windows-only overlay/capture/input, a single install for other people.

| Criterion | (a) Rust all-in | (b) Python all-in | (c) C#/.NET all-in | (d) C++ | (d) Go |
|---|---|---|---|---|---|
| Simulator speed | 5 (native; published native roguelike sims reach 10^5-10^6 steps/s, section 2) | 1 (published Python DD1 sim: about 1.4-1.5k env steps/s with 12 envs; fast Python RL stacks move envs to native code) | 4 [inferred: JIT, GC pauses manageable] | 5 | 4 |
| ML ecosystem and reuse | 3 (burn trains and infers; RL interfaces official but no PPO; we write PPO, about 500-800 lines) | 5 (PyTorch 2.15.0, gymnasium 1.4.0, SB3 2.9.2 + sb3-contrib MaskablePPO, all MIT/BSD, current) | 2-3 (TorchSharp 0.107.0 needs 76 MB LibTorch; ML.NET has no RL) | 2 (LibTorch C++ heavy) | 1 (no maintained training stack) |
| Training compute at our size | 3-4 (burn-flex is the fastest pure-Rust burn CPU backend per its authors; no published comparison with PyTorch: [unverified]) | 5 (PyTorch CPU kernels, MKL/oneDNN; best-known CPU path [inferred: widely known]) | 4 [inferred, LibTorch kernels] | 5 | 2 |
| Windows capture / input / overlay | 5 (`windows` 0.101, windows-capture 2.0.1, all pure Rust) | 4 (pywin32 312, dxcam 0.3.0, mss 10.2.0, PySide6 6.12.1) | 5 (WinRT/Win32 first-class) | 5 | 2 (cgo for most) |
| Install simplicity for others | 5 (one static exe; no runtime) | 1-2 (bundle Python + torch + Qt: hundreds of MB; or ask users to install Python) | 3 (self-contained .NET plus LibTorch DLLs) | 4 | 5 |
| Binary weight | 5 | 1 | 2 | 4 | 5 |
| Our time to first working version | 3 (slower to write; compiler catches agent mistakes; burn makes clean builds slow, several minutes [observed in compile checks]) | 5 (fastest prototyping, SB3 gives PPO in a day) | 3 | 2 | 3 |
| Risk | burn churn (pin, 0.23 is coming), own PPO correctness | slow sim forces a second language (C/Cython/Rust) for speed, which breaks the rule; distribution pain | LibTorch weight; RL from scratch anyway | memory safety, build complexity | ML gap |
| **Total (rough)** | **32-33** | **22-24** | **25-26** | **32** | **24** |

Does training in the same language matter? Yes, for three concrete reasons here: (1) the simulator, legal-action mask and feature extractor must be **the same code** in training and in the shipped exe (training-speedup 3.4/3.5); in Python + native-sim that means bindings and two codebases; (2) the inner loop is sim-bound as much as net-bound, and the published gap between Python and native simulators is one to two orders of magnitude; (3) no model conversion step. Python's real advantage is ready-made PPO (SB3/MaskablePPO) and plotting; at our model size this saves days, not months, and costs distribution weight and a second language for the simulator. C++ scores close to Rust on speed but loses on safety and agent-written-code reliability, and has no better ML reuse.

## 5. Reuse inventory (need -> choice -> decision)

Decision values: **adopt** (dependency), **vendor** (copy into the repo with notice, patch), **ideas-only** (read, copy nothing), **write** (our own code), **excluded**.

| Need | Choice | License | Decision |
|---|---|---|---|
| Tensors, autodiff, layers, optimizers | burn 0.22.1 `std,flex,autodiff,optim` (dd-train); `std,flex` only (dd-app) | MIT/Apache-2.0 | adopt (pin exact version) |
| Multi-threaded burn CPU | burn features `rayon` (+`simd`) in dd-train | MIT/Apache-2.0 | adopt |
| RL interfaces / env runner | burn-rl 0.22.1, burn-train `rl` (no default features) | MIT/Apache-2.0 | adopt optionally; evaluate in the ML PoC, drop if it fights PPO |
| Masked PPO, GAE, BC/DAgger | thrust-rl / rl4burn / ember-rl as references | MIT/Apache, MIT | write (port small pieces with notice if useful) |
| Fast fused MLP (P1b fallback) | matrixmultiply 0.3.11 | MIT/Apache-2.0 | adopt as kernel if P1b is needed; network code written |
| Data parallelism | rayon 1.12.0 | MIT/Apache-2.0 | adopt |
| Deterministic RNG | rand 0.10 + rand_pcg 0.10 | MIT/Apache-2.0 | adopt |
| Weights format | burn-store (burnpack) | MIT/Apache-2.0 | adopt (via burn) |
| Win32/WinRT APIs | windows (version aligned with windows-capture, currently 0.62.x, to avoid two copies) | MIT/Apache-2.0 | adopt |
| Screen capture | windows-capture 2.0.1 | MIT | adopt |
| Input injection | SendInput through `windows`; enigo 0.6.1 as a candidate | MIT | write (about 150 lines: held-input tracking, `dwExtraInfo` tag, scancodes); enigo only if it saves real work |
| Hotkeys, low-level hooks | `RegisterHotKey`, `SetWindowsHookExW` through `windows` | - | write |
| Overlay window | Win32 layered window through `windows` | - | write (about 300-500 lines) |
| Overlay drawing | tiny-skia 0.12.0 + fontdue 0.9.5 (or Direct2D/DirectWrite) | BSD-3 / MIT-Apache-Zlib | adopt |
| Companion/settings window | egui/eframe 0.38.0 | MIT/Apache-2.0 | adopt candidate (decide in E5) |
| Tray icon | tray-icon 0.28.0 | MIT/Apache-2.0 | adopt candidate |
| Images, template matching | image 0.25.10 (png), imageproc 0.27.0 | MIT/Apache, MIT | adopt |
| OCR (digits only, last resort) | `Windows.Media.Ocr` via `windows` | OS | adopt if needed; ocrs as option |
| Save decoding (DSON) | ddsavelib 0.1.1 | MIT OR Apache-2.0 | **vendor** into dd-save, remove 2 feature gates, add the 3 unknown fields, keep notice |
| Save test fixtures | robojumper repo `src/test/resources` (75 files) | MIT | vendor as test data with notice |
| Save-folder watching | notify 9.0.0 | CC0-1.0 | adopt |
| Steam/install/save paths | steamlocate 2.1.1 as reference | MIT | write (shipped exe must not compile `psm` assembly) |
| Game data parser (`.darkest`, JSON) | serde_json for JSON | MIT/Apache | write the `.darkest` reader |
| Config | toml 1.2.3 + serde | MIT/Apache | adopt |
| App data folders | directories 6.0.0 | MIT/Apache | adopt |
| i18n | fluent-bundle 0.16.0 | Apache/MIT | adopt |
| CLI (dev tools, trainer) | clap 4.6.10 | MIT/Apache | adopt |
| Logging, errors | tracing + tracing-subscriber, thiserror, anyhow | MIT / MIT-Apache | adopt |
| Optional local LLM call | std::net HTTP/1.1 to localhost | - | write (tiny; no TLS by design) |
| Combat calculator, rollout advisor | jjong0/dd-overlay | none | ideas-only |
| Rules simulator | BigOrange-001/DD-Steward, darkest-dungeon-rl-sim | none | ideas-only |
| Excluded | burn `cpu`, tch, ort, opencv, egui_overlay, LibTorch/ONNX Runtime | - | excluded (ADR 1.1) |

**Minimum custom code** (what nobody else provides):
1. `.darkest` game-data reader into flat ID-indexed tables (dd-data).
2. DSON integration: vendored decoder + patches, save copy/torn-copy retry, backups (dd-save).
3. Steam/install/save path detection (registry + VDF subset).
4. **Combat simulator** (largest item) with validation tests (dd-sim).
5. Legal-action mask, action encoding, feature extractor with consequence features (dd-core).
6. Masked PPO + GAE + behavior cloning/DAgger on burn (dd-train); optional hand-written fused MLP.
7. Rule Brain and later model Brain wiring (dd-brain).
8. Win32 overlay HUD window, hotkeys, low-level hooks, SendInput actuator with ConfirmGate and emergency stop (dd-app).
9. Screen recognition: layout calibration, templates, small classifiers (dd-app, later its own crate).
10. i18n catalog wiring and the English `.ftl` file.

## 6. Risks after verification

1. **Windows build not run here** (proxy blocks the Windows std). Mitigation: CI matrix includes `windows-latest`; the first Windows-specific PR also builds on the user's PC. Evidence so far: dependency graphs resolve, no C in the graph except steamlocate (dropped), docs.rs builds windows-capture for MSVC.
2. **burn churn**: 0.23.0-pre.3 already published; 0.22 changed the model API (no backend type parameter). Pin exact versions in `Cargo.lock`; upgrade deliberately; weights may need re-export.
3. **Own PPO correctness**: no mature Rust PPO for burn 0.22. Mitigation: port the 37-implementation-details checklist; test on a toy env with a known solution; compare against the hand-written MLP path for gradient sanity.
4. **Compile time**: clean release builds with burn take several minutes (observed in compile checks, not a benchmark); incremental builds are fast. Keep burn out of crates that do not need it; use the `[profile.dev.package."*"] opt-level = 2` setting and CI caching.
5. **Duplicate `windows` crate versions** (0.61 via enigo, 0.62 via windows-capture/xcap, 0.101 latest) cost compile time, not correctness. Align our version with windows-capture; avoid enigo unless needed.
6. **Training speed vs PyTorch is unverified** (no published burn-vs-PyTorch CPU numbers). The ML PoC on the user's desktop measures B3/B4; P1b is the fallback if burn is too slow.

## 7. Verdict

**Rust, all-in.** It is the only candidate that is at once native-fast for the simulator (published Python-vs-native sim gaps are 10-100x+), has a maintained pure-Rust training stack (burn 0.22, flex backend; speed vs PyTorch unverified and checked in the ML PoC), is native and pure on Windows for capture/input/overlay (dependency graphs checked), and a single small exe for other users. Python's real lead is ready-made RL code; given our small models and CPU-bound simulator, that lead is worth days of PPO implementation, not a second language. Fallbacks unchanged in order: P1b (hand-written MLP/PPO on matrixmultiply), then P2/P3 as user choices.

## 8. Corrections to ADR 0001 found by this verification
- `burn-rl` is the official Burn crate at 0.22.1 (not an unknown publisher at 0.21); it has interfaces only, no PPO.
- `ddsavelib` 0.1.1 carries `MIT OR Apache-2.0` in crate metadata; it needs only two attribute lines removed to build on stable; decision moves from "reference only" to "vendor and patch".
- `steamlocate` brings assembly (`psm`) on Windows through `pest`; decision moves from "use it or write it" to "write it".
- `burn` backends: `ndarray` is deprecated; `flex` is the pure-Rust CPU backend; `cpu` pulls LLVM/cmake/aws-lc (confirmed from the dependency graph, not only the README).
- `enigo` supports `dwExtraInfo` tagging and scancodes (it was unclear before).
- `windows` is at 0.101.0; `windows-capture` still pins 0.62.

## 9. Follow-up checks
- First green run of the `windows-latest` CI job (needs push permission) or a build on the user's PC.
- ML PoC in the repo (`dd-train`): masked PPO on a toy env until it converges; B3/B4 and `flex` inference latency (B7) measured on the user's desktop (first own numbers; until then only published figures).
- dd-save: vendor ddsavelib, fix the 3 unknown fields, run all 75 fixtures plus the user's 15 town-save files.

## 10. Sources (2026-12-09)
- crates.io API `https://crates.io/api/v1/crates/<name>` for every crate named above; crate sources from the cargo registry (burn, burn-rl, burn-train, burn-optim, pest, pest_stack_guard, enigo, windows, windows-capture, ddsavelib).
- docs.rs builds page for windows-capture 2.0.1.
- github.com/robojumper/DarkestDungeonSaveEditor (cloned read-only to /tmp for fixtures and LICENSE), github.com/BigOrange-001/DD-Steward (page).
- PyPI JSON API for torch, stable-baselines3, sb3-contrib, gymnasium, sample-factory, pufferlib, mss, dxcam, pywin32, PySide6(-Essentials), numpy, pyinstaller, nuitka, onnxruntime, opencv-python-headless.
- nuget.org pages for TorchSharp-cpu 0.107.0 and libtorch-cpu-win-x64 2.10.0.
- Published performance sources: see the table in section 2 (burn-flex README; mini-spire; darkest-dungeon-rl-sim; sts_lightspeed; PufferLib 2.0).
