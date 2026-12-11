# Read-only memory reading of the running game (D-059)

Date: 2026-12-12. Language: English. Status: decided by the user (2026-12-12, "do as you see fit, allow all"), first tool built (`crates/dd-memscan`), first live run done: one hero's HP located, lag not yet measured (section 7).
Tags: [observed], [inferred], [design], [not verified].

## 1. Why
- Latency is the user's top complaint: advice must be on screen within 3 s of a click. Saves arrive ~2.6 s (median) after a hero action and 4-9 s after monster turns (`save-timing-experiment.md`); every save-based tool shares this lag [inferred for other tools from their docs: they read saves]. The screen reader (D-056) reads HP bars in milliseconds but missed the acting hero in 5 of 6 checks (`advice-mode-playtest.md` 4).
- Memory holds the battle state the game draws from, so a reader can see an HP change as soon as the game applies it [inferred; measured in section 7 once run].

## 2. Rules (in addition to CLAUDE.md)
- Read-only: `OpenProcess(PROCESS_VM_READ | PROCESS_QUERY_LIMITED_INFORMATION)`; only `VirtualQueryEx` and `ReadProcessMemory`. No writes of any kind, no injection, no remote threads, no debugger attach, no hooks, no protection changes. The handle's rights make writes impossible, not just unused, and the target is only DD1: the process is chosen by its full image path (`QueryFullProcessImageNameW`) being `<install>\_windows\win64\Darkest.exe` inside the Steam install found by detection; there is no option to name a process, and more than one match is refused (review 2026-12-12 B-2). The game's exit is checked every poll.
- Spare slot only: the tool takes the slot folder, refuses `profile_0` by path (`SaveFolder`), and refuses unless that slot's raid file was written after the game process started (the running game is the one using it). Metadata only for that check.
- Only our own CI-built binary runs on the PC, after its SHA-256 matches the value printed in the CI log of the same run. No other downloaded tools (Cheat Engine etc. are not used).
- Nothing read from memory is committed (addresses, dumps); local logs only (D-052).

## 3. Locator: no hardcoded offsets [design]
1. **Value scan** (`scan_f32`): snapshot the committed private read-write regions (the heap; capped, default 1 GiB) and list every aligned `f32` equal to each hero's HP from the last save (tolerance 0.001).
2. **Narrowing** (`narrow`): after the next save that changed a hero's HP, keep the candidates now holding the new value; repeat until one address per hero is left. Two or three HP changes are usually enough for a unique hit [not verified].
3. **Signature** (`Pattern::around`, `find_pattern`): store the bytes around a located value (value wildcarded) and find the structure again after a restart or update by pattern scan, then re-validate; if the pattern is not unique or not found, go back to step 1. Pointer chains from a module base are the next step once the unit struct layout is known (max HP, stress, rank and initiative next to HP) [not verified].
4. **Validation** (`validate`) on every reading: party size 1-4, at most 4 enemies, 0 <= hp <= max hp <= 1000, stress 0-400, and agreement with the last save and the screen's HP fill within tolerance. A failure marks the locator lost.
5. The game build is recorded with every locate (`build` from the save header); a change of build forces a re-locate.

## 3a. Resource limits (review 2026-12-12 M-1)
- No snapshot is kept: regions are read in 2 MiB chunks into one reused buffer, scanned, and only candidate addresses are kept; signatures are built from a fresh 36-byte read.
- The scan runs in `THREAD_MODE_BACKGROUND_BEGIN` (lower CPU, I/O and memory priority), sleeps 1 ms per chunk, stops at the cap (default 512 MiB, 16-4096, overflow-checked) or after 60 s.
- The save folder is polled every 200 ms (was 20 ms); located addresses are read (4 bytes) every 20 ms.
- Logs go to `logs\locate.jsonl` next to the exe by default; an `--out` inside the save tree or the game install is refused (M-5).
- To record in the next run: peak working set and scan time.

## 4. Source selection and fallback [design]
`pick_source`: memory while its readings validate, else the screen reader, else the saves. The HUD shows the active source and its measured latency (planned field next to the latency line; the advice records already carry `source` and named latencies). The save stays the ground truth: every save is compared with the last memory and screen readings and disagreements are logged.

