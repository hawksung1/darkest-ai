# `.darkest` and JSON data formats as implemented in `dd-data`

Date: 2026-12-10. Purpose: record what the `dd-data` parser assumes about the DD1 data files and where each assumption comes from, so the first run on the real install (`dd-data-check`) can confirm or correct it.
Tags: **[confirmed-install]** seen in the user's install survey (`game-install-inventory.md`); **[partial]** read in third-party repos or notes, not in the game files by us; **[guess]** our reading, to be checked.

## Sources and limits
- The install survey (`docs/research/game-install-inventory.md`) is the only first-hand view of the real files. It shows record names, key names and counts, not full files.
- Third-party repos read for format facts only, never copied (cloned earlier under `/tmp/ext`, outside this repo; code was read, not run): bluefireF5ran/darkest-dungeon-rl-sim (no license; its parser notes, loaders and changelog describe the real files in detail, including quirks found over about 240 real files), metabrain/darkest-dungeon-toolbox (GPL-3.0; its tests contain a full-shape hero file layout), jjong0/dd-overlay (no license; Rust record reader and brain loader). Text and code are paraphrased here; nothing was pasted.
- The official modding guide (Steam guide 819597757) and the data-mining guide (1095670238) could not be fetched in this session (permission prompts for those hosts went unanswered), and the wiki page for modder tools only links to them. So the **official guide was not re-read**; items below that rest on third parties are tagged [partial].
- No real game file was available. The parser, fixtures (`crates/dd-data/tests/fixtures`, invented ids and numbers) and tests are therefore validated only against our reading of these sources.

## Text format (`*.darkest`)
- One record per line: `record_name: .key value value .key value`. A few files put the header alone on a line and one `.key value` per following line; both lex the same way. [partial, rl-sim; install survey confirms the one-line layout for hero/monster/effects files]
- Values: double-quoted strings (several in a row form a list, for example `.effect "A" "B"`), or bare tokens: integers, decimals, `12.5%`, digit lists (`4321`), words, `True`/`true`/`False`. A key may have no value at all (`.target` for self-only skills; `.shuffletarget`). [partial]
- Real files contain typos the reader must survive: no space before the next key (`false.required_performer_hp_range`, `"Name".target`), two spaces, capitalised booleans. [partial, rl-sim changelog]
- A decimal such as `72.5%` is one token; a dot followed by a letter starts a new key. [partial]
- Not in any source: comments. The lexer tolerates `//` and `#` at line start because mod tools use them; the game's own files are not known to have any. [guess]
- Encoding: CRLF and an optional UTF-8 BOM are handled; UTF-16 with BOM and invalid UTF-8 are decoded with a warning; NUL bytes mean "binary, skipped" (the Arena PvP libraries are reported as encrypted/binary by rl-sim). [partial]

