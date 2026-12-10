# QA review: `dd-sim` v0, `dd-data`, `dd-save`, vendored `ddsavelib`

Date: 2026-12-10. Reviewer: independent qa-reviewer (did not write this code). Scope: `crates/dd-sim` (against `docs/design/dd-sim.md`), `crates/dd-data` (against `docs/research/darkest-format.md`), `crates/dd-save`, `crates/ddsavelib` (hardening patch, `PROVENANCE.md`), the related docs. Code state: commit `731e2c1`. The working tree also holds uncommitted `dd-brain`/`Cargo.toml`/`Cargo.lock` changes from another agent. They are outside this review, and the review reads `Cargo.lock` from `HEAD`.

Tags: **[src]** backed by a cited public source (paraphrased), **[code]** read in the code or shown by running it, **[guess]** reviewer judgement that still has to be checked.

## 0. What was run
- `cargo test --offline -p dd-sim -p dd-data -p dd-save -p ddsavelib`: all pass (dd-sim 15 unit + 14 integration tests, dd-data 43 + 20, dd-save 52 + 27, ddsavelib round trip). `cargo clippy ... -D warnings` on these four crates: clean.
- `cargo test --workspace` currently **fails** in `dd-brain` (2 tests: `rule::tests::takes_a_sure_kill_shot_over_chip_damage`, `model::tests::same_seed_same_weights_and_bytes_round_trip`), and `cargo fmt --all --check` flags `crates/dd-brain/src/model.rs`. Both come from uncommitted in-flight work, not from the reviewed crates. HANDOFF's line "checks pass locally" is true for `HEAD` only.
- Provenance check: fetched upstream `robojumper/DarkestDungeonSaveEditor` at `b5223a48e33bc3e6774d7f9ae4a53f38511b1b00` (data only, nothing executed) and ran `diff -r` against `crates/ddsavelib/src`. The only differences are the ones `PROVENANCE.md` lists (section 5).
- License check: crates.io API for `ddsavelib` (0.1.0 and 0.1.1 are `MIT OR Apache-2.0`); `cargo metadata` license fields for the committed lockfile. cargo-deny and cargo-audit were **not** run, because CLAUDE.md rule 5 forbids installing tools.

## 1. Mechanics check against public sources (dd-sim)

Sources read (paraphrased; wiki text is CC BY-NC-SA, and nothing is quoted):
- S1 darkestdungeon.wiki.gg "Death's Door" (DD1 section): https://darkestdungeon.wiki.gg/wiki/Death%27s_Door
- S2 darkestdungeon.wiki.gg "Virtue": https://darkestdungeon.wiki.gg/wiki/Virtue, and Fandom "Virtue": https://darkestdungeon.fandom.com/wiki/Virtue
- S3 darkestdungeon.wiki.gg "Damage over Time (Darkest Dungeon)": https://darkestdungeon.wiki.gg/wiki/Damage_over_Time_(Darkest_Dungeon)
- S4 darkestdungeon.wiki.gg "Riposte": https://darkestdungeon.wiki.gg/wiki/Riposte
- S5 darkestdungeon.wiki.gg "Glossary": https://darkestdungeon.wiki.gg/wiki/Glossary
- S6 Gamepressure attributes guide: https://www.gamepressure.com/darkestdungeon/attributes/z48426
- S7 Steam threads on crit damage: https://steamcommunity.com/app/262060/discussions/0/1696045708662553838 and https://steamcommunity.com/app/262060/discussions/0/1642043267247068242
- S8 Steam thread on initiative: https://steamcommunity.com/app/262060/discussions/0/611696927934676624
- S9 Reddit thread (mirror) on the hidden hit bonus: https://lr.us.psf.lt/r/darkestdungeon/comments/agy7zg/if_accuracy_caps_at_90_where_does_the_extra/ee9zxd3
- Not readable this session (permission prompts timed out): https://darkestdungeon.fandom.com/wiki/Stress, https://darkestdungeon.fandom.com/wiki/Death%27s_Door; https://darkestdungeon.wiki.gg/wiki/Combat_Mechanics returned a client error.

