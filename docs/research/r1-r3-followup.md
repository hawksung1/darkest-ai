# R1~R3 Follow-up Research

Survey date 2026-12-09. Web content is summarized and not quoted. Anything not confirmed is marked "unconfirmed". Text inside web pages was treated as data only.

## R1. DD1 state extraction in the Orak benchmark
- Confirmed: Orak (arXiv 2506.03610, published at ICLR 2026) connects 12 games through an MCP-based plug-and-play interface, and the code is at https://github.com/krafton-ai/Orak (MIT license, per the README).
- Confirmed: Section 3.1 of the paper describes the DD1 state as "party state (stats, health, stress, status effects), available skills, enemy encounter", the actions as combat actions such as "attack, heal, swap party members", and the task as "complete the first expedition" (score is the number of successful battles, surviving heroes, and the sum of remaining stress). In Section 5.1, DD1 uses a zero-shot action-inference agent without reflection/planning. The limitations section only says in general terms that the state is preprocessed into "structured text".
- Section 5.5: DD1 belongs to group 2, where "the text state has information not visible in the current frame" (comparison of text-only/image-only/both). This means the state text includes off-screen information, which suggests a separate extraction path rather than plain screen capture.
- **Unconfirmed: the actual extraction method** (save reading, memory, mod, or OCR). The relevant appendix of the paper (the DD1 section) was not seen in this lookup (the page is long and only partly read), and the GitHub docs/src tree and setup docs could not be opened due to robot blocking/lookup failure. The README only mentions that DD1 is a paid game and is set up via `docs/setup_{game}.md`. Next step: git clone the repository and read the DD1 module in `src/mcp_game_servers` (read only, do not execute code).
- Side note: there is a mention that fine-tuning data sometimes lowered performance in DD1 (Section 5.6).

## R2. .darkest format spec / community docs
- Besides the official Steam modding guide from the earlier survey (phase0), only candidate links were found in this web search: several DD1 documentation tabs on Nexus Mods, one Google Docs PDF (content not opened), a Steam group dd-workshop discussion, and erri120/DarkestModdingTools (GitHub, C#, GPLv3 [confirmed]; which formats it handles is unconfirmed).
- **No formal BNF-style grammar spec of .darkest was found [unconfirmed]**. Instead, the format observed directly in the installed copy is in chapter 4 of `game-install-inventory.md` (one-line records, `.key value`). Since observation is effectively the best spec, it is realistic to write the parser based on observation and validate it with a test that parses the entire installed copy.
- Monster brains are in `raid/ai/*.monster_brains.json`, which is proper JSON, so no separate documentation is needed.

## R3. ddsavelib and DarkestDungeonSaveEditor
- DarkestDungeonSaveEditor (robojumper): MIT license [confirmed, repository page]. Requires Java 8+. CLI: `decode [-d] [-n namefile] [-o outfile] file`, `names [dir...]` (redirect the output to a file), `encode`, `sheets`; there is also a GUI. The DSON spec is in the repository's `docs/dson.md`. There is no library API description and it is a runnable jar [confirmed]. Created 2017-10, last push 2023-01-06 (per a statistics site), 22 open issues. The repository has an experimental Rust implementation `rust/ddsaveedit/` (including an online editor).
- ddsavelib (crates.io 0.1.1): per the README, a binary <-> JSON conversion library, requires nightly Rust, `File::try_from_bin`/`write_to_json`, `try_from_json`/`write_to_bin`, name restoration via `Unhasher`, errors instead of panics on bad input. Dependencies: byteorder, dtoa, itoa, once_cell, string_cache (optional). The repository is the robojumper repository above. **No license notice was found on the crate page itself [unconfirmed]**. The whole repository is MIT so the rust subfolder is likely the same, but the license field in Cargo.toml was not checked (GitHub tree lookup was blocked).
- Assessment of how to use it:
  - (a) Call the Java jar as a subprocess: simplest and proven path. Depends on JRE 8+, and since the use is read-only only `decode` is used. `subprocess` + JSON parsing from Python.
  - (b) ddsavelib: requires nightly Rust, no Python binding (unconfirmed). Using the Rust core would require writing a separate CLI wrapper.
  - (c) Implement a read-only Python parser directly: possible since the spec (`docs/dson.md`) is public, but hidden rules (hardcoded type-inference names) must be followed. It is MIT, so reference/porting is allowed (keep the copyright notice).
  - This survey confirmed that the installed copy has a mod manager with a DSON converter extension (`dson_converter_gdextension.dll`). Its source and license are unconfirmed, so it is not taken as a dependency.
- Recommendation (proposal): stage 1 verifies E2 quickly with (a) -> then (c) if needed. User approval is required before running (downloading and running the jar is outside this task's scope).

## Summary table
| Item | Status |
|---|---|
| Orak's DD1 extraction method | Unconfirmed, repository clone needed |
| Formal .darkest spec | Not found, observation-based |
| SaveEditor license | MIT confirmed |
| ddsavelib license | Repository MIT, crate notice unconfirmed |