## Record kinds and fields modelled
- Hero `heroes/<class>/<class>.info.darkest` (also under `dlc/**`): `resistances` (stun, poison, bleed, disease, move, debuff, death_blow, trap), `weapon`/`armour` rows (5 upgrade levels each in vanilla; `.upgradeRequirementCode`), `combat_skill` (id, level 0-4, type, atk, dmg, crit, launch, target, is_crit_valid, effect, move, heal, per_battle_limit, per_turn_limit, is_stall_invalidating, generation_guaranteed, self_target_valid, is_continue_turn, ignore_stealth/guard/protection, valid_modes plus `.<mode>_effects`), `combat_move_skill`, `riposte_skill`, `tag`, `deaths_door`, `controlled`, `id_index`, `skill_selection`, `generation`, `mode`, `incompatible_party_member`, `extra_battle_loot`, `extra_curio_loot`, `extra_stack_limit`. Inventory section 4.1 [confirmed-install] covers resistances, weapon, armour, combat_skill, combat_move_skill, tag, deaths_door, controlled, skill_selection, generation; the rest is [partial].
- A hero `crit` record is mentioned by the install survey, but its fields are unknown, so it (and any other unmodelled record) is kept verbatim in `other_records` and counted.
- Monster `monsters/<family>/<variant>/<variant>.info.darkest`: `display .size`, `enemy_type .id`, `stats` (hp, def, prot, spd, stun/poison/bleed/debuff/move resist), `skill` (or `combat_skill`) with `.dmg lo hi` or a percent, `monster_brain .id`, `loot .code .count`, `initiative .number_of_turns_per_round`, `death_class .monster_class_id`, `life_link .base_class`, `battle_modifier` flags, `wave_spawning .prefers_front`. [confirmed-install for record names; fields partial]
- Effects `effects/*.effects.darkest`: `effect: .name .target .chance .on_hit .on_miss .duration .buff_ids ...` plus roughly 70 further keys (dotBleed, dotPoison, dotBurn, stun, push, pull, riposte, summon_*, ...) listed in `effects::KNOWN_EFFECT_KEYS`; they are kept in `Effect::params` with typed lookups. [partial: list from rl-sim's loader notes]
- JSON: `shared/buffs/*.buffs.json` (`buffs`), `shared/quirk/quirk_library.json` (`quirks`), `shared/trait/trait_library.json` (`traits`), `raid/ai/*.monster_brains.json` (`monster_brains` with `skill_cooldowns`, `skill_selection_desires`, `target_selection_desires`, `bonus_initiative_desires`, each desire `{type, data}`), `shared/rules.json` (flat constants plus crit tables, `darkness.range_table`, `meals_table`). [confirmed-install for file names and the brain desire type counts; key names partial]

## Semantics the simulator must still verify
- `launch` is the set of the performer's own ranks the skill can be used from; `target` lists target ranks. Rank 1 is the front. [confirmed-install: described; direction not confirmed by a defining document]
- `target` prefixes: `@` = the performer's own side, `~` = area over the listed ranks, `?` appears on a few skills (Arbalest blindfire, Musketeer sidearm per rl-sim) and is **not interpreted**; the parser stores the three flags separately (`TargetSpec`). An empty target means self/none. [partial]
- `.move a b`: the order (backward, forward) comes from one source. [partial, unverified]
- A valueless boolean key means "set". [partial]
- Percent values keep the written number (`72.5%` -> 72.5 points; `fraction()` divides by 100). Hero `.dmg` is a percentage modifier of the weapon; monster `.dmg` is an integer range or a percent. [partial]
- Duplicate class ids across base game and DLC/Arena copies: the first (base game, then sorted DLC paths) wins and a warning is recorded. rl-sim also uses "base wins". [partial]

## How to validate on the real install
Run `cargo run -p dd-data --bin dd-data-check -- "F:\steam\steamapps\common\DarkestDungeon"` (read-only), then the same with `--probe` (see below). Expect: zero error-level issues; counts near the survey (about 15 base heroes plus DLC classes, 254 monster info files, 165 base brains); unknown-field and unknown-record lists showing what to add; zero or few unresolved references. Paste the output back to the head; each unknown key or error is a parser fix, not a data problem.

## `dd-data-check --probe`: one verdict per guess
`--probe` (module `dd_data::probe`, read-only) re-lexes the hero, monster and effect files and checks each guess above against the data. `PASS` means the files fit the guess and nothing contradicts it (consistency, not proof); `UNKNOWN` means the files cannot settle it, contradict it, or have nothing to check. It prints the parsed values (with game ids, for tooltip comparison) and a redacted paste-back summary (counts, shapes, schema key names; no names, ids or paths beyond the install folder name).

| Check id | Guess | PASS when | Why it can stay UNKNOWN |
|---|---|---|---|
| `target-unquoted` | `.target` / `.launch` are bare tokens | at least one rank value and none quoted | a quoted value is a parse error today |
| `target-at` | `@` = own side | at least one heal with `@`, no heal without it, no attack with it | utility skills are not classified |
| `target-tilde` | `~` = area over two or more ranks | `~` used, never with fewer than 2 ranks | which ranks it hits needs a tooltip |
| `target-question` | `?` is a special mode, not interpreted | never | no data criterion |
| `move-order` | `.move a b` = (backward, forward) | never | direction needs a tooltip |
| `valueless-true` | a key without a value is true | some key is written both valueless and `true`, and none valueless and `false` | many files only use valueless keys that never appear as booleans |
| `crit-record-skill` | no hero `crit` record matters | no crit-like unmodelled record | fields are printed when present |
| `crit-record-rules` | `monster_crit` / `player_crit` have our four keys | all four parsed, no extra keys | |
| `crit-multiplier-table` | the first table entry is the multiplier | each table has exactly one entry | with more entries a real crit must be compared |
| `effect-keys` | `KNOWN_EFFECT_KEYS` covers the install | no effect key outside the list | |
| `json-rule-keys` | the `rules.json` keys dd-sim reads exist | none missing (`probe::SIM_RULE_KEYS`, mirror of dd-sim) | add a key there when dd-sim reads a new one |
| `json-schema` | buff/quirk/trait/brain/rules key names | no unknown JSON key, no shape/type problem | |
| `json-buff-stats` | buff stat names match the sim's table | never | the table lives in dd-sim |
| `json-brain-desires` | all desire types known | no unknown desire | |
| `percent-scale` | `.prot` in [0, 1]; `.def` as percent points | ranges fit | |

Open item: `SIM_RULE_KEYS` duplicates the key names in `dd-sim/src/rules.rs`; a test in dd-sim could assert the two lists agree.