| Mechanic | Code | Source says | Verdict |
|---|---|---|---|
| Initiative roll | SPD + 1..=8 (`rules.rs:83`, `sim.rs:800`) | SPD + random 1-8 (S6); community also guesses d10 or 0-8 (S8) | OK, medium confidence |
| Initiative ties | heroes first, then lower rank, then slot (`sim.rs:806-819`), tagged [wiki] in design 4 | No source found; one community claim says ties are a coin flip (S8) | **Suspicious**: re-tag as [unverified], see m-1 |
| Hit chance | `clamp(acc - dodge + 0.05, 0.05, 1.0)` (`sim.rs:73`) | Hit = ACC - DODGE (S5); displayed chance capped at 95% while rolls of 96-100 always hit, so the real chance is displayed + 5 (S9, community, disputed for older versions) | Matches S9. The design doc calls the 100% ceiling [design]; cite S9 instead |
| Crit damage | max damage x 1.5 (`rules.rs:88-89`, `sim.rs:571-575`), data table overrides | 1.5 x max damage after modifiers (S7); S6 says "double" | OK (S7 is more specific); keep the data override |
| PROT | `round(raw x (1 - min(prot, 0.8)))`, min 1 (`sim.rs:116-123`) | PROT reduction is rounded **down** (S6); the 80% cap is not confirmed (S5 trivia only says the glossary does not mention it) | **Suspicious** rounding and cap, see M-6 |
| DoT | tick at the start of the unit's turn, ignores PROT, sum of stacks (`sim.rs:827-838`) | Start of turn, ignores PROT, a tick can kill a Death's Door hero (S3); a **crit adds 2 turns** to DoT duration (S3) | OK. Crit duration bonus missing (m-2) |
| Death's Door | penalties -10 ACC / -25% DMG / -5 SPD / +33% stress fallback (`rules.rs:92`); deathblow cap 87% | Same numbers; base deathblow resist 67%, cap 87%; recovery debuff -2 ACC / -5% DMG / -1 SPD / +10% stress (S1) | OK. The recovery fallback is data-only (fine) |
| Heart attack | at 200 always DD or death; stress reset to 100 [unverified] (`sim.rs:307-316`, `rules.rs:104`) | A **virtuous** hero at 200 has no heart attack: they lose the virtue and drop to 0 stress (S2, both wikis) | **Wrong**, see M-1. Reset value 100 still unsourced |
| Virtue | 25% [unverified], stress set to 45 (`rules.rs:102-103`) | 25% base, stress set to 45, and the party also gets a small stress heal (S2) | 25% is now sourced (re-tag). Party heal missing (m-3) |
| Riposte | any attack with `can_be_riposted`, even on a miss, by any `active` unit (`sim.rs:652-667`) | Triggers on damaging attacks even when dodged; non-damaging attacks do not trigger it; a **stunned unit does not riposte**; the counter rolls hit and crit normally (S4) | **Wrong** on two points, see M-2 |
| Guard | single-target redirect (`sim.rs:536-543`) | Guard redirects enemy attacks to the guard (S4, no area-attack detail) | OK as [unverified] |
| Stun | lose one turn, then cleared; no recovery buff (`sim.rs:888-892`) | Pass next turn; stun resist goes up after recovery (S5) | OK; recovery buff is ledger X |
| Resistances | class base values only (`scenario.rs:162`) | Resistances grow with hero level (S6 says +10%/level; single source) | **Unverified gap**, see M-7 |
| Damage | hero weapon range x (1 + skill dmg) x buffs; roll after scaling (`sim.rs:87-105, 570`) | 1.5 x max on crit after modifiers (S7); roll-then-scale order unknown | OK as [unverified] |

## 2. Findings

Severity: **Blocker** = fix before `dd-sim` output is used as training data from the real install, or before a guarantee the docs make can be relied on. **Major** = wrong or misleading behaviour, or a safety/robustness gap, to fix in the next batch. **Minor** = hygiene, docs, test strength.

### Blockers

