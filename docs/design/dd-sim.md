# `dd-sim` design (v0)

Date: 2026-12-10. Status: v0 implemented in `crates/dd-sim`; numbers below are rules of the code, not measurements.
Scope: one DD1 combat (one fight = one episode), base-game mechanics only, driven by `dd-data` tables at run time. Inputs: `docs/research/training-speedup.md` 3.1-3.5, `docs/research/prior-art-and-data-sources.md` 3-4, `docs/research/darkest-format.md`, ADR 0001.
Tags: **[data]** value read from the install files at run time; **[wiki]** number paraphrased from darkestdungeon.wiki.gg (CC BY-NC-SA; Combat Mechanics, Stress and Death's Door pages, read 2026-12-10 via stored copies), used only as a configurable fallback; **[unverified]** our reading, to be checked against the real game; **[design]** our own choice.
Third-party simulators (rl-sim, dd-overlay, DD-Steward) were used for ideas only; no code was copied.

## 1. Goals and non-goals
- Fast and deterministic: same seed, same scenario, same actions -> bit-identical states, on any thread count.
- Zero heap allocation inside `step()`; the whole battle state is a `Copy` value, so search and rollouts clone it with a memcpy.
- Every number comes from `dd-data` tables or from `SimConfig` (all fallbacks named, documented and overridable). Nothing about a real fight is guessed: mechanics the sim cannot model make a scenario **unsupported** (excluded by default), never silently approximated.
- Not in v0: dungeon/expedition layer, town, afflicted-hero autonomy, DLC mechanics (modes, Crimson Curse, Shambler etc.), trinkets and quirks, torchlight modifiers, surprise, captures, stealth, shuffles.

## 2. State layout (`state.rs`)
- One `BattleState` per env, `#[derive(Clone, Copy, PartialEq)]`, fixed-size arrays only (a few KB; size reported by a test, not tuned yet).
- 8 slots: 0-3 heroes, 4-7 monsters. A slot is a unit identity, not a rank. Each side keeps a **lineup** `line[side]: [u8; 4]` (slots front to back) plus `line_len`; ranks are derived from the lineup and unit sizes, so size-2 monsters occupy two ranks naturally and moves are swaps in the lineup.
- Struct-of-arrays per slot: `class`, `hp`, `max_hp`, `stress`, `flags` (bitset: occupied, hero, corpse, stunned, death's door, DD recovery, heart-attack recovery, afflicted, virtuous), `size`, `stats` (acc/crit/dodge/prot/spd/damage range/resistances baked at spawn from class + equipment level), `mark_rounds`, `guard_by`/`guard_rounds`, `riposte_rounds`, `miss_streak`, fixed DoT stacks (`[Dot; 4]` bleed and blight), fixed buffs (`[BuffInst; 8]`), hero skill loadout (`[u16; 4]` skill indices) and per-battle use counters, monster cooldowns.
- Turn bookkeeping: `round`, initiative `queue: [u8; 16]`, `queue_len`, `queue_pos`, `actor` (hero awaiting a decision), `outcome` (Ongoing/Victory/Defeat/Retreat/Truncated).
- RNG streams live inside the state (section 3), so a copied state continues the same random future; rollouts that want fresh randomness call `reseed`.
- Content tables (`content.rs`) are built once: skills, effects, buffs, hero classes, monsters, monster brains, rules -> flat `Vec`s indexed by small integer IDs. Strings exist only at load time and in reports.

## 3. RNG (`rng.rs`)
- PCG32 (XSH-RR 64/32, the generator behind `rand_pcg::Pcg32`; checked against the reference output for seed 42 / stream 54). Written in-crate (20 lines) so the output can never change with a dependency update.
- Three streams per env, each with its own state and PCG stream id: `init` (initiative), `brain` (monster skill/target choice), `combat` (all other rolls). Seeds: `splitmix64` of (run seed, env index, episode, stream purpose). Separate streams keep paired comparisons tight: a different hero action does not shift initiative rolls of later rounds as long as the same units are alive (training-speedup 3.13).
- Consumption rules (documented contract for log replay):
  1. Every probabilistic check draws exactly **one** `u32`, even when its probability is 0 or 1. Integer ranges use one draw with multiply-shift (`(x * n) >> 32`, bias below n/2^32, accepted [design]). So the number of draws depends only on the control flow.
  2. Round start: one `init` draw per queued turn, in slot order 0..8.
  3. Monster turn: one `brain` draw for the skill, one for the target.
  4. Per attack target, in rank order (`combat`): hit; if hit: crit (if the skill can crit), damage (if the range is not empty); deathblow (if the target was at Death's Door and took damage); per crit stress check (target, then companions in slot order); then per effect: one application draw.
  5. Heals: crit draw is not taken (heal crits missing), one amount draw. Retreat: one draw. Stress resolve check: one draw. DoT on a hero at Death's Door: one deathblow draw.

## 4. Turn, initiative and round order (`sim.rs`)
- Round start: every living non-corpse unit gets `number_of_turns_per_round` [data] queue entries (default 1); each entry rolls `SPD + 1..=die` with `die = 8` [wiki]. Sort: higher roll first; ties: heroes before monsters, then lower rank first [wiki], then slot (stable).
- Turn start: DoT ticks (bleed then blight, sum of stacks, ignore PROT [wiki]); deaths are processed; then stun: a stunned unit loses the turn and the stun is cleared [wiki: one-turn stun; stun-recovery buff missing].
- Hero turn: the env stops and waits for an action (decision point). Monster turn: the data brain picks a skill and target and resolves it, then the loop continues. Durations (buffs, marks, guard, riposte, DoT stacks) tick down at the end of the unit's own turn [unverified].
- End: Victory when no non-corpse monster remains, Defeat when no hero remains, Retreat on a successful retreat, Truncated after `max_rounds` (default 50 [design]; truncation is not a terminal state for value bootstrapping).

## 5. Skill resolution
- Launch: performer rank in the skill's `.launch` set [data]. Targets: `.target` ranks on the enemy side, `@` own side, `~` all listed ranks, empty = self [data; prefix meaning unverified, see darkest-format.md]. A size-2 unit is hit at most once per area attack [wiki]. `?` targets are unsupported.
- Guard: a single-target attack on a guarded unit hits the guard instead unless the skill ignores guard [data flag; redirect rule unverified].
- Hit: `p = clamp(acc - dodge + hidden_bonus + miss_streak_bonus, hit_floor, hit_ceiling)`; acc = skill `.atk` + weapon `.atk` + buffs; hidden bonus 5 points [wiki], streak bonus per consecutive miss after the first from `consecutive_miss_reduction_acc_buff` [data, wiki gives 4 points], floor 5% [wiki], ceiling 100%. Heals and own-side skills never miss.
- Crit: `p = skill crit + weapon crit + buffs` (only if `.is_crit_valid` is not false). Crit damage = max damage x crit multiplier (first entry of the player/monster crit table [data], fallback 1.5 [wiki]); crits ignore the roll.
- Damage: heroes roll the weapon range [data] then scale by `1 + skill .dmg` and buffs; monsters roll the skill range [data]. Then `x (1 - min(prot, prot_cap))` with cap 80% [wiki]; rounding to nearest, at least 1 on a damaging hit [unverified].
- Death's Door (heroes): damage to 0 HP enters DD (stat penalties from the class `deaths_door .buffs` [data], fallback penalties [wiki]); any damage while at DD rolls the deathblow test with the class `death_blow` resistance [data] capped at 87% [wiki]; failure kills. Healing at least 1 HP leaves DD and sets DD recovery (recovery buffs [data]).
- Monsters at 0 HP die; if `death_class` names a monster in the content, a corpse of that class takes the slot and ranks [data]; corpses have no turns, can be hit, and do not block Victory.
- Effects (`effects.darkest` [data]), applied to targets on hit (or on miss if `.on_miss`), performer effects always: stun, bleed (`dotBleed`), blight (`dotPoison`), push/pull (lineup steps), mark (`tag`), guard, riposte, heal, stress, stress heal, buffs (`buff_ids` -> `shared/buffs` stat adds for acc/dodge/prot/spd/crit/damage), simple summons. Chance = `.chance` - target resistance (stun, bleed, blight, move, debuff) [data; subtraction rule unverified]. A unit killed by the hit (removed or turned into a corpse) takes no on-hit effects [unverified]. Any other effect key makes the skill unsupported.
- Riposte: a riposting unit attacked by a skill that can be riposted counter-attacks the attacker with its class riposte skill after the attack [data skill, trigger rule unverified].
- Moves: hero move skill `.move back forward` [data; order unverified], skill self-moves, push/pull and move resistance; a step swaps with the neighbour in the lineup.
- Stress (heroes): effect stress and heals [data], monster crit stress and hero crit relief (`monster_crit`/`player_crit` [data]), killing-blow relief, DD and death witness stress, passed-turn stress (`rules.json` scalars [data]; a missing key disables that rule and is reported). Stress multiplier from buffs and DD [data/wiki fallback]. At 100 [wiki] a resolve check: virtue with `virtue_chance` (fallback 25% [unverified]) resets stress to 45 [wiki], else afflicted (flag only). At 200 [wiki]: heart attack -> DD, or death if already at DD; stress set to `heart_attack_stress` (100 [unverified]).
- Monster brain [data]: skill weights from `specific_skill`/`random_skill` desire `base_chance` among usable skills (launchable, has a target, off cooldown from `skill_cooldowns`); target weights from `random_target` (all) plus `marked_target` (marked only). Other desire kinds are ignored and reported as approximated.

## 6. Actions, masking and the `enforce_legal` contract (`action.rs`)
- Fixed action space of 22: `skill slot (4) x target rank (4)` = 0..16, `move to rank 1-4` = 16..20, `pass` = 20, `retreat` = 21. Area and self skills use target index 0 only. The mask is a `u32` bitset computed without allocation.
- `pass` is legal whenever a hero is acting, so the mask is never empty while the party is alive and the fight is ongoing (property test).
- `to_core_action` maps an index to a `dd_core::Action` (`skill{id,target}`, `move{target}`, `pass`, `retreat`; target 0 = area/self). `legal_core_actions` is built from the same mask, so a Brain ranked over core actions and filtered by `dd_core::enforce_legal` keeps exactly the masked actions (test). One legality function serves sim, trainer and (later) the shipped exe.

## 7. Observation and reward hooks (`obs.rs`, `reward.rs`)
- `ObsEncoder` trait: `dim()` and `encode(&Content, &BattleState, &mut [f32])` into a caller-owned slice (batch buffer row). `BasicEncoder` v0: per slot 24 features (present, hero, corpse, rank one-hot, size, hp ratio, stress, DD, stun, mark, guard, riposte, bleed/blight per round, acc/dodge/prot/spd scaled), class index as a float id for embedding lookup, round, current actor one-hot, plus per-action consequence features (hit chance, expected damage / target HP, kill chance) from `preview()`, an exact closed form (no sampling).
- `RewardFn` trait: `reward(prev, next, &Content) -> f32`. `DefaultReward`: terminal +1 win / -1 defeat / configurable retreat value, plus potential-based shaping `gamma * Phi(next) - Phi(prev)` with Phi = weighted hero HP fraction - enemy HP fraction - stress/200 - DD count (weights configurable, default small).

## 8. Scenarios (`scenario.rs`)
- `Scenario { heroes: [HeroSpec], monsters: [monster ids front to back], max_rounds }`; `HeroSpec { class, weapon_level, armour_level, skills: [(id, level); <=4], hp, stress }`.
- `compile(&Content, &Scenario, strict)` -> `CompiledScenario` (a template `BattleState`) plus a `ScenarioReport` listing unsupported and approximated mechanics. Unknown ids or missing stats are errors (never defaulted). Strict mode (default) rejects unsupported scenarios.
- `Content::from_game_data(&GameData, &SimConfig)` compiles the real install; `Content::synthetic()` is a small invented set (ids `syn_*`, invented numbers) for tests when no install is present. The `dd-data` test fixture install is also compiled in tests.

## 9. Batch API (`batch.rs`)
- `BatchEnv` owns N `BattleState`s, a flat `obs: [N x dim] f32`, `masks: [N] u32`, `rewards`, `dones`, `outcomes`. `step(&actions)` runs Rayon `par_iter_mut` over (state, obs row, ...) zipped chunks; each env auto-resets on done with episode counter + 1 (new seed from section 3). Results are identical for any thread count because each env only touches its own state and buffer row (test with 1 vs 4 threads).
- Single-env API: `Env::reset`, `Env::step(action) -> StepResult { reward, done, truncated, outcome }`, `mask()`, `preview()`, plus a `ScriptedPolicy` (best expected damage, heal low allies, else pass) and a uniform random legal policy for tests.

## 10. Tests and benchmarks
- Unit tests next to the code; integration tests in `crates/dd-sim/tests`: determinism (same seed same trace; batch 1 vs 4 threads), property tests over many seeds with random legal play (HP within `[0, max_hp]`, stress within `[0, 200]`, lineup consistent with occupied slots and ranks <= 4, turn queue only names units that existed at round start, mask non-empty while ongoing, every episode ends within `max_rounds`), no-allocation check with a counting global allocator, GameData fixture compile.
- Microbench: `examples/sim_throughput.rs` (random legal policy, steps/s). Not run by us; for the user's PC (B1/B2 in training-speedup.md).

## 11. Fidelity ledger
Status: **M** modelled from data, **A** approximated (rule or fallback value we chose), **X** missing. Confidence: H/M/L that v0 matches the game. Validation (roadmap S, B8) closes rows by mechanic-level checks against real logs or the debug channel.

| Mechanic | Status | Conf. | Source / config | Validation note |
|---|---|---|---|---|
| Hero stats from class + weapon/armour level | M | M | [data] weapon/armour rows | check vs hero screen |
| Monster stats, skills | M | M | [data] | |
| Launch/target ranks, `@`, `~` | M | M | [data], prefix meaning [unverified] | |
| `?` random target skills | X | - | scenario unsupported | |
| Initiative SPD + 1..8, tie rules | M | M | [wiki] `initiative_die` | debug-channel initiative rolls |
| Multi-turn monsters | A | M | [data] turns per round, each entry rolls | |
| Bonus initiative desires | X | - | ignored, reported | |
| Hit = acc - dodge + 5, floor 5%, ceiling 100% | A | M | [wiki] config | hit-rate oracle |
| Consecutive-miss accuracy bonus | M | L | [data] rules key | |
| Crit chance, crit = max x multiplier | M | M | [data] crit table, [wiki] fallback | |
| Damage roll, skill dmg modifier, rounding | A | L | rounding [unverified] | damage histogram oracle |
| PROT reduction, 80% cap | M | M | [wiki] `prot_cap` | |
| Death's Door, deathblow, 87% cap | M | M | [data] resist and DD buffs, [wiki] fallback | |
| DD recovery / heart-attack recovery debuffs | A | L | [data] buff ids if present | |
| Corpses | A | L | [data] `death_class`; corpse HP = class HP | |
| Stun (one lost turn) | M | M | [data] | |
| Stun recovery buff | X | - | `stun_recovery_buffs` not applied | |
| Bleed/blight stacks, tick at turn start, ignore PROT | A | M | [data] amounts, [wiki] timing | |
| DoT deathblow on DD heroes | A | L | [unverified] | |
| Push/pull/self-move, move resist | A | M | [data]; lineup swap [design] | |
| Size-2 units in moves | A | L | block moves [design] | |
| Mark (tag) | M | M | [data] duration; marked bonuses missing | |
| Skill bonuses vs marked/stunned/type | X | - | conditional effects unsupported | |
| Guard redirect | A | M | [data]; redirect rule [unverified] | |
| Riposte | A | L | [data] riposte skill; trigger [unverified] | |
| Buffs/debuffs (acc, dodge, prot, spd, crit, dmg, stress) | A | M | [data] `shared/buffs`; other stat types ignored, reported | |
| Effect chance minus resistance | A | M | [unverified] rule | effect-rate oracle |
| Heal, heal crits | A | M | heal [data]; heal crits X | |
| Stress damage/heal effects | M | M | [data] | |
| Crit stress (monster crit, hero crit relief) | M | M | [data] `monster_crit`/`player_crit` | |
| Kill/DD/death witness stress, passed-turn stress | M | L | [data] rules keys; missing key disables | |
| Resolve check at 100, virtue chance | A | L | [wiki] threshold, virtue 25% [unverified] | |
| Affliction behaviour (random acts, party stress) | X | - | afflicted flag only | |
| Heart attack at 200 | A | M | [wiki], reset value [unverified] | |
| Monster brain skill/target choice | A | M | [data] specific/random skill, random/marked target | chi-square vs logs |
| Other desire kinds, cooldown semantics | A/X | L | ignored or simplified, reported | |
| Summons | A | L | [data] first listed monster at back if room | |
| Retreat | A | L | success chance config [unverified] | |
| Stall penalty, surprise, torchlight, trinkets, quirks, camping buffs | X | - | | |
| Stealth, shuffles, captures, life link, modes, DLC mechanics | X | - | scenario unsupported | |
| Battle RNG equality with the game | X | - | own PCG, not the game's generator (by design) | distributions only |
