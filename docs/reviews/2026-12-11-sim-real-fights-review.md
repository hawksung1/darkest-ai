# QA review: PR #2 `feature/sim-real-fights` -> `develop` (dd-sim real first-dungeon fights, D-051)

Date: 2026-12-11. Reviewer: independent qa-reviewer (did not write this code). Scope: `git diff publish/develop...publish/feature/sim-real-fights` at `84abb9e` (commits 87b081c, 91f7525, 7d46fef, 84abb9e): `crates/dd-sim` (content, sim, scenario, state, rules, synthetic, tests), `docs/design/dd-sim.md` 5.1 / 11 / 11.1 / 12, `docs/HANDOFF.md`, `docs/decision-log.md` D-051, plus the unrelated `dd-data` test change.

Tags: **[data]** read in the real install copy (outside the repo), **[src]** a cited public source (paraphrased), **[code]** read in the code or shown by running it, **[guess]** reviewer judgement still to be checked.

## 0. What was run
- `cargo test -p dd-sim`: all pass. `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check`: clean. GitHub CI on `84abb9e`: ubuntu and windows `check` both green.
- `cargo run --release -p dd-sim --example real_compile` on the read-only install copy (`/tmp/dd-install-copy`, outside the repo) for `crypts/weald/warrens/cove` level 1: 46 + 40 + 42 + 41 = **169 of 181**. The PR's number reproduces.
- Two scratch examples (not committed, deleted from the tree): (a) an audit that lists, for every compiled fight, all reachable monsters, skills, compiled effects/ops and report lines; (b) a probe that calls `sim::use_skill` on real content. The findings below come from these runs and from the install's data files.
- Sources read this session: darkestdungeon.wiki.gg "Houndmaster" (https://darkestdungeon.wiki.gg/wiki/Houndmaster) and "Virtue" (https://darkestdungeon.wiki.gg/wiki/Virtue); Steam group thread on torchlight in `rules.json` (https://steamcommunity.com/groups/dd-workshop/discussions/0/2592234299568163626); Gamepressure fight guide (https://www.gamepressure.com/darkestdungeon/fight/z375be) and status-effects page (https://www.gamepressure.com/darkestdungeon/status-effects/ze75a1, no horror information). **Blocked**: the Google Docs modding guide export (`docs.google.com/document/d/1ga3FNrL3eGDRMFekLx9-RKhTDLMxPO603XzXcZa8O78/export?format=pdf`; the redirect fetch was not approved in time).

## 1. Mechanics vs data and sources

| Mechanic (PR) | Code | Data / source | Verdict |
|---|---|---|---|
| Conditional bonuses (vs Unholy/Marked/...) | `sim.rs:65-110`, `content.rs` effect `bonus` | [data] all `keyStatus`/`monsterType` effects in `base.effects.darkest` are performer `combat_stat_buff` damage/crit adds at 100%, `on_hit true` (lines 260-307, 641-645, 924-928); numbers match S14/S15 | OK. Applied to the attack itself, per target, no draw. Hit-side assertion in the test is weak (section 4) |
| Stat keys on effects | `content.rs:645-656` | [data] `attack/defense/protection_rating_add` and `crit_chance_add` are written in percent, `speed_rating_add` in points | OK |
| `buff_type` crit/heal received | `content.rs:935-956`, `sim.rs:130-143, 535-540` | [data] 5 `crit_received_chance`, 14 `hp_heal_received_percent`, 1 `torchlight_burn_percent` (test effect, rejected) | OK |
| Default buff duration 3 | `content.rs:1008-1027` | [src] Houndmaster wiki page: all buffs and debuffs last 3 rounds unless stated; 276 base effects carry stat changes without `.duration` [data] | OK as [wiki], reported per effect |
| Absent `.chance` = 100% | `content.rs:1033-1041` | [data] exactly 12 effects lack `.chance` (guards, curio buffs, Altar Heal), as the design says | OK |
| `-1` duration = battle | `content.rs:787-798` | [data] MadMan Stress Debuff; S16 | OK |
| Resistance buffs | `sim.rs:596-608` | [data] `resistance/*` buffs | OK |
| Horror | `sim.rs:1164-1177` | [data] 6 `dotStress` effects, all with a duration; no source on tick timing | OK as [unverified] |
| Torch level | `sim.rs:670-674`, `scenario.rs:410-417` | [data] **`shared/rules.json` has `darkness.range_table`** with per-band numbers | Docs wrong, see M-2; on_miss ignored, see M-3 |
| Diseases | `content.rs:691-725`, `sim.rs:719-760` | [data] 29 quirks with `is_disease`; all map; camp/food buffs dropped | Mostly OK; m-3, m-4, m-6 |
| Life link | `sim.rs:463-479`, `scenario.rs:351-374` | [data] 31 `_A` monsters linked to 8 base families; link reported only when the base family can be present | OK as [unverified] |
| Weighted summons | `content.rs:1083-1150`, `sim.rs:694-704` | [data] NecroSummon 1-3 (`1.0 2.0`, `1.0 3.0 1.0`, ...) | OK; m-7 |
| Extra targets | `sim.rs:923-952`, `content.rs:1365-1383` | [data] crone, fishman shaman, formless parts only | OK as [unverified]; m-9 |
| Kill / untag / clear-guard | `sim.rs:675-693` | [data] every base-game guard skill clears the performer's guards **before** guarding | **Wrong**, see B-1 |

## 2. Findings

Severity as in the 2026-12-10 review: **Blocker** = fix before merge or before the 169 figure or D-051 is relied on; **Major** = wrong or misleading behaviour to fix in this PR or the next batch; **Minor** = hygiene, docs, test strength.

### Blockers

**B-1 Every guard skill is a no-op (`sim.rs:683-693`, `sim.rs:984-990`, `content.rs:887-891`).** In the data, every base-game guard skill lists `"Clear Guard Performer" "Clear Guard Target" "<X> Guard 1" "<buff>"`: Houndmaster `guard_dog`, Man-at-Arms `defender`, Antiquarian `protect_me` (its own clear-guard effects), monster `octo_guard` and `head_guard` [data]. The sim applies target effects first (`Clear Guard Target`, then `Guard`: `guard_by[target] = perf`) and performer effects afterwards. `Clear Guard Performer` then runs `Op::ClearGuard` on the performer, which clears every slot with `guard_by == perf`, so it wipes the guard that was just given. Reproduced on the real install: after `octo_guard` (octotank -> fishman_harpoon) and after Houndmaster `guard_dog`, `guard_by` is still `NO_SLOT` [code]. The octotank is in 11 compiled cove fights, and every party with a Houndmaster or Man-at-Arms is affected. These fights compile in strict mode with no report line. The Houndmaster wiki page lists Guard Dog as guarding an ally for 2 rounds [src: https://darkestdungeon.wiki.gg/wiki/Houndmaster].
Also, `clearguarding` and `clearguarded` are merged into one op that clears both directions (`content.rs:887-891`). `Clear Guarded Target` (only `clearguarded`; used by a DLC hero) therefore also cancels guards the target gives.
Fix: apply a skill's effects in data order, with `.queue true` effects after the others (S18 reads `queue` that way), or at least run performer clear-guard ops before target effects. Split the op into `ClearGuarding` / `ClearGuarded`. Add a test with the exact real shape (clear performer, clear target, guard, self buff) that asserts the guard holds and redirects the next single-target attack.

**B-2 Strict mode approves a boss with unmodelled core mechanics (`content.rs:1684-1686`).** `Monster::other_records` (any record `dd-data` does not model) becomes only the approximated line "`N unmodelled records`", never a reason. Weald `boss` (Formless Flesh: `formless_guard/melee/ranged/weak_A`) therefore **compiles** with "3 unmodelled records". Those records are `shared_health .id formless` (the four parts share one HP pool) and `shape_shifter` (each part changes class every round, with weights and valid ranks) [data]. The sim instead fights four independent 25-HP units with fixed classes. The 169 includes this fight. The docs say the 12 rejected fights are "bosses or special named" fights, which suggests the compiled ones are faithful. Two bosses compile (Necromancer, Formless Flesh) and the docs do not say so. Across the `_A` monsters the unmodelled kinds are `personality` (74), `shared_health`, `shape_shifter`, `life_time`, `crit`, `companion`, `captor_*`, `additional_effect`, `torchlight_modifier`, `spawn`, `controller`, `battle_backdrop` [data].
Fix: keep an explicit allow-list of record kinds with no combat meaning (`personality`, `battle_backdrop`, maybe `additional_effect`, with a reason each). Every other kind becomes `unsupported` (or is modelled). Re-run `real_compile` and update 11.1, HANDOFF and D-051 (expect 168 or fewer; corpses, M-1, interact with this).

### Major

**M-1 Corpse classes bypass every check, and their records are dropped silently (`scenario.rs:327-350`, `sim.rs:481-504`, `sim.rs:880-895`).** Compile checks only the HP of a `death_class`. `corpse_A` (the corpse of most first-dungeon monsters) carries [data]: `life_time .alive_round_limit 3`; `battle_modifier .can_be_missed False .can_relieve_stress_from_crit False .can_relieve_stress_from_killing_blow False .can_be_random_target False`; `crit .is_valid_effects_target false`. None of these reaches any report, in nearly every compiled fight. Effects in the sim: corpses never decay (rank blocking lasts forever), corpses can be missed, and **a hero crit on a corpse gives crit stress relief** (the crit-stress block does not look at the target). A trained policy can exploit that last one by farming relief on corpses [guess on how much]. A community guide also says corpses lose health each round and vanish, and that kills by crits or DoTs leave no corpse [src, low confidence: https://www.gamepressure.com/darkestdungeon/fight/z375be]. This is a v0 gap, not introduced here, but the 169 figure depends on it.
Fix: run corpse classes through the same battle-modifier and record checks as summons. Model `alive_round_limit` (a round counter) and `can_relieve_stress_from_crit/_killing_blow` (both are data flags), or list them per fight as approximated. Add a ledger row for the corpse-on-crit/DoT rule [unverified].

**M-2 The docs say there is no torchlight data, but `rules.json` has the table (`dd-sim.md:65`, `:141`, `:191`; `scenario.rs:416`; `state.rs:182`; HANDOFF line 86; D-051).** `shared/rules.json` holds `darkness.range_table`: five bands (above 75, 50-75, 25-50, 0-25, below 0) with `stress_chance_increase`, `stress_damage_increase`, `monster_attack_increase`, `monster_damage_increase`, `monster_crit_increase`, `player_crit_increase`, `player_def_increase` and surprise/scouting/loot values [data]. The player crit values 0/0/1/2/3 match S19's +1/+2/+3% in the three darkest bands. A modding thread also names that block as the home of the torchlight effects [src: https://steamcommunity.com/groups/dd-workshop/discussions/0/2592234299568163626]. So "the install has no table for them", "engine numbers, not in the data files", "no data table" and D-051's "(no data)" are factually wrong, and HANDOFF's open item "torchlight numbers ... not readable" is moot.
Leaving the band modifiers unmodelled is acceptable for this PR. But the text must say "data exists, not yet modelled", and the report string must not claim otherwise. Next step: read `darkness.range_table` in `SimRules::with_data` and apply the combat columns when `torch` is known; the units (points vs percent) are [unverified]. `torch` is also not in `BasicEncoder`, so today the torch level has no effect on anything.

**M-3 Performer and global effects ignore `on_hit`/`on_miss` (`sim.rs:984-995`).** Both loops apply every performer and global effect once per use, whatever the hits. In compiled fights [data]: `Darkness 2` (`on_miss false`) on cultist_witch `cultist_incantation` (36 fights) and crone `embrace_the_dark` lowers the torch on a miss. `Cutthroat Poke Buff` (`on_miss false`, SPD +2) on `bandit_stabby_weak` (19 fights) buffs the cutthroat on a miss. For performer effects this rule is from v0, but this PR adds many performer stat buffs and the new global op, so it now matters much more. Fix: record whether any target was hit during the use and gate performer and global effects on `on_hit`/`on_miss` (an area skill counts as a hit if any target was hit [unverified]). Non-attack skills count as hits. Add a test where the attack misses.

**M-4 [unverified] readings stated without a tag, and data leads not mentioned.**
- `dd-sim.md` 5.1 opens with "every number is read from the data", but `TORCH_MAX = 100` is tagged "[wiki/community]" in `state.rs:20-22` with no source listed in section 12, and the `stress_above` comparison (`>` vs `>=`, `sim.rs:24`, `state.rs:275`) is untagged.
- Disease resistance is subtracted in full (`sim.rs:613-618`). `rules.json` has `disease_hero_disease_resist_weight 0.33` and `effect_crit_disease_resist_roll_mod 0.2` [data], which suggest that at least some disease rolls weight the resistance. 5.1 should name these keys as open leads, not present "chance minus resistance" as settled.
- `rules.json` also has `effect_crit_roll_mod -0.2` [data]. The ledger row "Crit bonus to effect chances: X" should cite it, because it shows the number lives in the data.
- 11.1 should say that two boss fights compile (Necromancer, Formless Flesh) and, after B-2, which of them still compile.

### Minor
- **m-1** Virtue chance clamp `0..1` (`sim.rs:383-385`). The wiki gives 1% to 95% and additive modifiers [src: https://darkestdungeon.wiki.gg/wiki/Virtue]. With the new `resolve_check_percent` buffs (Ennui -25%), the clamp now matters. Use `[0.01, 0.95]` as `SimRules` values.
- **m-2** The new `stress_above` buffs compare with `>`. Tag it [unverified] and add the threshold case to the disease test.
- **m-3** A hero can catch the same disease twice: the buffs stack and max HP is scaled twice (`sim.rs:719-760`). `quirks_max_diseases 3` [data] and `incompatible_quirks` are ignored. Skip diseases the hero already has (that needs a per-slot disease bitset; `Copy` state is fine), or report it.
- **m-4** An absent hero `disease` resistance becomes 0 silently (`content.rs:1450-1470`; the other five keys are checked). Add `("disease", r.disease)` to the missing-key list (CLAUDE.md rule 3).
- **m-5** `push_buff` (`sim.rs:575-592`) overwrites slot 0 when all 12 buffs are permanent, so a disease buff could be lost silently. Rare; count it, or reject at 12 permanent.
- **m-6** Disease max-HP scaling uses round-to-nearest and caps current HP [unverified]. The ledger says so; also add the "same disease twice" case.
- **m-7** `Op::SummonTable` keeps only 8 entries (`sim.rs:698`). Compile should reject a longer table instead of truncating. NaN weights pass the `< 0.0` check (`content.rs:1125`); use `!(x >= 0.0)`.
- **m-8** RNG contract wording (design 3 rule 7) vs code: the extra-target pick draws nothing when no candidate is left; the `.disease any` pick draws only when the target is a hero; global effects draw only while the performer is alive. The code is deterministic and keeps one draw per check. Make the text say exactly this for log replay.
- **m-9** Design 9 says `sim::targets` returns exactly the list resolution uses. That is no longer true for monster skills with extra targets. Hero skills have none, so the mask, `action_targets` and `enforce_legal` stay consistent (`action.rs` is unchanged). Update the sentence. Extra targets also ignore guards [unverified]; tag it.
- **m-10** HANDOFF line 3 still says "Last updated: 2026-12-10".
- **m-11** `crates/dd-data/tests/robustness.rs` (commit 84abb9e) is unrelated to the PR topic. It drops directory mtimes from the read-only snapshot. That is acceptable: new files still show up in the path list. Mention it in the PR body or split it out.

## 3. Strict-mode honesty, determinism, safety
- **Switches**: the four new `SimRules` switches default to the fallback, and every use is reported per effect or per fight (default duration, absent chance, life link when the base is present, torch line). Turning each off restores the rejection (tests `stat_keys_become_buffs...`, `horror_ticks...`, `life_link...`, `strict.rs`). The switches themselves are honest. The holes are B-2 and M-1, which come from older code paths. The new BENIGN keys are reasonable: `summon_can_spawn_loot`, `has_description`, `crit_doesnt_apply_to_roll` (consistent while effect crit bonuses are X).
- **Rejected shapes** still list reasons: `real_compile` prints one reason per rejected fight (Shambler `summon_count 2`, props, rank/limit summons, size 3, captures, rank-target effects, control), matching 11.1.
- **Determinism / RNG**: content tables come from `BTreeMap`s (quirks, effects, monsters); `families`, `enemy_types` and `summon_tables` are built in a deterministic order. Each new probabilistic check makes one `chance()` draw even at probability 0 or 1 (extra-target chance, effect application). The weighted picks use one pre-drawn `u32`. The same-seed and 1-vs-4-thread batch tests cover the mechanics fixture [code].
- **No allocation**: the new sim paths use fixed arrays only; `skill_approximated` allocates at compile time only. `no_alloc.rs` now runs 200 mechanics-fixture episodes. The claim still holds for single-env `step` (not `BatchEnv::step`, as before).
- **Panics/overflow**: no `unwrap` on data-driven values in the new sim code. Torch arithmetic is bounded (amounts clamped to plus or minus 30000, torch at most 100). Float-to-int casts saturate. `1 << i` is guarded by `i < 32`. `life_link_check` recursion ends because each step removes a unit.

## 4. Test quality
- Good: per-switch off tests, a horror tick timing test with exact stress, distribution checks for summon weights and extra targets, life-link removal and "inert without base", strict rejection of unknown shapes.
- `marked_bonus_changes_hit_and_crit_of_that_attack`: the hit assertion `... || hit1 >= hit_ceiling` is vacuous when the base hit is already near the ceiling. Use a target with high dodge.
- `conditional_damage_bonus...` checks `damage_range` only. Add one forced-hit `attack_one` check that the HP loss lies in the bonus range.
- `new_mechanics_are_deterministic_and_actually_happen`: the "life link" counter (two monsters gone in one step) is also satisfied by an area kill of two corpse-less monsters, so it does not prove the link fired. Count it from a state where the base died.
- No test uses the real data shapes that broke here: guard skills (B-1), on-miss performer/global effects (M-3), corpse records (M-1). A small committed fixture that copies these effect lines (data shapes, invented names) would have caught B-1.
- No test pins the 169/181 (the install is not in the repo). That is acceptable, but the `real_compile` output used for 11.1 should be summarized with the commit it ran on.

## 5. Docs and D-051
- `dd-sim.md` 5.1, ledger and 11.1 reproduce and match the code, except: M-2 (torch data exists), B-2/M-4 (two bosses compile, one unfaithfully), B-1 (the "clear guards given and received" line describes an op that undoes the guard), M-1 (no corpse rows).
- D-051 (`decision-log.md:46`) stays `proposed`, pending head, which is correct. **Recommend: do not accept until B-1 and B-2 are fixed and the row's "(no data)" is corrected (M-2).** Then accept with the corrected compile count.
- HANDOFF line 86: fix the torch statement and the count, and add B-1/B-2 as open or done.

## 6. Verdict
**Merge after fixes.** The mechanics mostly follow the data faithfully, the new switches are honest and reported, and determinism and no-allocation hold. But B-1 silently disables every guard in fights that strict mode calls supported, and B-2 lets an unfaithful boss fight into the 169. Fix B-1 and B-2, correct the torch statements (M-2) and gate performer/global effects on hit/miss (M-3), then re-run `real_compile` and update 11.1, HANDOFF and D-051. M-1 can go to the next batch if it is recorded in the ledger and listed per fight as approximated now.

## Fix status (2026-12-11, dd-sim owner; code commit dcf5d0f on `feature/sim-real-fights`)
Not an independent re-review: the fixes below need a fresh qa-reviewer pass before merge. Same tags as above.

| Finding | Status | What changed | Evidence |
|---|---|---|---|
| B-1 guard no-op | Fixed | Effects apply in data order with `.queue true` last [data: every guard skill lists clear performer, clear target, guard, then a queued self buff; S18; wiki Guard page: a new guard overrides the old one, https://darkestdungeon.wiki.gg/wiki/Guard]. `ClearGuarding`/`ClearGuarded` are separate ops. A stun ends the stunned unit's guard (same wiki page). | `tests/review_fixes.rs` guard tests (real shape, invented names). Real install copy, scratch probe (not committed): `octo_guard` octotank -> fishman: `guard_by` = octotank, 3 rounds, a hero attack aimed at the fishman hits the octotank; Houndmaster `guard_dog` and Man-at-Arms `defender` set `guard_by`; re-guarding moves the guard [code] |
| B-1 merged clear op | Fixed | `clearguarded` alone ends only the guard received | `clear_guarded_only_ends_the_guard_received` |
| B-2 boss with unmodelled records | Fixed | Record / battle-modifier / death-class policy (design 5.1): modelled, benign with reason, approximated, or strict reason. Formless Flesh rejected (`shared_health`, `shape_shifter`). Necromancer rejected (summons into corpse ranks, `can_be_summon_rank`; summoned skeletons with `wave_spawning .prefers_front`). | `unmodelled_monster_records_are_strict_reasons`, `summons_with_corpses_...`; `real_compile`: no boss fight compiles |
| M-1 corpses | Fixed (modelled) | Corpse classes pass the record checks; never missed, no crit or kill relief, not a random or friendly target, not guardable, removed at the 3rd round start [timing unverified]; no corpse after a crit kill when `.is_valid_on_crit False`; absent DoT flags = no corpse [unverified, data pattern + S21], reported per monster | corpse tests in `review_fixes.rs`; probe on `fishman_harpoon_A`: hit kill -> `corpse_A` with 3 rounds; crit and DoT kills -> no corpse |
| M-2 torch data | Fixed | `rules.json` `darkness.range_table` read (dd-data keeps `lowest_excluded`); with a known torch the combat columns apply as percent points [units unverified except hero crit, S19]; `stress_chance_increase` reported as not modelled; known torch without a table = strict reason. Wrong "no data" text fixed in design 5.1, ledger, report string, `state.rs`, HANDOFF and D-051 | `light_bands_come_from_the_darkness_table` |
| M-3 on-miss performer/global | Fixed | Gated on whether any target was hit (non-attack = hit; area: any target [unverified]) | `performer_and_global_effects_follow_hit_or_miss` |
| M-4 tags and leads | Fixed | 5.1 no longer says every number is from the data; `TORCH_MAX` and `stress_above >` tagged [unverified]; `disease_hero_disease_resist_weight`, `effect_crit_disease_resist_roll_mod`, `effect_crit_roll_mod` named; 11.1 says which bosses compile (none) | design 5.1, ledger |
| m-1 virtue clamp | Fixed | `SimRules::virtue_chance_range` 1-95% | statistical test |
| m-2 `stress_above` | Fixed | tagged, threshold case tested | `a_disease_is_caught_once_and_stress_above_is_strict` |
| m-3 same disease twice | Fixed | per-hero disease bitset; `quirks_max_diseases` still not modelled | same test |
| m-4 hero disease resistance | Fixed | missing key = unsupported | `long_or_nan_summon_tables_...` |
| m-5 permanent buffs full | Fixed | new buff dropped and counted (`buffs_dropped`) | `a_buff_on_twelve_battle_long_buffs_...` |
| m-6 disease HP scaling | Open | still [unverified] in the ledger | - |
| m-7 summon table limits, NaN | Fixed | > 8 entries or non-finite weights = unsupported | test |
| m-8 RNG wording | Fixed | design 3 rules 5 and 7 | - |
| m-9 `targets` sentence | Fixed | design 9 | - |
| m-10 HANDOFF date | Fixed | - | - |
| m-11 unrelated dd-data test | Noted | kept in the PR; mentioned here | - |
| Test notes | Done | marked-bonus test uses a high-dodge target; forced-hit damage range check for the conditional bonus; life-link counter needs the base to die in the step; the determinism test also requires a guard | - |

New strict-compile table (`real_compile`, level 1, starter party, torch unknown, commit dcf5d0f): crypts 45/48, weald 34/45, warrens 41/44, cove 41/44, **161 of 181** (was 169). The 20 rejected fights: all 9 `boss:` rows, the 4 Shambler rows, `named:crow_1` and 6 Weald ectoplasm fights (summon placement against corpse ranks). Reasons per fight: design 11.1.

Found while fixing (reported, not fixed): hero `crit: .effects` (crit-triggered buffs such as `on_crit_prot`) were dropped silently; now listed per fight as not applied (ledger X). Buff-library `duration` fields (96 buffs) are still ignored in favour of the effect's `.duration`, unreported [unverified which wins]. `BasicEncoder` does not encode the torch. Still [unverified]: `personality .prefskill 1` meaning (approximated, 69 lines), corpse decay timing, DoT-kill corpse default, light-band units, area-skill hit rule for performer effects, aura reading. The Google Docs modding guide export failed again (redirect to googleusercontent returned a client error).
