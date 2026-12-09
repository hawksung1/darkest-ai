# Independent QA review of ADR 0001 and related docs (commit 14466bd)

- Reviewer: independent QA (did not write the material under review)
- Date: 2026-12-09
- Scope: `docs/adr/0001-language-and-architecture.md`, `docs/design.md`, `docs/roadmap.md`, `README.md` at 14466bd. The later commit d1cbb88 (research docs) was not in scope; one observation about it is noted in L7.
- Method: read all four files; checked the factual claims with my own web search (docs.rs, lib.rs, ecosyste.ms, Microsoft Learn), then compared the docs with each other and with the user decisions. Web content is summarized, not quoted. Nothing was run or downloaded. Some pages were served as stored copies (2026-10 to 2026-12).
- Confidence labels: **high** = read directly on a primary page; **medium** = secondary page or indirect; **low** = my own judgment.

## Verdict

**Agree with changes.** Rust is the best fit for "one language, lightest, Windows-native, simulator speed, single exe". The changes below are needed mainly in safety phasing, the fallback for the top risk, and two places where the ADR breaks its own "no large native runtime" rule (burn `cpu` backend, `egui_overlay`).

## 1. Claim check

| # | ADR claim | Result | Evidence (summary) | Conf. |
|---|---|---|---|---|
| C1 | burn 0.22.1, released 2026-10-20, MIT/Apache-2.0 | confirmed | docs.rs burn 0.22.1 lists that date and dual license | high |
| C2 | burn has autodiff + training support | confirmed (the `Learner` name is partly confirmed) | `autodiff` feature flag and optional `burn-train` dependency are listed; I did not see `Learner` named on that page | high / medium |
| C3 | CPU backend `flex` is pure Rust with no native dependencies | confirmed | docs.rs describes `flex` as a pure-Rust eager backend with no native deps (also Wasm/no_std) | high |
| C4 | `cpu` backend = CubeCL, LLVM JIT; whether LLVM must be installed is [unverified] | confirmed, and the open question is now answered | cubecl-cpu README: LLVM/MLIR is **vendored** (bundled at build), no system LLVM needed; Windows support not stated | high (bundling), low (Windows) |
| C5 | LibTorch backend deprecated in 0.22 | confirmed | docs.rs says it is deprecated as of 0.22.0, to be removed later | high |
| C6 | burn "in active development, breaking changes expected" | confirmed | same page | high |
| C7 | windows-capture 2.0.1, MIT, WGC + DXGI duplication | confirmed | 2.0.1 dated 2026-08-08, MIT, WGC + DXGI; active (528 stars, releases 2023-2026) | high |
| C8 | enigo 0.6.1, MIT, uses `windows` crate | partly confirmed | 0.6.1 dated 2025-08-28, depends on `windows ^0.61`; MIT shown on lib.rs only for an older version; the docs.rs page for 0.6.1 did not show a license; the `KeyboardAndMouse` feature detail not verified. No release for about 15 months | medium |
| C9 | global-hotkey 0.11 (needs Win32 message loop) | unconfirmed (not checked in this review) | - | - |
| C10 | egui_overlay 0.9.0, MIT, transparent + click-through, Windows, last release 2024-11 | confirmed, with an omission | 0.9.0 dated 2024-11-03, MIT, Windows/Linux/macOS, passthrough. **Omitted:** it is built on GLFW (`glfw-sys-passthrough`, about 20K lines of bundled C, last release 2023-01) and OpenGL; about 55 downloads/month | high |
| C11 | thrust-rl 0.4.0 (2026-07), PPO/A2C/DQN/SAC, Burn-based, pure-Rust CPU default | confirmed, and the open question is now answered | 0.4.0 dated 2026-07-10 (first listed 0.2.0 on 2026-06-30), MIT/Apache. Depends on **burn ^0.21** with the **NdArray** backend, not 0.22/`flex`. Multi-agent parts are labelled experimental | high |
| C12 | ember-rl 0.3.4 (2026-03), PPO/DQN discrete, AI-assisted | confirmed | 0.1.0 on 2026-03-22, 0.3.4 on 2026-03-25; DQN/PPO discrete, SAC planned; states it was developed with AI coding tools; depends on **burn ^0.20.1** | high |
| C13 | rl4burn 0.1.1 (PPO/DQN/masked PPO etc.), license not shown | confirmed as stated | docs.rs shows 0.1.1, a long module list including masked PPO, CartPole only; no date, license or burn version shown | medium |
| C14 | "All RL crates are early, < 1 year old" | confirmed (rl4burn's date unconfirmed) | see C11-C13 | high |
| C15 | ddsavelib: nightly-only, last release 0.1.1 in 2020-07, no license in crate metadata, upstream MIT | confirmed | docs.rs: "a nightly-rust library", 0.1.1 dated 2020-07-20, no license on the page; upstream DarkestDungeonSaveEditor is MIT (ecosyste.ms), last push 2023-01 | high |
| C16 | WGC minimum Windows version [unverified] | can be closed | Microsoft Learn: `CreateForWindow` (per-window capture) needs Windows 10 1903 (build 18362). Turning off the capture border (`IsBorderRequired`) needs build 20348+, user consent and a manifest capability | high |
| C17 | (not in ADR) a `burn-rl` crate exists | new finding | burn-rl 0.21.0 on docs.rs (modules: environment, policy, transition_buffer). It may come from the Burn project, but the page does not say who publishes it | medium |

## 2. Findings ranked by severity

### High

**H1. Irreversible-action confirmation is planned too late for the auto-play phases that need it.** (conf. high, read from docs)
design.md section 7 and README section 7 say irreversible actions ask the user to confirm by default. But in the roadmap the "irreversible action confirmation flow" appears only in Phase 5. Phase 3 (combat auto-play) and Phase 4 (dungeon auto-play: boss rooms, retreat or abandoning an expedition, risky curios) run before it. DD1 has permadeath and autosave. Also, nothing says that auto-play development tests must use a spare or new save slot. The Phase 3 test ("10 combats with no human input") could kill heroes in the user's real campaign.
Proposal: (a) move a generic `ConfirmGate` (deny-list of action kinds → require a confirm key) into the Phase 3 safety block, and add to the list in each later phase; (b) Phase 3/4/5 completion tests run on a dedicated test profile; (c) README section 2: "try auto-play on a spare save slot first".

### Medium

**M1. The fallback for the top risk is weak, and the obvious single-language fallback is missing.** (conf. medium)
ADR 2.4 lists P2 (Python for training only), which breaks U9, a decision the user marked as not to be reversed, and P3 (rules + search, no learning). It leaves out: **P1b, a small MLP and PPO hand-written in Rust with no burn** (manual backprop for 2-3 dense layers, Adam, masked softmax). At the scale the ADR itself targets (structured feature vectors, small MLP, CPU), this is a few hundred lines. It removes the burn-churn risk and keeps U9. Also, if Rust training fails, the small CNN for screen recognition fails too, and no fallback is given (template matching / colour and layout rules would fit). design.md section 4 then names P3 as "the" fallback, while the ADR and roadmap say the user picks.
Proposal: add P1b as the first fallback, a vision fallback line, and the same wording in all three docs.

**M2. The ADR breaks its own rule against large native runtimes in two places.** (conf. high)
- Training "uses whichever CPU backend is faster in the PoC", which includes `cpu`. That backend vendors LLVM/MLIR (C4), which is a large C++ runtime, the same kind of thing the ADR's R0 interpretation excludes (LibTorch, ONNX Runtime). It is not shipped (dd-train only), but the interpretation should say so explicitly, or limit it to `flex`.
- `egui_overlay` is listed as the first overlay option and marked as an easy Rust path, but it builds GLFW C sources and uses OpenGL (C10), has very few users and no release since 2024-11.
Proposal: primary overlay = Win32 layered, topmost, `WS_EX_TRANSPARENT` window through the `windows` crate (pure Rust bindings); egui_overlay only as a prototype. State in the R0 interpretation whether build-time vendored C/C++ (GLFW, LLVM) is allowed.

**M3. The Rust RL crates cannot be used next to a pinned burn 0.22.** (conf. high)
thrust-rl needs burn 0.21 + NdArray, and ember-rl needs burn 0.20 (C11, C12). They can only be read, not linked, without a second burn version. This supports the ADR's "implement PPO ourselves" default. The open question in ADR 2.3 is answered and should be recorded. `burn-rl` (C17) was missed and should be evaluated in the PoC.

**M4. Optional LLM mode with a user API key means the tool handles credentials.** (conf. high, from the docs)
ADR 4.5 option (a) stores or uses a user API key. The review brief asks for no credential handling, and the user does not want API cost. "Do not keep the key in the repo/logs" is not enough: the config path is not defined (README section 5 puts config in `%APPDATA%` as plaintext TOML).
Proposal: drop the API-key mode and allow only a user-run local LLM endpoint on `localhost`. If it is kept, read the key only from an environment variable or Windows Credential Manager, never write it to config, logs or backups, and use a pure-Rust TLS stack (rustls) so U9 holds.

**M5. Emergency stop and user-intervention detection are not specified enough to be reliable.** (conf. medium, Windows knowledge)
- "Stop within one input": a click is several SendInput events (move, down, up). Stopping between down and up can leave a mouse button or key held. The stop path must send release events for anything held.
- "Pause when the user moves the mouse": the tool's own SendInput also counts as input (for example in `GetLastInputInfo`). Detection needs low-level hooks that check the injected flag (`LLMHF_INJECTED` / `LLKHF_INJECTED`), or the stop either fires on its own input or never fires.
- The safety tests should check both of these (roadmap Phase 3).

**M6. Docs language does not match U10.** (conf. high)
Commit 2c049ea (the step before) made English the working language for all docs, but the ADR is mostly Korean, and design.md and roadmap.md are mixed Korean/English. Proposal: translate the ADR, design.md and roadmap.md to English (the head's replies to the user can stay Korean).

### Low

- **L1. Overclaim.** ADR 3.1 says Rust is the only light candidate that can also do training. C++ can too, and at small-MLP scale hand-written training is possible in C#, Go or Zig. The conclusion still holds on other grounds (no GC/runtime, `windows` crate, simulator speed, compiler checks, single static exe), and the text should say that. Zig/Odin/Nim were not considered. They are fine to reject (thin Windows-capture, input and ML ecosystems, small community), but the ADR should say so in one line.
- **L2. Fullscreen and capture.** The README can now say Windows 10 1903+ (C16). On Windows 10 a yellow capture border will show and cannot be turned off without consent and a manifest capability. Note this in README and E5.
- **L3. UIPI advice.** README troubleshooting suggests "or both as admin". Running the auto-clicker as admin widens its reach. Recommend "run both normally" only.
- **L4. Hotkeys.** Many laptops have no Pause/Break key. Ctrl+Alt+End is taken by Remote Desktop. `RegisterHotKey` on F9-F11 takes those keys from the game. Add a check to E6 that the keys work and are not used by DD1, plus a second stop key that laptops have.
- **L5. Steam Cloud.** The save folder (`userdata\...\262060\remote`) is synced by Steam Cloud. Restoring a backup (README troubleshooting) can be overwritten or cause a sync conflict. Tell users to close the game and handle the Steam Cloud prompt or turn Steam Cloud off for DD1 first. Copies made while the game is writing may be torn: check that the copy decodes, and retry.
- **L6. README tense.** README section 9 (Disclaimer) and the intro bullets are in present tense ("does not modify...") without a "planned" mark. Mark them as design commitments. All other sections are correctly marked planned, and nothing claims to work today.
- **L7. Out-of-scope drift (d1cbb88).** `docs/research/save-inspection.md` calls a Python DSON reader feasible and mentions the Java jar route. `.claude/skills/dd1-save-inspection` still uses the Java tool. Both conflict with U9. ADR follow-ups 2 and 9 cover the skill, so make sure they also cover this doc.
- **L8. Parser check is not independent.** The parser and the test reference both come from ddsavelib or the same spec. Comparing with values shown in game (ADR 4.6 item 3) is the real check. Say that it is the acceptance test.
- **L9. Clarity.** The design.md non-goal "no RL model in the first auto-play version" vs Track S starting after Phase 1: reword as "the first auto-play release uses the rule Brain".
- **L10. Build cost.** burn compiles slowly. Keep the shipped `dd-advisor` on burn with only `flex` (no `autodiff`/`train` features) and cache builds in CI.
- **L11. Anti-cheat/Steam.** DD1 is single-player. I did not find (and did not search deeply for) anti-cheat. Risk looks low [low confidence], so one README line ("single-player only; no online features affected") is enough.

## 3. Consistency check (summary)

| Topic | ADR | design.md | roadmap.md | README | User decision | Status |
|---|---|---|---|---|---|---|
| One language (Rust) | yes | U9 | yes | yes | one language | OK (L7 drift outside scope) |
| Local inference, LLM off by default | yes | U6 | Track L | yes | yes | OK; API-key mode → M4 |
| CPU-first training | yes | U7 | Track S | - | yes | OK |
| English + i18n from day one | 4.8 (English) but body Korean | U10, section 10 | Phase 1 item | yes | yes | M6 |
| Read-only toward game files | 4.6 | non-goals, section 7 | Phase 1 "0 writes" check | sections 5, 9 | yes | OK |
| Irreversible-action confirmation | - | section 7 default on | Phase 5 only | section 7 | safety | H1 |
| Fallback if Rust ML fails | user chooses P2/P3 | "P3" | user chooses | - | U9 not reversible | M1 |
| Install guide, all planned | - | U5 | Track D | marked planned | yes | OK (L6) |

## 4. Proposed changes (for the head to assign; not applied here)

1. Roadmap: move `ConfirmGate` + deny-list to Phase 3; add a "spare test profile" rule to the Phase 3-5 completion criteria; README section 2 line (H1).
2. ADR 2.4: add P1b (hand-written MLP/PPO in Rust, no burn) as the first fallback and a vision fallback (templates/rules); make design.md section 4 match (M1).
3. ADR section 1 R0 interpretation: decide on build-time vendored C/C++ (LLVM in `cpu`, GLFW); make the Win32 layered window the primary overlay (M2).
4. ADR 2.3: record the thrust-rl (burn 0.21) and ember-rl (burn 0.20) version skew; add burn-rl to the PoC check list (M3).
5. ADR 4.5 / design / roadmap Track L: drop the API-key mode, or limit it to env var / Credential Manager, never persisted, rustls only (M4).
6. design.md section 7 + roadmap Phase 3 tests: release held inputs on stop; detect user input with the injected-flag check (M5).
7. Translate the ADR, design.md and roadmap.md to English (M6).
8. README: Windows 10 1903+, capture border note, "run both normally", a stop key laptops have, Steam Cloud restore note, mark the disclaimer as design commitments (L2-L6).
9. ADR 3.1: reword the "only candidate" claim, add one line on Zig/Odin/Nim (L1).

## Sources consulted (2026-12)
docs.rs: burn 0.22.1, windows-capture (latest), enigo 0.6.1, thrust-rl 0.4.0, ember-rl 0.3.4, rl4burn 0.1.1, ddsavelib 0.1.1, burn-rl 0.21.0 (README, lib.rs), cubecl-cpu 0.11.0-pre.1 README. lib.rs: egui_overlay, glfw-sys-passthrough, enigo. ecosyste.ms: robojumper/DarkestDungeonSaveEditor. Microsoft Learn: `IGraphicsCaptureItemInterop::CreateForWindow`, `GraphicsCaptureSession.IsBorderRequired`.
