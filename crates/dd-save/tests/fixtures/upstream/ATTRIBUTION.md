# Upstream test saves

These files are the test saves of https://github.com/robojumper/DarkestDungeonSaveEditor
(`src/test/resources/`, commit `b5223a48e33bc3e6774d7f9ae4a53f38511b1b00`, fetched 2026-12-10),
copied unchanged: 81 files in 14 sets (75 `persist.*.json`, 6 other save files such as
`novelty_tracker.json`). Copyright (c) 2018 robojumper and the contributors of those saves, published
by upstream under the MIT License (see `crates/ddsavelib/LICENSE-MIT`).

They are community saves written by game builds 21142 to 28385 (a few small files carry no build). They are **not** the
project owner's saves: no real campaign of the project owner is, or may ever be, committed here
(CLAUDE.md rule 1). The folder is marked `-text` in `.gitattributes` so line-ending conversion never
touches the binary files.

Used by `tests/upstream_roundtrip.rs` (upstream's own decode/encode round-trip test), `tests/fixtures_decode.rs`
and `tests/views_fixtures.rs`.