**B-1 Strict mode lets unmodelled mechanics into "supported" fights (`dd-sim`; breaks D-031 and CLAUDE.md rule 3).** A strict compile can pass while the fight still uses mechanics that are not modelled:
- Summons: `content.rs:527-533` compiles `summon_monsters` to `Op::Summon(first id)`. `scenario.rs:228-251` checks only the listed monsters, so a summoned monster's own unsupported skills, its missing brain, or a `?` target never reach `ScenarioReport`, yet `spawn_monster` (`sim.rs:236-251`) puts it into the fight. `summon_count`, `summon_ranks`, `summon_chances` and `summon_limits` are on the BENIGN list (`content.rs:493-505`), so "summon 2", rank placement and chances are silently replaced by "1 at the back, always".
- Monster riposte skills: `scenario.rs:192-198` adds `skill_unsupported` for the **hero** riposte only. Monster riposte skills (`content.rs:942-945`) are never checked.
- Missing `rules.json` keys: `SimRules::with_data` (`rules.rs:117-125`) records missing keys in `ContentReport.missing_rules`, and the rule (Death's Door stress, death stress, crit stress, kill relief) is then **off**. `compile` (`scenario.rs:263`) ignores `missing_rules`, so on an install where our guessed key names are wrong, every strict fight runs with no Death's Door or death stress. That is a systematically optimistic simulator with no error.
- Fix: (a) on compile, walk the transitive closure of the monster ids reachable through `Op::Summon` and `corpse`, and add their monster and skill reasons; (b) add monster riposte reasons; (c) turn `missing_rules` into `unsupported` entries (or a separate `strict` failure) unless the user passes an explicit allow-list; (d) move `summon_count/ranks/chances/limits` off BENIGN, and treat values other than count 1 / no rank list as unsupported. Add a test with a summoner whose summon has an unsupported skill.

### Major

**M-1 Virtuous heroes get heart attacks (`sim.rs:307-316`).** S2 (two independent wikis): at 200 stress a virtuous hero loses the virtue and drops to 0 stress instead. Fix: in `add_stress`, if `VIRTUOUS` is set and stress reaches `max_stress`, clear `VIRTUOUS` and set stress to a new `SimRules::virtue_break_stress` (0, [wiki]); otherwise keep the heart attack. Add a unit test. Also: `heart_attack_stress = 100` (`rules.rs:104`) has no source. Look for a `rules.json` key, and until then mark heart-attack scenarios as approximated in the report.

**M-2 Riposte rules (`sim.rs:651-667`).** (a) A stunned riposter counter-attacks: the condition uses `s.active(t)` with no `STUNNED` check (S4 says stunned units do not riposte). Note the ordering: on-hit effects (including a stun from this same attack) are applied **before** the riposte loop. Once the stun check is added, a stunning hit will therefore suppress the counter; confirm with a real log whether the game resolves riposte before or after on-hit effects, and test that order. (b) Non-damaging attacks trigger riposte: the gate is `sk.attack && sk.can_be_riposted`, and `attack` is true for any enemy-side non-heal skill (`content.rs:640`), including pure debuff/stun skills with no damage range. Fix: require `damage_range(..).is_some()`, skip stunned riposters, and add tests for both.

**M-3 Durations applied by the actor to itself (or by a guard) lose one tick (`sim.rs:840-864`, called from `action.rs:276` and `sim.rs:900`).** `end_turn(actor)` decrements buffs, riposte and mark **on the actor** and `guard_rounds` of every unit guarded **by the actor**, right after the skill that applied them. So a self-buff, riposte or guard with `.duration 1` expires at the end of the same turn and never acts, and `.duration N` gives N-1 windows. The same effect applied to an enemy gets N full enemy turns. That asymmetry is almost certainly not the game's rule [guess]. Fix: mark effects applied during the current turn (a per-slot `fresh` bit or an `applied_round/turn` stamp) and skip their first decrement, or tick all durations at round end. Decide with a real log (design 4 already flags the timing [unverified]). Add a test: guard with duration 1 must redirect at least one enemy attack.

**M-4 Silent defaults in content compilation (`content.rs`; CLAUDE.md rule 3).**
- `chance: frac(e.chance)` (`content.rs:563`): an effect without `.chance` gets chance 0 and never fires, silently.
- `int(k).unwrap_or(0)` for `dotBleed`, `dotPoison`, `push`, `pull`, `heal`, `stress`, `healstress` (`content.rs:510-525`): a valueless or unparsable amount becomes a no-op.
- `e.duration.clamp(0, 255)` (`content.rs:489`): a negative duration (often a "whole battle" sentinel in data-driven games [guess]) becomes 0 and expires at once. `buff_duration_type` is BENIGN, so non-round durations are read as rounds.
- Monster `prot`, `spd`, `def` default to 0 when the `stats` record lacks them (`content.rs:965-967`). `hp` is correctly `Option`.
- `turns_per_round.clamp(1, 4)` (`content.rs:972`), desire `base_chance.unwrap_or(0)` (`content.rs:902, 915`), cooldown `amount.unwrap_or(0)` (`content.rs:928`).
- Fix: each of these becomes an `unsupported` reason (or `MissingData`) when the key is absent or out of range. Keep a default only where the game's own default is sourced.

**M-5 Common inline stat effects are all "unsupported" (`content.rs:493-536`, coverage).** DD1 effect lines often carry `.combat_stat_buff 1` plus inline stat keys (`damage_low_multiply`, `defense_rating_add`, ...); the `dd-data` fixture itself shows that shape (`crates/dd-data/src/effects.rs:204`). The sim maps only `buff_ids`, so every such skill is rejected in strict mode. That is safe, but it will likely exclude a large share of base-game hero kits from the first real-install run [guess]. Plan: map inline `*_add`/`*_multiply` stat keys to `Op::Buff`, with the same stat table as `buff_delta`, before judging coverage.

**M-6 Damage rounding and PROT cap.** `final_damage` rounds to nearest and forces at least 1 (`sim.rs:118-123`). S6 says the PROT reduction rounds down; nothing confirms the 80% cap (`rules.rs:90`) or the minimum of 1. Move rounding into `SimRules` (`DamageRounding::{Nearest, Floor}`), default to `Floor` per S6 until a damage-histogram oracle decides, and re-tag the cap as [unverified].

**M-7 Hero level is not part of a scenario (`scenario.rs:12-26, 162`).** `HeroSpec` has no resolve level, and resistances, dodge and accuracy come from class base plus equipment rows only. S6 (single source) says hero resistances rise 10% per level. Without a level field, leveled heroes from a real save are mis-simulated. Find out where the game stores per-level growth (hero `.info` or `shared` files), then add `HeroSpec::level` and treat a missing growth table as unsupported for level > 0.

**M-8 `profile_0` guard bypass in `ProfileSelector::open` (`dd-save/src/folder.rs:121-151, 66-71`; `steam/locate.rs:376-387`).** `select`/`open` check only `ProfileDir::id`, never the path. `ProfileDir` has public fields, so `ProfileDir { id: ProfileId(1), path: ".../profile_0" }` opens the real campaign. Also, `list_profiles` builds ids from directory names without resolving links, so a junction or symlink named `profile_1` that points at `profile_0` is selectable. The module doc (`folder.rs:11-13`) claims links are caught; that holds only for `SaveFolder::open`. Fix: make `ProfileSelector::open` call `points_at_profile_zero(&dir.path)` (or route through `SaveFolder::open`), make the `ProfileDir` fields private with a constructor, and add tests with a symlinked `profile_1 -> profile_0` (Linux test; Windows junction later).

**M-9 Live save reads vs CLAUDE.md rule 1 ("open saves only as copies").** `SaveFolder::load`/`Document::read` read the live `persist.*.json` (`fsio.rs:77`). Rust std on Windows opens with share read/write/delete, so our handle does not block the game's replace-by-rename. But if the game opens its save with an exclusive share mode, the game's write would fail for the few milliseconds our handle is open [guess]. Either way, rule 1 as written is not met. Fix: ask the head for an explicit ruling. Then either copy first (still a read of the live file, but with the shortest possible handle lifetime, into the tool's own folder) or amend rule 1 to "read-only handles, held briefly". Add a "sharing violation" check to experiments E3/E4 (`docs/phase0-recon.md`).

**M-10 Watcher drops OS errors silently (`dd-save/src/watch.rs:202`).** `let Ok(event) = res else { return }` discards notify errors, including the Windows `ReadDirectoryChangesW` buffer overflow that means events were lost. A consumer then waits forever for a save change that already happened. Fix: forward errors as a `ChangeKind::Rescan` (or `WatchError::Overflow`) so the caller re-reads every file.

**M-11 `dd-data-check` cannot confirm any guessed semantics.** It prints counts, issues and unknown keys (`dd-data/src/bin/dd-data-check.rs`), but no parsed values. So the most important open assumptions (section 3) would still be unverified after the user's run. Add a `--probe` mode (read-only) that prints, for a fixed list of anchor skills and records, the parsed `TargetSpec`, `MoveSpec`, percents and flags, plus histograms (section 3). The user can then compare a handful of lines with in-game tooltips.

**M-12 D-032 action space has no room for combat item use.** DD1 lets heroes use inventory items in combat (food, bandages, torches, ...) as part of a turn [guess on the exact turn cost]. The fixed 22-index encoding (`action.rs:163-185`) has no slot for this, and growing it later changes network output shapes. Before accepting D-032, either reserve indices (for example `22..22+K` masked off in v0) or record "no combat items" as an explicit v0 non-goal with a migration plan. Also note that `retreat` is legal in every fight (`action.rs:228`, global `allow_retreat`) although some fights forbid retreat [guess, boss fights]; make it a scenario flag.

### Minor

- **m-1** Initiative tie rule is tagged [wiki] in design 4 and `rules.rs`, but no source confirms it (S8 suggests a coin flip). Re-tag as [unverified] and consider a tie-break draw on the `init` stream.
- **m-2** DoT crit bonus (+2 turns, S3) and DoT stacking rules are not modelled; add them to the ledger as A/X.
- **m-3** Virtue party stress heal (S2) is missing; add it as a ledger row.
- **m-4** RNG contract (design 3) is incomplete for log replay: the code also draws for on-miss effects, performer effects, the heal amount before effects on non-attack skills, riposte sub-attacks, kill relief, Death's Door self and companion stress, death party stress, and hero-crit companion relief (performer first, not "target first"). The resolve check inside any `add_stress` can also draw. List every draw site in order, or add a debug draw counter test that pins the sequence for one scripted fight.
- **m-5** Overflow edges: `s.round += 1` (`sim.rs:776`) panics in debug (and wraps in release, making an endless loop possible) when `max_rounds == u16::MAX`; `s.round + u16::from(cd)` (`sim.rs:623`) likewise. `compile` should reject `max_rounds >= u16::MAX - 255`. `MAX_QUEUE` overflow silently drops turns (`sim.rs:797`); report it at compile time (8 slots x 4 turns can exceed 16).
- **m-6** Design ledger says size-2 units have "block moves [design]", but `shift` (`sim.rs:187-204`) moves size-2 units by lineup position without blocking. Fix the ledger or the code.
- **m-7** `damage_range` decides "no damage" on the **base** `hi` before scaling (`sim.rs:101`), so a -100% skill still draws a damage roll. That matches the code's own rule but not design 3's wording ("if the range is not empty").
- **m-8** `Op::Summon` always spawns on the monster side, even when a hero performs it (`sim.rs:497-499`).
- **m-9** `buff_delta` stat-type names and the "first entry of the crit multiplier table" rule (`rules.rs:169-178`) are third-party guesses; the probe in M-11 should print the `rules.json` crit tables.
- **m-10** `dd-save/src/decode.rs:6` says decoding "never panics on bad input"; lines 79-82 then catch panics. Reword. The default panic hook still prints a panic line to stderr in `dd-save-dump` on a damaged file (no data in it, but noisy); install a silent hook in the binary.
- **m-11** `dd-save-dump` banner says "no ids" (`redact.rs:93`) but prints save-internal GUIDs (hero, roster, initiative). They are not personal, but say "no names, no Steam ids, no paths" to match the binary's own doc.
- **m-12** TOCTOU: `SaveFolder::open` checks links once (`folder.rs:185-194`); `load` re-resolves the path later (`folder.rs:232-237`). Store the canonical path at open and re-check it on each load (cheap).
- **m-13** The read-only tripwire (`tests/read_only_by_construction.rs`) is textual and easy to bypass (for example `use std::fs as f; f::write`). Add a `clippy.toml` with `disallowed-methods` for `std::fs::{write, copy, rename, remove_file, remove_dir_all, create_dir_all}`, `std::fs::File::create`, `std::fs::OpenOptions::{write, append, truncate, create}`, applied to `dd-save` and `dd-data`. `dd-data` has no such test at all (its loader only reads: `loader.rs:245, 360, 378`).
- **m-14** `ddsavelib` keeps old `itoa 0.4`/`dtoa 0.4` (the only duplicate in the committed lockfile: `itoa 0.4.8` + `1.0.19`). This is acceptable for vendored code; note it in `PROVENANCE.md`.

### Test quality
- Good: determinism over seeds, a 1-thread vs 4-thread batch comparison, a counting-allocator no-alloc test over 200 episodes, property invariants (HP, stress, lineup, queue, mask), fixture install compile, and mutation tests of real saves for the decoder. The redaction test checks real player names from 75 fixtures.
- `properties.rs:134-135` `core_actions_agree_with_enforce_legal` compares only **counts**. Compare the set `kept == {to_core_action(a) | a in mask}` and assert that an illegal index's core action is dropped.
- `determinism.rs:46` ("the original is untouched") is tautological: `mid` is a `Copy` value. `copied_state_replays_the_same_future` repeats `same_seed_gives_identical_trace`. Replace it with "step a copy with different actions, then the original from the same point reproduces the original trace".
- `tests.rs:134` asserts `AFFLICTED || VIRTUOUS`, which any outcome of the check satisfies. Force the outcome with `virtue_chance` 0.0 and 1.0.
- `no_alloc.rs` covers `spawn`, `step` and `encode` on synthetic content, not `BatchEnv::step` (Rayon may allocate job state) or the real-install content paths (summons, ripostes, corpses). The B2 claim should read "single-env step".
- `dump_redaction.rs:66-74`: the comment says every summary word is checked against game ids, but the code only rejects **non-ASCII** words. Fix the comment or make the check real (allow-list of id fields).
- Missing tests that would have caught M-1 to M-3: virtuous at 200, stunned riposter, non-damaging attack vs riposte, guard duration 1.

### Determinism, allocation, safety (no change needed)
- Batch determinism holds by construction: each env touches only its own state and obs row; errors reduce by `min_by_key(env)`; content tables come from `BTreeMap` iteration (`dd-data/src/loader.rs:56-68`), so indices are stable across processes. f32 math has no FMA contraction in Rust, so it is portable.
- PCG32 matches the reference vector (seed 42 / stream 54). Stream ids `(env << 2) | purpose` are distinct per env and purpose. The seed mix `run ^ sm(env,episode) ^ sm(purpose)` can collide for crafted run seeds; this is harmless.
- `mask` and `apply` use one legality function; illegal indices return `Err` before any mutation. Pass is always legal, so the mask is never empty during a hero turn.
- No `unsafe` in dd-sim, dd-data, dd-save outside `steam/registry.rs` (Win32 FFI, read-only `KEY_READ`, unverified on Windows). There are no `unwrap`s on untrusted input in dd-data and dd-save. The `ddsavelib` header `unwrap`s read a fixed 64-byte buffer that is already length-checked (`bin.rs:59-110`). The remaining decoder index panics are caught by `catch_unwind` (`decode.rs:79-87`); that works because the release profile keeps `panic = "unwind"` (root `Cargo.toml`). Never switch it to abort.

## 3. `dd-data` guessed semantics: how to verify each on the real install

The proposed `dd-data-check --probe` (M-11) prints the lines below; the user compares them with in-game skill tooltips (the game shows launch ranks, target ranks and move amounts).

| Guess | Where | Probe output | Pass criterion |
|---|---|---|---|
| `@` = own side, `~` = all listed ranks, `?` = random | `values.rs:117-150`, `content.rs:616-640` | Histogram of prefix combinations over all hero and monster skills, plus 6 anchor skills printed in full (for example a single-ally heal, a party heal, a two-rank area attack, a self-only skill, and Arbalest/Musketeer `?` skills) | Party-wide heals show `~@`, single-ally heals `@`, area attacks `~`, and no combination appears that the sim does not handle (for example `@` on a damaging skill) |
| `.target` value is unquoted | `darkest.rs:584-603` | Count of quoted `.target`/`.launch` values (currently each one is a parse error) | Zero, or switch the reader to accept quoted values |
| `.move a b` = (backward, forward) | `values.rs:163-173`, `darkest.rs:546-560` | All skills with a non-zero `.move`, printed as id, first, second | Skills whose tooltip says "forward N" have the N in the second number (for example a lunge-style skill); "back N" skills have it in the first |
| Valueless key = true | `darkest.rs:166-172` | For each key: counts of valueless / `true` / `false` / other values | No key appears both valueless and with explicit `false`. Keys like `.target` (valueless = self) are the only valueless non-flags |
| Percent vs fraction scale | `values.rs`, `monster.rs:215`, `hero.rs:602` | Min/max of monster `.prot`, `.def`, resistances; hero armour `.prot` | `.prot` in [0, 1] as a decimal; `.def` and resistances parse as percents |
| Effect keys | `effects.rs` `KNOWN_EFFECT_KEYS` | Histogram of effect keys, marked "sim maps / sim ignores (BENIGN) / sim rejects" | Every BENIGN key reviewed by hand; `combat_stat_buff` inline stats counted (M-5) |
| `rules.json` key names used by dd-sim | `rules.rs:126-178` | The `ContentReport.missing_rules` list | Empty; any missing name is a key-name fix (B-1) |
| Buff `stat_type`/`stat_sub_type` names | `content.rs:983-1000` | Histogram of (type, subtype) pairs | Every pair the sim maps exists; list the rest |
| Monster brain desire types | `content.rs:901-933` | Counts per desire type, and brains whose only target desires are ignored | Matches the survey (165 base brains) |

Until the probe exists, the user's normal `dd-data-check` run (pending action in HANDOFF) still gives the error, unknown-key and dangling-reference lists. Treat it as necessary but not sufficient.

## 4. `dd-save`: read-only guarantee, redaction, watcher
- No mutating API: confirmed by reading every `src/` file. All file access goes through `fsio` (`OpenOptions::new().read(true)`, `read_dir`, `metadata`, `canonicalize`). The registry is opened with `KEY_READ` only. `ddsavelib`'s encoders are never called outside tests. A further tripwire is suggested in m-13.
- `profile_0` guard: the textual and canonical checks are good (case-insensitive; 8.3 names, trailing dots and UNC/`\\?\` forms resolve through `canonicalize` when the path exists [guess for Windows; Linux-tested only]). Bypasses are in M-8 (selector) and m-12 (TOCTOU). Public `Document::read` has no guard by design. Document that only `SaveFolder` enforces the rule.
- Redaction: names and the estate name are excluded and tested on all fixtures; paths and long digit runs are excluded; unknown-field names pass `safe_id`. Single-word ASCII text would pass `safe_id`, but the summary applies `id()` only to game-id fields (class, dungeon, quest type, wallet kind, DLC), so no player text field reaches it. GUID wording: m-11.
- Watcher: non-recursive, filters to `persist.*.json`, monotonic stamps, debounce. Error handling: M-10.

## 5. Vendored `ddsavelib`: provenance and license
- `diff -r` against upstream commit `b5223a4` shows exactly the changes `PROVENANCE.md` lists: hardening in `decode_fields_bin`, the new `tree.rs`, re-exports in `file/mod.rs` and `lib.rs`. The upstream repo-root `LICENSE` is byte-identical to `LICENSE-MIT`. crates.io lists `MIT OR Apache-2.0` for both versions. Small omission: `PROVENANCE.md` does not mention the `Cargo.toml` `description` change or the removed `documentation`/`include` keys.
- The hardening is sound: it bounds the data block by the bytes actually present, range-checks the object index, and caps the claimed child count. Other index panics remain and are caught (see section 2).

## 6. Dependency hygiene (committed `Cargo.lock`, 59 packages)
- Licenses: MIT/Apache-2.0 for most crates; `notify 9` CC0-1.0, `xxhash-rust` BSL-1.0, `inotify`/`inotify-sys` ISC, `unicode-ident` adds Unicode-3.0, `byteorder`/`memchr`/`walkdir`/`same-file`/`winapi-util` Unlicense OR MIT. All are permissive; there is no copyleft. Suggest a `deny.toml` allow-list: MIT, Apache-2.0, BSL-1.0, ISC, Unicode-3.0, Unlicense, CC0-1.0. When the user allows installing cargo-deny, run it in CI.
- Shipping: MIT/Apache/BSL/ISC need license notices in the distributed `dd-advisor.exe` package, including ddsavelib's MIT text. Add a THIRD-PARTY-NOTICES step to the release work (roadmap).
- Duplicates: only `itoa` (m-14). `dd-data` declares `serde_json`/`thiserror` in its own manifest, which is deliberate and documented; move them to `[workspace.dependencies]` once parallel edits settle.
- No bundled C/C++ in this graph (ADR 0001 1.1 holds). The in-flight working-tree lockfile (702 packages, burn) is not covered here and needs its own check against ADR 0001 1.1.

## 7. Docs consistency
- HANDOFF "In-flight work": `training-speedup.md` and `prior-art-and-data-sources.md` are both committed now, but the section says "uncommitted" / "not present yet". Update it. "Checks pass locally" is false for the current working tree (section 0).
- Design `dd-sim.md`: re-tag virtue 25% as [wiki] (S2); re-tag the tie rule as [unverified] (m-1); cite S9 for the hit ceiling; fix the size-2 move row (m-6); complete the RNG contract (m-4); add rows for virtue break at 200, party virtue heal, DoT crit duration, and hero level growth.
- Roadmap lines 35-36: `dd-save`/`dd-data` are still `[ ]` with no "in progress" note, unlike the dd-sim row. The `dd-save` item lists "save copy management, backup on start", which would write files. That belongs in a separate component, not the read-only crate. Make that explicit.
- `docs/research/INDEX.md`: add this review under a "Reviews" note, or link it from HANDOFF.
- Decision log D-030..D-032 (statuses **left as `proposed`**: CLAUDE.md lets only the head or user record an acceptance):
  - D-030 (in-crate PCG32): **recommend accept**. It is verified against the reference vector, it is small, and it removes a dependency-drift risk.
  - D-031 (strict rejection of unmodelled mechanics): **recommend accept after B-1 is fixed**. The policy is right, but today's implementation does not deliver it.
  - D-032 (22-action encoding): **recommend accept with an amendment** for M-12 (reserved indices or an explicit no-items non-goal; retreat as a scenario flag) and a note that size-2 targets map to two indices on purpose.

## 8. Verdicts
- **dd-sim v0: changes required** before it is run on the real install for training data (B-1, M-1 to M-7). It is a good, deterministic, allocation-free core with honest reporting. The gaps are strict-mode coverage, three rule errors (virtue at 200, riposte, own-turn duration tick) and silent defaults.
- **dd-data: accept** as a parser, plus M-11 (probe) so the first real-install run can confirm the guessed semantics in section 3.
- **dd-save: accept with fixes**: M-8 (selector bypass) and M-10 (watcher errors) in the next batch; M-9 needs a head or user ruling on rule 1.
- **ddsavelib (vendored): accept.** Provenance and license were verified against upstream, and the hardening is sound.
