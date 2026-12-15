# Out-of-combat data formats (what `dd-data` reads, schema only)

Date: 2026-12-13. Docs only about formats: no game file or game text is in this repo, and no game file was available for this work. Everything below is **[unverified]** unless it says otherwise; the loader was written to need no per-field assumption, so a wrong guess here costs a wrong label, not a wrong value.

## What is known

- [confirmed-install, from `darkest-format.md` and `trinket-format.md`] The install has top-level directories `campaign`, `curios`, `dungeons`, `inventory`, `loot`, `upgrades` (the main loader skips them). Dungeon files are `dungeons/<dungeon>/<dungeon>.<level>.mash.darkest`. Curio outcomes appear as the effect key `curio_result_type` on about 1,270 effects. JSON files in the install use `{"<key>": [ {record}, ... ]}` (buffs, quirks, trinkets).
- [wiki, `rules-coverage.md`] The curio, trap, obstacle, quest and town rules exist; their numbers are not in this repo.
- [unverified] File names, key names and value meanings of every file in these six directories. The format of curios, traps and obstacles (which directory holds them, JSON or `.darkest`) was not measured.

## What the loader does (`dd_data::outofcombat::load_out_of_combat`)

- Walks `curios`, `dungeons`, `campaign`, `loot`, `upgrades`, `inventory` at the install root, then the same names under `dlc/<name>/`. Case-insensitive directory names; symlinks are skipped; read-only.
- Domain = the directory. A file whose name contains `trap` or `obstacle` is domain `traps` wherever it sits. The supplies of the inventory domain are whatever its files hold; no schema is assumed.
- `*.json`: top-level object keys with an array value become tables; objects in them become records with every key kept verbatim; other top-level values go to `scalars`. A top-level array becomes one table with key `""`.
- `*.darkest`: `header: .key value ...` records, grouped into one table per header; values kept as raw token text (no number or percent interpretation).
- Record id: first string among `id`, `name`, `code` (first token for `.darkest`); the key used is stored in `id_key`. No such key means the record is **unresolved**: kept with index and fields, never named. A JSON array element that is not an object is kept as `fields["value"]` with `problem` set.
- **Unreadable** files (other extension, binary, bad JSON, I/O error, over 64 MiB) are listed in `OutOfCombat::unreadable` with the reason, and counted per domain by `counts()`. Parse issues go to the same `LoadReport` type the main loader uses.
- Modes (`modes/<mode>`) are read by the existing `dd_data::modes` module, not here.

## Not done

- No typed curio/trap/quest/town structs: they need a measured schema first. Next step: a read-only schema scan on the user's install (format and counts only, like `trinket-format.md`), then typed readers on top of these tables.
- Not wired into `load_dir` or `dd-data-check`, and no consumer (dd-sim, dd-brain) uses it.

## Update 2026-12-15 (`feature/live-readers`)
- `.csv` files are now read generically (header row, delimiter `,` `;` or tab, quotes), as one table `rows`: the install holds 16 `.csv` files whose directory was never recorded [guess that they are data tables]. Other extensions stay unreadable.
- Typed, tolerant tables on top: `dd_data::econ::EconTables` (curios, hazards, loot, upgrades, quest rules, provisions, dungeon files classified by file name). Key names are alias guesses; `dd-data-check --econ` prints a key-name census to settle them. Details and the confirmed-vs-guess split: `install-data-economy-schema.md`.
