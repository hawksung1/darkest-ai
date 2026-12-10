# Provenance of the vendored ddsavelib

- Upstream: https://github.com/robojumper/DarkestDungeonSaveEditor, directory `rust/ddsaveedit/ddsavelib`.
- Upstream commit: `b5223a48e33bc3e6774d7f9ae4a53f38511b1b00` (merge of PR #67, `added_buffs`), fetched 2026-12-10.
- Author and copyright: robojumper, 2018. License: `MIT OR Apache-2.0` (upstream crate metadata); the upstream repository root `LICENSE` is the MIT text, copied here as `LICENSE-MIT`; `LICENSE-APACHE` is the Apache-2.0 text shipped by upstream in `wasm-ddsaveedit/`.
- Version string: `0.1.1` (same as the crates.io release of 2020-07-20, but the upstream source at this commit is newer: see below).

## Why the repository head and not the crates.io 0.1.1 tarball

`docs/research/language-verification.md` measured the crates.io 0.1.1 tarball: it needs two nightly-only gates removed (`#![feature(try_reserve)]`, `#![feature(or_patterns)]`) and then decodes 72 of 75 `persist.*.json` upstream fixtures. The three failures are `UnknownField`: `added_buffs`, `dead_hero_entries`, `valid_additional_mash_entry_indexes` (field types added to the decoder's table after 2020). Re-measured 2026-12-10 over all 81 upstream fixture files: 78 decode, the same 3 fail.

The upstream repository head already contains those fixes and has no `#![feature]` gates, so it builds on stable Rust unpatched. We vendored the head instead of patching the old tarball: **no stable-Rust patch was needed**, and all 81 upstream fixtures (75 `persist.*.json` plus 6 other save files) decode and round-trip (bin -> json -> bin) with upstream's own test, which is kept as `crates/dd-save/tests/upstream_roundtrip.rs`.

## Changes against upstream

Source under `src/` is byte-identical to upstream except for these dd-advisor changes (none changes behaviour on valid saves):
1. `src/file/tree.rs` (new file): `File::to_tree()` and the public `Tree`/`Node`/`Value` types, because upstream keeps the decoded data private and only exposes a JSON writer.
2. `src/file/mod.rs`: 3 lines adding `mod tree;` and its re-export. `src/lib.rs`: the `pub use` line for the new types.
3. Hardening in `src/file/bin.rs` `decode_fields_bin` (found by a mutation test that flipped bytes in real saves and aborted the process with an allocation failure): (a) the data block is read with `take(data_size).read_to_end` instead of pre-allocating the size the header claims (up to 4 GiB); (b) an object index outside the object table, or objects claiming more children than the file has fields, now return `FormatErr` instead of panicking or allocating gigabytes. Other index-out-of-range panics on damaged input remain possible in upstream paths; dd-save catches them (`catch_unwind`) and reports `DecodeError::DecoderPanic`.

Other differences: `Cargo.toml` (`publish = false`, a `[lints]` table that keeps this third-party crate out of the workspace lint level), `rustfmt.toml` (upstream's only setting was the nightly-only `imports_granularity`; dropped so stable `cargo fmt` stays warning-free), `README.md` copied as is (it still says "nightly-rust"; that is outdated), `tests/` and `fuzz/`/`benches` not vendored.

## Rules for this crate
- Only `dd-save` depends on it; no other crate may use its types directly.
- Do not edit upstream files. Add dd-advisor behaviour in `dd-save`; change this crate only for a missing read-only accessor or a robustness fix, and note every change here.
- Encoding functions (`write_to_bin`, `write_to_json`) exist upstream; dd-save never calls them outside tests (the crate is read-only by construction).