## 5. Installation stays spire-advisor simple [design]
- Unzip and run; nothing installed into the game folder; game and save paths auto-detected (Steam registry + `libraryfolders.vdf`, `dd-save` detection). The memory reader is part of the same zip (`dd-memscan.exe` now, inside `dd-advisor.exe` later); no driver, no service, no admin rights (reading a same-user, non-elevated process needs none) [inferred from the access rights; verified at the first run].
- Supported builds: only the current Steam build is guaranteed (the locator re-scans on any build; the save fallback works on every build). Matrix to keep in the README: Steam current build (build id recorded) = supported; older/other stores = save fallback only.

## 6. Antivirus false positives [design]
- A program that opens another process with `PROCESS_VM_READ` and scans its memory resembles cheat tools and some malware heuristics; Windows Defender or other AV may flag or quarantine it, and SmartScreen warns on unsigned downloads.
- Mitigations: open-source code and reproducible CI builds; SHA-256 of every release file published in the CI log and the release notes; code signing of releases if a certificate becomes available (no certificate today); the reader is a separate exe that can be left out (screen + save still work); request only `PROCESS_VM_READ | PROCESS_QUERY_LIMITED_INFORMATION`; no injection or hooks (the patterns most AV rules target); submit false positives to the AV vendor; explain all of this in the README install section.
- DD1 is single-player and has no anti-cheat [inferred from the store page and the absence of anti-cheat files in the install]; reading it does not touch any online service.

## 7. State and measurements
- Built: `crates/dd-memscan` (scan/narrow/signature/validate tested on synthetic heaps; Win32 layer type-checked on Linux, compiled by CI windows) and `dd-memscan locate --save-dir <spare slot>`: snapshot + value scan of the party's HP, narrowing on each new save, `located` lines with the address and signature size, and `lag` lines (`memory_before_save_ms`: how much earlier memory showed the HP change than the save's mtime).
- **First live run (2026-12-12, build 8974c02, game build 28385, slot `profile_1`)** [observed]: 1 GiB cap: 564 regions in 2.9 s, scan 0.6 s; candidates per hero HP 6 / 809 / 868 / 423. After the first save with HP changes the crusader's HP (37.6) narrowed 6 -> 1: **one unique `f32` address**, 32 fixed signature bytes around it. The other heroes went to 0 candidates (their structures were outside the 1 GiB cap, or the party had been reordered; see below). Second run with a 4 GiB cap: 882 regions, 2.8 GB in 13.7 s, scan 1.5 s, candidates 19 / 140 / 264 / 252; the party ranks changed between two saves and the tool (then matching heroes by party position) compared the wrong heroes; one hero narrowed 252 -> 6. Fixed: heroes are matched by roster guid (not re-run).
- Third run (2026-12-12, PR #12 build ba476e0, targeted path): streamed scan 2 GiB in 11.7 s at background priority, candidates 153/21/213/461, one hero narrowed 213 -> 3 after one HP change; the fight ended before any hero was unique. Signature re-find by stored pattern (`--use-locator yes`, `find_pattern_streaming`) and the +-64-byte float dump around a located hp (to find max hp, stress, rank, turn fields) are built and type-checked, not yet exercised.
- Not measured yet: memory-vs-save lag (needs a located hero's HP to change again while the tool runs), CPU cost of polling the located addresses (expected negligible: 4-byte reads every 20 ms).
- Latency so far: save path ~2.6-4.4 s click-to-advice; screen path 5-20 ms capture + 3-36 ms advise per poll, click-to-next-hero-advice median ~3.7 s in practice (the next actor still mostly from the save); memory path: not measured.
- Snapshot cost: 2.8 GB read in 13.7 s at start-up is too slow and too large for a background tool; next versions should scan only heap regions whose size class held hits before, and re-find by signature instead of full scans.
- Next: run `dd-memscan locate` from the CI artifact (SHA-256 checked) during a fight on `profile_1`, record `scan`/`narrow`/`located`/`lag` lines in `advice-mode-playtest.md`, then extend the locator to max HP, stress, rank and turn order and feed `live::advise_live` as a third source.
