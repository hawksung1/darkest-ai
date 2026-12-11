# `dd-sim` design (v0)

Date: 2026-12-10 (revised the same day after the QA review `docs/reviews/2026-12-10-sim-data-save-review.md`: B-1, M-1 to M-4, M-6, M-12, dd-brain requests; revised 2026-12-11 for real first-dungeon fights: section 5.1, ledger, 11.1). Status: v0 implemented in `crates/dd-sim`; numbers below are rules of the code, not measurements.
Scope: one DD1 combat (one fight = one episode), base-game mechanics only, driven by `dd-data` tables at run time. Inputs: `docs/research/training-speedup.md` 3.1-3.5, `docs/research/prior-art-and-data-sources.md` 3-4, `docs/research/darkest-format.md`, ADR 0001.
Tags: **[data]** value read from the install files at run time; **[wiki]** number paraphrased from darkestdungeon.wiki.gg (CC BY-NC-SA; pages listed in section 12 with what each says), used only as a configurable fallback; **[unverified]** our reading or a single community claim, to be checked against the real game; **[design]** our own choice. Section 12 lists every source by id (S1...).
Third-party simulators (rl-sim, dd-overlay, DD-Steward) were used for ideas only; no code was copied.

## 1. Goals and non-goals
- Fast and deterministic: same seed, same scenario, same actions -> bit-identical states, on any thread count.
- Zero heap allocation inside `step()`; the whole battle state is a `Copy` value, so search and rollouts clone it with a memcpy.
- Every number comes from `dd-data` tables or from `SimConfig` (all fallbacks named, documented and overridable). Nothing about a real fight is guessed: mechanics the sim cannot model make a scenario **unsupported** (excluded by default), never silently approximated.
- Not in v0: dungeon/expedition layer, town, afflicted-hero autonomy, DLC mechanics (modes, Crimson Curse, Shambler etc.), trinkets and quirks (diseases caught in the fight are modelled since 2026-12-11), torchlight band modifiers (torch level changes are modelled), surprise, captures, stealth, shuffles.

## 2. State layout (`state.rs`)
- One `BattleState` per env, `#[derive(Clone, Copy, PartialEq)]`, fixed-size arrays only (a few KB; size reported by a test, not tuned yet).
- 8 slots: 0-3 heroes, 4-7 monsters. A slot is a unit identity, not a rank. Each side keeps a **lineup** `line[side]: [u8; 4]` (slots front to back) plus `line_len`; ranks are derived from the lineup and unit sizes, so size-2 monsters occupy two ranks naturally and moves are swaps in the lineup.
- Struct-of-arrays per slot: `class`, `hp`, `max_hp`, `stress`, `flags` (bitset: occupied, hero, corpse, stunned, death's door, DD recovery, heart-attack recovery, afflicted, virtuous), `size`, `stats` (acc/crit/dodge/prot/spd/damage range/resistances baked at spawn from class + equipment level), `mark_rounds`, `guard_by`/`guard_rounds`, `riposte_rounds`, `miss_streak`, fixed DoT stacks (`[Dot; 4]` bleed, blight and horror), fixed buffs (`[BuffInst; 12]`, each with an optional stress threshold), hero skill loadout (`[u16; 4]` skill indices) and per-battle use counters, monster cooldowns.
- Turn bookkeeping: `round`, initiative `queue: [u8; 16]`, `queue_len`, `queue_pos`, `actor` (hero awaiting a decision), `outcome` (Ongoing/Victory/Defeat/Retreat/Truncated), `retreat_allowed` (scenario flag, section 6), `torch` (0-100 or unknown, section 5.1).
- RNG streams live inside the state (section 3), so a copied state continues the same random future; rollouts that want fresh randomness call `reseed`.
- Content tables (`content.rs`) are built once: skills, effects, buffs, hero classes, monsters, monster brains, rules -> flat `Vec`s indexed by small integer IDs. Strings exist only at load time and in reports.

## 3. RNG (`rng.rs`)
- PCG32 (XSH-RR 64/32, the generator behind `rand_pcg::Pcg32`; checked against the reference output for seed 42 / stream 54). Written in-crate (20 lines) so the output can never change with a dependency update.
- Three streams per env, each with its own state and PCG stream id: `init` (initiative), `brain` (monster skill/target choice), `combat` (all other rolls). Seeds: `splitmix64` of (run seed, env index, episode, stream purpose). Separate streams keep paired comparisons tight: a different hero action does not shift initiative rolls of later rounds as long as the same units are alive (training-speedup 3.13).
- Consumption rules (documented contract for log replay):
  1. Every probabilistic check draws exactly **one** `u32`, even when its probability is 0 or 1. Integer ranges use one draw with multiply-shift (`(x * n) >> 32`, bias below n/2^32, accepted [design]). So the number of draws depends only on the control flow.
  2. Round start: one `init` draw per queued turn, in slot order 0..8.
  3. Monster turn: one `brain` draw for the skill, one for the target.
  4. Per attack target, in target order (`combat`); the skill stops early if its performer died (killed by a riposte):
     - hit draw;
     - on a miss: the riposte sub-attack if one triggers (section 5; it draws like an attack, rule 4, recursively once), then per on-miss effect (performer alive): one application draw;
     - on a hit: crit (if the skill can crit), damage (if the base range is not empty), deathblow (target at Death's Door), killing-blow relief (killer is a hero, monster died or became a corpse), Death's Door self then companion stress (target entered DD), death party stress (target died), crit stress: hero crit = performer relief then companions in slot order, monster crit on a hero = target then companions; then the riposte sub-attack if one triggers; then per on-hit effect (target not killed, performer alive): one application draw.
  5. After all targets: per performer effect (performer alive): one application draw. Non-attack skills: per target one heal-amount draw (if the skill heals; heal crits missing), then per target effect one application draw.
  6. Any stress gain that crosses 100 makes one resolve draw inside `add_stress` (wherever it happens above). Retreat: one draw. DoT on a hero at Death's Door: one deathblow draw. Effect ops (stress, heal) inside an application draw no extra numbers except the resolve draw and, after a heart attack, the Death's Door or death stress checks of rule 4. Virtue party relief and the virtue break draw nothing.
  7. (2026-12-11) Conditional attack bonuses draw nothing. A single-target monster skill with extra targets draws once for the extra-target chance right after the target list is built, then once per extra target (uniform among the other units on its target ranks), before rule 4. Global (torch) effects make one application draw each, after the performer effects. A weighted summon table and `.disease any` each draw one more number after a successful application draw. Horror ticks draw nothing except resolve draws.

## 4. Turn, initiative and round order (`sim.rs`)
- Round start: every living non-corpse unit gets `number_of_turns_per_round` [data] queue entries (absent or outside 1-4 = unsupported); each entry rolls `SPD + 1..=die` with `die = 8` [S6, S8: medium confidence]. Sort: higher roll first; ties: heroes before monsters, then lower rank first, then slot (stable) [unverified: no source; S8 suggests a coin flip]. A scenario whose worst-case turn count exceeds the 16-entry queue is unsupported.
- Turn start: DoT ticks (bleed then blight, sum of stacks, ignore PROT [S3]); deaths are processed; then durations of the unit tick (below); then stun: a stunned unit loses the turn and the stun is cleared [S5: one-turn stun; stun-recovery buff missing].
- Hero turn: the env stops and waits for an action (decision point). Monster turn: the data brain picks a skill and target and resolves it, then the loop continues.
- Durations (buffs, mark, riposte, and the guards a unit gives) count down once per turn of their owner, at the **start** of that turn, before it acts (`SimRules::duration_tick = TurnStart`) [unverified: one community report, S10, says the game does this; a 3-round self-buff then covers two of the unit's own actions and an enemy debuff two of the enemy's]. An effect a unit applies on its own turn therefore always lasts until its next turn (a duration-1 guard or riposte covers the enemies' turns in between). The v0 rule (tick at the end of the owner's turn, which made self-applied durations lose a tick in the same turn, review M-3) stays available as `DurationTick::TurnEnd` for the oracle comparison. DoT stacks tick with the DoT damage.
- End: Victory when no non-corpse monster remains, Defeat when no hero remains, Retreat on a successful retreat, Truncated after `max_rounds` (default 50 [design]; truncation is not a terminal state for value bootstrapping).

## 5. Skill resolution
- Launch: performer rank in the skill's `.launch` set [data]. Targets: `.target` ranks on the enemy side, `@` own side, `~` all listed ranks, empty = self [data; prefix meaning unverified, see darkest-format.md]. A size-2 unit is hit at most once per area attack [wiki]. `?` targets are unsupported.
- Guard: a single-target attack on a guarded unit hits the guard instead unless the skill ignores guard [data flag; redirect rule unverified].
- Hit: `p = clamp(acc - dodge + hidden_bonus + miss_streak_bonus, hit_floor, hit_ceiling)`; acc = skill `.atk` + weapon `.atk` + buffs; hidden bonus 5 points and ceiling 100% [S9: the displayed chance caps at 95% but rolls of 96-100 always hit; community, disputed for old versions], streak bonus per consecutive miss after the first from `consecutive_miss_reduction_acc_buff` [data], floor 5% [S5]. Heals and own-side skills never miss.
- Crit: `p = skill crit + weapon crit + buffs` (only if `.is_crit_valid` is not false). Crit damage = max damage x crit multiplier (first entry of the player/monster crit table [data], fallback 1.5 [wiki]); crits ignore the roll.
- Damage: heroes roll the weapon range [data] then scale by `1 + skill .dmg` and buffs; monsters roll the skill range [data]. Then `x (1 - min(prot, prot_cap))` with cap 80% [unverified: S5 only hints at it]. Rounding is a switch, `SimRules::damage_rounding` = `Nearest` (default, v0) or `Floor`, with `min_damage` (default 1) [unverified: S6 says the PROT reduction rounds down and a hit can reach 0, but S6 is a single guide that also misstates the heart attack (it says the hero dies), so the default is not changed; the damage-histogram oracle sets both].
- Death's Door (heroes): damage to 0 HP enters DD (stat penalties from the class `deaths_door .buffs` [data], fallback penalties [wiki]); any damage while at DD rolls the deathblow test with the class `death_blow` resistance [data] capped at 87% [wiki]; failure kills. Healing at least 1 HP leaves DD and sets DD recovery (recovery buffs [data]).
- Monsters at 0 HP die; if `death_class` names a monster in the content, a corpse of that class takes the slot and ranks [data]; corpses have no turns, can be hit, and do not block Victory.
- Effects (`effects.darkest` [data]), applied to targets on hit (or on miss if `.on_miss`), performer effects after all targets while the performer lives: stun, bleed (`dotBleed`), blight (`dotPoison`), push/pull (lineup steps, 0-3), mark (`tag`), guard, riposte, heal, stress, stress heal, buffs (`buff_ids` -> `shared/buffs` stat adds for acc/dodge/prot/spd/crit/damage), simple summons. Chance = `.chance` - target resistance (stun, bleed, blight, move, debuff) [data; subtraction rule unverified]. A unit killed by the hit (removed or turned into a corpse) takes no on-hit effects [unverified]. Any other effect key makes the skill unsupported.
- No silent defaults (review M-4, CLAUDE.md rule 3): an effect without `.chance`, an amount key (`dotBleed`, `dotPoison`, `push`, `pull`, `heal`, `stress`, `healstress`) without an integer value, a `.duration` outside 0-254, a missing `.duration` on a bleed/blight/mark/guard/riposte/buff, or a `buff_duration_type` other than `round` is unsupported. Summons: exactly one monster id and `.summon_count 1` are modelled (spawn at the back if there is room); any other count, a missing count, `summon_ranks`, `summon_chances` or `summon_limits` is unsupported. Monster stats without `.def`/`.prot`/`.spd` or a resistance key, brain desires without `base_chance`, cooldowns without an amount in 0-255, an unknown `death_class`, and hero resistance keys that are absent are unsupported; a hero weapon/armour level with an absent number is `MissingData`. Neutral absent values that cannot disable a mechanic (riposte `.dmg`/`.crit`, a monster attack's `.crit`, `.size`) are reported as approximated.
- Riposte [S4]: a unit with riposte up counter-attacks with its riposte skill when an opponent's damaging, riposte-able attack targets it, also when the attack missed; never while stunned; never against a skill whose damage range is empty (pure debuffs, stuns). The counter resolves right after the attack's hit/damage/crit-stress and **before** its on-hit effects, so a stun from the same attack does not stop it, and an attacker killed by the counter applies no on-hit effects and stops the skill [S4 says a killing riposte stops the effects; the order for stuns is inferred from that, unverified]. Monster riposte skills are unsupported (their `.dmg` is a percent modifier and monsters have no weapon range).
- Moves: hero move skill `.move back forward` [data; order unverified], skill self-moves, push/pull and move resistance; a step swaps with the neighbour in the lineup.
- Stress (heroes): effect stress and heals [data], monster crit stress and hero crit relief (`monster_crit`/`player_crit` [data]), killing-blow relief, DD and death witness stress, passed-turn stress (`rules.json` scalars [data]; a missing key disables that rule, is listed in `ContentReport::missing_rules` and makes every strict scenario unsupported unless the key is in `Content::allowed_missing_rules`, review B-1). Stress multiplier from buffs and DD [data/wiki fallback]. At 100 [S2, S11] a resolve check: virtue with `virtue_chance` 25% [S2; level gap and trinket modifiers missing] sets stress to 45 [S2] and gives every other hero `virtue_party_relief` 6 stress relief [S11; S2 says only "a small amount"], else afflicted (flag only). At 200 [S1, S11]: a **virtuous** hero loses the virtue and drops to `virtue_break_stress` 0 instead [S2, S11]; any other hero has a heart attack -> DD, or death if already at DD, and stress is set to `heart_attack_stress` 150 [unverified: one Steam comment, S12; no `rules.json` key known]. Every scenario report lists that fallback as approximated.
- Monster brain [data]: skill weights from `specific_skill`/`random_skill` desire `base_chance` among usable skills (launchable, has a target, off cooldown from `skill_cooldowns`); target weights from `random_target` (all) plus `marked_target` (marked only). Other desire kinds are ignored and reported as approximated.

### 5.1 Mechanics added for real first-dungeon fights (2026-12-11)
Each was checked against the install's effect, buff and quirk files first (copies outside the repo), then against public sources (section 12); every number is read from the data. Switches are `SimRules` fields; each switch off restores the v0 strict rejection.
- **Conditional attack bonuses** [data shape; timing unverified]: an effect on the performer with `combat_stat_buff` and a `keyStatus` (`tagged`, `poisoned`, `bleeding`, `stunned`) or `monsterType` (an `enemy_type` id) condition is not a lasting buff. Its stat keys add to the accuracy, crit and damage multipliers of the attack itself when the attacked unit meets the condition at resolution (Smite +15% vs Unholy, Pistol Shot +25% vs Marked, monster "Damage Marked Target" +100%; the per-level numbers in the data match the wiki skill tables, S14, S15). The data's `.duration` on such effects (Sniper Damage) is ignored. Only this shape is accepted: a condition on anything else, a chance below 100%, or an unknown status is unsupported. Heroes match no `monsterType` [unverified].
- **Stat keys on effects** [data]: `attack_rating_add`, `defense_rating_add`, `protection_rating_add`, `crit_chance_add` (percent), `speed_rating_add` (points), `damage_low/high_multiply` become `Op::Buff` with the effect's duration; `buff_type crit_received_chance` (crit chance of attacks against the unit) and `hp_heal_received_percent` (heal multiplier) with `buff_amount`. Buff-library stats now also map `resistance/{stun,poison,bleed,debuff,move,death_blow,disease}`, `hp_heal_received_percent`, `resolve_check_percent` (virtue chance, added [unverified]), and the rule `stress_above` (active while stress is above `rule_data.float`).
- **Absent `.duration` on stat buffs**: `default_buff_duration = Some(3)` [wiki S13]; reported as approximated per effect. Bleed, blight, horror, mark, guard and riposte still need a duration. **`.duration -1`** on buffs lasts the battle (`negative_duration_is_battle`, S16: the Madman's debuff stays until the next camp); on other ops it is unsupported.
- **Absent `.chance`**: `absent_effect_chance = Some(1.0)` [data convention: the 12 base-game effects without a chance are guards, curio buffs and a curio heal; S13 lists hero guards with a duration and no chance]; reported as approximated.
- **Torch** [data amounts]: `.target "global"` effects with `torch_increase`/`torch_decrease` change `BattleState::torch` (0-100, clamped; unknown stays unknown) once per skill use. `Scenario::torch` gives the starting level. The light-band combat modifiers are **not** modelled: the install has no table for them (only `lightabove`/`lightbelow` rules on trinket and quirk buffs and a light-loss table for corridors), and the public sources give only directions, not numbers (S19, S20); every scenario report lists this as approximated. Any other global effect is unsupported.
- **Horror** (`dotStress`) [data amounts]: stacks like DoTs, ticks stress on heroes at turn start with bleed/blight [timing unverified]; no resistance roll; not removed by `cure`.
- **Life link** (`life_link .base_class`, a monster family = `monsters/<family>/` folder): when a unit of the base family dies and none of that family is left active, every active unit linked to it is removed (no corpse, no killing-blow relief) [S17 for the Necromancer's skeletons; other bosses and the no-corpse detail unverified]. The report lists the link as approximated only when the base family can be in the fight (listed or summoned); otherwise it never triggers. `life_link = false` makes such fights unsupported.
- **Diseases** (`.disease any` or an id) [data: quirk library `is_disease`, `random_chance`, buffs]: chance minus the hero's disease resistance (class `resistances .disease` plus buffs); `any` draws one disease weighted by `random_chance` [unverified]; its buffs last the battle; a max-HP multiplier scales max HP at once and caps HP [unverified]; camp-only and food buffs are dropped (no meaning inside one fight) [design]; any other unmodelled buff makes the disease, and so `any`, unsupported. Monsters never catch one. Quirk count limits are not modelled.
- **Weighted summons**: `summon_monsters a b .summon_chances wa wb` = one monster drawn by relative weight (data values such as `1.0 2.0`, `3.0 2.0 2.0`); a single monster needs weight 1.0. `summon_count` other than 1, `summon_ranks`, `summon_limits`, `summon_does_roll_initiatives` stay unsupported. `summon_can_spawn_loot` is ignored (loot).
- **Extra targets** (monster skills, `extra_targets_count` / `extra_targets_chance`) [unverified reading]: with that chance, that many more units on the skill's target ranks, chosen uniformly, are also attacked.
- **Other effect keys**: `kill` (the unit dies; a monster leaves its corpse class if any), `untag`, `clearguarding`/`clearguarded` (clear guards given and received), and benign `has_description` (UI), `crit_doesnt_apply_to_roll` (the sim adds no crit bonus to effect rolls at all, ledger).
- Limits raised: 8 operations per effect, 12 buffs per unit (a full list replaces the timed buff closest to expiry, never a battle-long one first).

## 6. Actions, masking and the `enforce_legal` contract (`action.rs`)
- Fixed action space of 22: `skill slot (4) x target rank (4)` = 0..16, `move to rank 1-4` = 16..20, `pass` = 20, `retreat` = 21. Area and self skills use target index 0 only. The mask is a `u32` bitset computed without allocation.
- `pass` is legal whenever a hero is acting, so the mask is never empty while the party is alive and the fight is ongoing (property test).
- D-032 amendment (review M-12): `retreat` is legal only when both the global `SimRules::allow_retreat` and the scenario flag `Scenario::allow_retreat` (copied into `BattleState::retreat_allowed`) are set, so fights that forbid retreat [unverified which ones] are expressed per fight. There is **no combat-item action** in v0 (food, bandages, torches and other inventory use in combat are an explicit non-goal; the combat layer has no inventory). Migration plan: item actions will be appended after index 21 (`22..22+K`), which changes the policy head's output width, so checkpoints trained on 22 actions need a head resize (new logits initialised to a large negative bias) or retraining. A size-2 monster maps to two target indices on purpose (either rank aims at it).
- `to_core_action` maps an index to a `dd_core::Action` (`skill{id,target}`, `move{target}`, `pass`, `retreat`; target 0 = area/self). `legal_core_actions` is built from the same mask, so a Brain ranked over core actions and filtered by `dd_core::enforce_legal` keeps exactly the masked actions (test). One legality function serves sim, trainer and (later) the shipped exe.

## 7. Observation and reward hooks (`obs.rs`, `reward.rs`)
- `ObsEncoder` trait: `dim()` and `encode(&Content, &BattleState, &mut [f32])` into a caller-owned slice (batch buffer row). `BasicEncoder` v0: per slot 24 features (present, hero, corpse, rank one-hot, size, hp ratio, stress, DD, stun, mark, guard, riposte, bleed/blight per round, acc/dodge/prot/spd scaled), class index as a float id for embedding lookup, round, current actor one-hot, plus per-action consequence features (hit chance, expected damage / target HP, kill chance) from `preview()`, an exact closed form (no sampling).
- `RewardFn` trait: `reward(prev, next, &Content) -> f32`. `DefaultReward`: terminal +1 win / -1 defeat / configurable retreat value, plus potential-based shaping `gamma * Phi(next) - Phi(prev)` with Phi = weighted hero HP fraction - enemy HP fraction - stress/200 - DD count (weights configurable, default small).

## 8. Scenarios (`scenario.rs`)
- `Scenario { heroes: [HeroSpec], monsters: [monster ids front to back], max_rounds }`; `HeroSpec { class, weapon_level, armour_level, skills: [(id, level); <=4], hp, stress }`.
- `Scenario` also carries `allow_retreat` (section 6) and `torch: Option<u8>` (start level, section 5.1). The report also lists life links that can trigger in the fight and, for every fight, the missing torchlight band modifiers.
- `compile(&Content, &Scenario, strict)` -> `CompiledScenario` (a template `BattleState`) plus a `ScenarioReport` listing unsupported and approximated mechanics. Unknown ids or missing stats are errors (never defaulted); a round cap above `u16::MAX - 256` is `BadShape`. Strict mode (default) rejects unsupported scenarios. The report covers everything that can enter the fight (review B-1): the listed monsters with all their skills and riposte skill, every monster reachable through summon effects (transitively, prefixed `summoned`), the HP of summoned and corpse classes, hero skills that would summon (unsupported), the initiative queue capacity, missing `rules.json` keys (unsupported unless allow-listed) and fallback numbers (`ContentReport::fallback_rules`, approximated).
- `Content::from_game_data(&GameData, &SimConfig)` compiles the real install; `Content::synthetic()` is a small invented set (ids `syn_*`, invented numbers) for tests when no install is present. The `dd-data` test fixture install is also compiled in tests.

## 9. Batch API (`batch.rs`)
- `BatchEnv` owns N `BattleState`s, a flat `obs: [N x dim] f32`, `masks: [N] u32`, `rewards`, `dones`, `outcomes`. `step(&actions)` runs Rayon `par_iter_mut` over (state, obs row, ...) zipped chunks; each env auto-resets on done with episode counter + 1 (new seed from section 3). Results are identical for any thread count because each env only touches its own state and buffer row (test with 1 vs 4 threads).
- For dd-brain (`docs/design/dd-brain.md` 7): `final_obs` (same shape as `obs`) holds, for every env whose last step ended an episode, the observation of the final state before the auto-reset, so truncated episodes can be bootstrapped from the true last state. `EnvSlot::stalled` (and `BatchEnv::stalled_envs()`) flags envs whose reset found no hero decision in 64 episodes (empty mask; steps on them fail with `NotHeroTurn`). `sim::targets` (by aim slot) and `action::action_targets` (by action index for the current actor) are public and return exactly the target list resolution uses, guard redirection included; `preview` uses the same function.
- Single-env API: `Env::reset`, `Env::step(action) -> StepResult { reward, done, truncated, outcome }`, `mask()`, `preview()`, plus a `ScriptedPolicy` (best expected damage, heal low allies, else pass) and a uniform random legal policy for tests.

## 10. Tests and benchmarks
- Unit tests next to the code; integration tests in `crates/dd-sim/tests`: determinism (same seed same trace; a copy played with other actions leaves the original's recorded future intact; batch 1 vs 4 threads; `final_obs` equals the encoded end state; stalled flag), property tests over many seeds with random legal play (HP within `[0, max_hp]`, stress within `[0, 200]`, lineup consistent with occupied slots and ranks <= 4, turn queue only names units that existed at round start, mask non-empty while ongoing, every episode ends within `max_rounds`, the set of actions kept by `dd_core::enforce_legal` equals the masked set and illegal ones are dropped), no-allocation check with a counting global allocator (**single-env** `spawn`/`step`/`encode` on synthetic content; `BatchEnv::step` and real-install content paths are not covered), GameData fixture compile, strict-mode tests (`tests/strict.rs`: summons with unsupported skills, summon keys, monster ripostes, missing `rules.json`, effects/monsters/heroes with absent values). Mechanic tests: forced virtue/affliction, virtue break at 200, riposte trigger rules and order, duration-1 guard and self riposte, owner-turn-start ticks, rounding switch, retreat flag, shared target function. Since 2026-12-11 a second invented fixture (`synthetic::mechanics_*`: conditional bonuses, stat-key buffs with the default duration, crit received, torch, horror, `-1` durations, diseases, life links, weighted summons, extra targets, self-kill) has unit tests (`tests/mechanics.rs`, including each switch turned off and shapes that must stay unsupported), runs in the determinism tests (same-seed traces, which also assert that every new mechanic actually happens in random play; batch 1 vs 4 threads), the property invariants and the no-allocation test.
- Microbench: `examples/sim_throughput.rs` (random legal policy, steps/s). Not run by us; for the user's PC (B1/B2 in training-speedup.md).

## 11. Fidelity ledger
Status: **M** modelled from data, **A** approximated (rule or fallback value we chose), **X** missing. Confidence: H/M/L that v0 matches the game. Validation (roadmap S, B8) closes rows by mechanic-level checks against real logs or the debug channel.

| Mechanic | Status | Conf. | Source / config | Validation note |
|---|---|---|---|---|
| Hero stats from class + weapon/armour level | M | M | [data] weapon/armour rows | check vs hero screen |
| Monster stats, skills | M | M | [data] | |
| Launch/target ranks, `@`, `~` | M | M | [data], prefix meaning [unverified] | |
| `?` random target skills | X | - | scenario unsupported | |
| Initiative SPD + 1..8 | M | M | S6, S8 `initiative_die` | debug-channel initiative rolls |
| Initiative ties (heroes, rank, slot) | A | L | [unverified]; S8 suggests a coin flip | |
| Multi-turn monsters | A | M | [data] turns per round, each entry rolls | |
| Bonus initiative desires | X | - | ignored, reported | |
| Hit = acc - dodge + 5, floor 5%, ceiling 100% | A | M | S5, S9 config | hit-rate oracle |
| Consecutive-miss accuracy bonus | M | L | [data] rules key | |
| Crit chance, crit = max x multiplier | M | M | [data] crit table, [wiki] fallback | |
| Damage roll, skill dmg modifier | A | L | [data]; roll-then-scale order [unverified] | damage histogram oracle |
| Damage rounding and minimum | A | L | switch `damage_rounding` (Nearest default) / `min_damage` 1 [unverified; S6 says floor and 0 possible] | damage histogram oracle |
| PROT reduction, 80% cap | A | M | `prot_cap` [unverified; S5 hint] | |
| Death's Door, deathblow, 87% cap | M | M | [data] resist and DD buffs, [wiki] fallback | |
| DD recovery / heart-attack recovery debuffs | A | L | [data] buff ids if present | |
| Corpses | A | L | [data] `death_class`; corpse HP = class HP | |
| Stun (one lost turn) | M | M | [data] | |
| Stun recovery buff | X | - | `stun_recovery_buffs` not applied | |
| Bleed/blight stacks, tick at turn start, ignore PROT | A | M | [data] amounts, S3 timing | |
| DoT crit adds 2 turns; stacking rules | X | - | S3 (crit bonus) not modelled | |
| DoT deathblow on DD heroes | A | L | [unverified] | |
| Push/pull/self-move, move resist | A | M | [data]; lineup swap [design] | |
| Size-2 units in moves | A | L | moved by lineup position like size-1 units (one lineup step = one unit, not one rank) [design] | |
| Mark (tag), untag | M | M | [data] duration | |
| Skill bonuses vs marked/blighted/bleeding/stunned/type | A | M | [data] amounts and conditions; applied to the attack itself, timing [unverified] (5.1) | damage histogram vs marked target |
| Guard redirect | A | M | [data]; redirect rule [unverified] | |
| Duration ticks (buffs, mark, riposte, guard) | A | L | owner turn start, switch `duration_tick` [unverified, S10] | log: last buffed action |
| Riposte trigger (damaging, also on a miss, not stunned) | M | M | S4; hero riposte skill [data] | |
| Riposte before on-hit effects; killed attacker stops | A | L | S4 (killing riposte), order for stuns inferred [unverified] | |
| Monster riposte | X | - | scenario unsupported; dd-data reads monster riposte `.dmg lo hi`, launch, target since 2026-12-11 | |
| Buffs/debuffs (acc, dodge, prot, spd, crit, dmg, stress, resistances, crit/heal received) | A | M | [data] `shared/buffs` and effect stat keys; other stat types unsupported | |
| Absent buff `.duration` = 3 rounds; `-1` = whole battle | A | M | `default_buff_duration` [wiki S13], `negative_duration_is_battle` [S16] | |
| Absent effect `.chance` = 100% | A | M | `absent_effect_chance` [data convention, S13] | |
| Crit bonus to effect chances (`effect_crit_roll_mod`) | X | - | not applied to any effect | |
| Horror (stress over time) | A | M | [data] amounts; ticks with DoTs [unverified] | |
| Torch level changes in combat | M | M | [data] amounts, clamp 0-100; scenario start level | |
| Torchlight band modifiers | X | - | no data table; public numbers missing (S19, S20); reported in every scenario | |
| Life link | A | L | removal when the last base-family unit dies [S17 necromancer; rest unverified] | |
| Diseases in combat | A | L | [data] quirk buffs, weights; max-HP scaling and weighting [unverified] | |
| Extra random targets | A | L | [data] count/chance; uniform choice [unverified] | |
| Effect chance minus resistance | A | M | [unverified] rule | effect-rate oracle |
| Heal, heal crits | A | M | heal [data]; heal crits X | |
| Stress damage/heal effects | M | M | [data] | |
| Crit stress (monster crit, hero crit relief) | M | M | [data] `monster_crit`/`player_crit` | |
| Kill/DD/death witness stress, passed-turn stress | M | L | [data] rules keys; missing key = strict unsupported unless allow-listed | |
| Resolve check at 100, virtue chance | A | M | S2, S11: threshold, virtue 25% base, stress 45 | |
| Virtue chance modifiers (level gap, trinkets) | X | - | S2 | |
| Virtue party stress relief | A | L | 6 [S11; S2 vague] | |
| Virtuous at 200: virtue lost, stress 0, no heart attack | M | M | S2, S11 | |
| Affliction behaviour (random acts, party stress) | X | - | afflicted flag only | |
| Heart attack at 200 | A | M | S1, S11; stress after it 150 [unverified, S12], reported approximated | |
| Monster brain skill/target choice | A | M | [data] specific/random skill, random/marked target | chi-square vs logs |
| Other desire kinds, cooldown semantics | A/X | L | ignored or simplified, reported | |
| Summons | A | L | [data] one monster or a weighted table (`summon_chances`), count 1, at the back if room; other counts/ranks/limits/initiative rolls unsupported; summoned units checked transitively | |
| Retreat | A | L | `combat_retreat_chance` [data] else fallback 0.75 reported; per-fight flag | |
| Combat item use | X | - | no action (D-032 amendment) | |
| Hero level (resistance growth etc.) | X | - | `HeroSpec` has no level (review M-7) | |
| Stall penalty, surprise, trinkets, quirks (other than diseases caught in the fight), camping buffs | X | - | | |
| Stealth, shuffles, captures, control, prop units (0 turns, damage immunity), size-3 units, modes, DLC mechanics | X | - | scenario unsupported; real-content strict run in 11.1 | |
| Battle RNG equality with the game | X | - | own PCG, not the game's generator (by design) | distributions only |

### 11.1 Strict compile on real content (2026-12-11)
Method: `cargo run --release -p dd-sim --example real_compile -- <copy> dungeons/<d>/<d>.1.mash.darkest` on a read-only copy of the install (outside the repo), for the level-1 mash tables of the four first dungeons (`crypts` = the Ruins, also the tutorial fights; `weald`, `warrens`, `cove`). Every `hall:`, `room:`, `boss:`, `stall:` and `named:` row is one scenario against an assumed starter party: crusader (smite, zealous_accusation, stunning_blow, battle_heal), highwayman (wicked_slice, pistol_shot, point_blank_shot, grape_shot_blast), plague_doctor (noxious_blast, plague_grenade, blinding_gas, battlefield_medicine), vestal (mace_bash, dazzling_light, divine_grace, gods_comfort), all level 0; `torch` unknown. The party is an assumption for the check, not the user's roster. `curio_result_type` is treated as benign (no combat meaning known [guess]).

| Dungeon (level 1) | Fights | Strict before (v0) | Strict after (5.1) |
|---|---|---|---|
| crypts (Ruins) | 48 | 0 | 46 |
| weald | 45 | 0 | 40 |
| warrens | 44 | 0 | 42 |
| cove | 44 | 0 | 41 |
| **total** | **181** | **0 (0%)** | **169 (93%)** |

Before, the party alone rejected every fight (Smite/Mace Bash vs Unholy, Pistol Shot vs Marked, Noxious Blast and Grapeshot debuff keys, Dazzling Light torch), then monsters added life links, stat-key debuffs, resistance buffs, diseases, horror, `-1` durations, extra targets, weighted summons and guards without a chance (table of the first run kept in git history, commit 99dba26).

After: all hall, room and stall fights compile; the 12 rejected fights are bosses or special `named:` fights. Reasons (fights hit):

| Rejected mechanic (strict reason) | Fights | Where |
|---|---|---|
| Shambler: `summon_count 2` tentacles, `shuffleparty` | 4 | `named:summon_mash_shambler` in all four dungeons |
| Prop units (`turns per round 0`, damage/miss immunity) | 5 | pews (prophet), cauldron (hag), nest (crow) x2, brigand cannon |
| Summons with `summon_ranks` / `summon_limits` / `summon_does_roll_initiatives` | 2 | brigand cannon, drowned captain |
| Size-3 units | 2 | swine prince, drowned captain |
| Captures (`capture`, `capture_remove_from_party`) | 2 | hag, drowned anchor (captain summon) |
| Rank-target effects (`performer_rank_target`, `clear_rank_target`) | 1 | prophet |
| Control (`control`) | 1 | siren |

Approximated items every compiled fight reports: torchlight band modifiers not modelled; stress after a heart attack 150; plus per fight the documented fallbacks it touches (default buff duration, absent chance, life link when the base is present, `no brain data` etc.). A scenario with no torch skill and no rejected mechanic still runs without light modifiers; that gap is in the ledger, not hidden.
Not checked here: levels 3/5 and the `conditional` mash files, Darkest Dungeon and DLC dungeons, other party compositions (hero skills outside the four above may still hit unmodelled keys).

## 12. Sources (paraphrased; wiki text is CC BY-NC-SA and is not quoted)
Read 2026-12-10 (stored copies where the fetch tool served one). Community sources are single claims and stay [unverified].
- S1 darkestdungeon.wiki.gg "Death's Door": https://darkestdungeon.wiki.gg/wiki/Death%27s_Door - 0 HP -> Death's Door; heart attack at 200 sends a hero to Death's Door or kills one already there; base deathblow resist 67%, cap 87%; no number for stress after a heart attack.
- S2 darkestdungeon.wiki.gg "Virtue": https://darkestdungeon.wiki.gg/wiki/Virtue (also https://darkestdungeon.fandom.com/wiki/Virtue) - base virtue chance 25% (level-gap and trinket modifiers, final 1-95%); stress set to 45; party stress lowered by a small amount; a virtuous hero at 200 loses the virtue and goes to 0 stress instead of a heart attack.
- S3 darkestdungeon.wiki.gg "Damage over Time (Darkest Dungeon)": https://darkestdungeon.wiki.gg/wiki/Damage_over_Time_(Darkest_Dungeon) - ticks at turn start, ignores PROT, can kill at Death's Door; a crit adds 2 turns.
- S4 darkestdungeon.wiki.gg "Riposte": https://darkestdungeon.wiki.gg/wiki/Riposte - triggers on damaging attacks, also when dodged; not on non-damaging attacks; not while stunned; a riposte that kills the attacker stops the attack's extra effects; durations of hero riposte skills 2-3 rounds.
- S5 darkestdungeon.wiki.gg "Glossary": https://darkestdungeon.wiki.gg/wiki/Glossary - hit = ACC - DODGE; PROT is mitigation, DoT ignores it, an 80% cap only hinted in trivia; initiative uses a hidden re-rolled die; no tie rule; stun = pass the next turn.
- S6 Gamepressure attributes guide: https://www.gamepressure.com/darkestdungeon/attributes/z48426 - PROT reduction rounded down, a hit can be reduced to 0; SPD + random 1-8. Its stress page (https://www.gamepressure.com/darkestdungeon/stress/za759e) wrongly says a heart attack kills outright, so S6 is treated as low confidence.
- S7 Steam threads on crit damage: https://steamcommunity.com/app/262060/discussions/0/1696045708662553838, https://steamcommunity.com/app/262060/discussions/0/1642043267247068242 - crit = 1.5 x max damage after modifiers.
- S8 Steam thread on initiative: https://steamcommunity.com/app/262060/discussions/0/611696927934676624 - die size guesses (1-8, d10, 0-8); ties possibly a coin flip.
- S9 Reddit thread (mirror) on the hidden hit bonus: https://lr.us.psf.lt/r/darkestdungeon/comments/agy7zg/if_accuracy_caps_at_90_where_does_the_extra/ee9zxd3 - displayed hit chance caps at 95%, rolls of 96-100 always hit.
- S10 Steam thread on buff timing: https://steamcommunity.com/app/262060/discussions/0/143388380483238967 - durations tick once per round at the start of the affected unit's turn, before it acts; a 3-round self-buff gives two buffed actions, a 3-round debuff covers two enemy actions; speed buffs differ because order is rolled first.
- S11 darkestdungeon.wiki.gg "Stress": https://darkestdungeon.wiki.gg/wiki/Stress - resolve tested at 100; virtue sets 40-45 stress and heals every other party member 6 stress; virtuous heroes lose the virtue at 200 and reset to 0; heart attack at 200 otherwise; no number for stress after a heart attack.
- S12 Steam thread: https://steamcommunity.com/app/262060/discussions/0/3379410661799369147 - one user says stress resets to 150 after a heart attack.
- S13 darkestdungeon.wiki.gg "Houndmaster (Darkest Dungeon)": https://darkestdungeon.wiki.gg/wiki/Houndmaster - a general note that buffs and debuffs last three rounds unless a skill says otherwise; Guard Dog's guard listed with a 2-round duration and no chance. (Read 2026-12-11.)
- S14 darkestdungeon.wiki.gg "Crusader": https://darkestdungeon.wiki.gg/wiki/Crusader - Smite's damage bonus against Unholy rises from 15% to 35% over the five levels, the same numbers as the install's "Unholy Killer 1-5" effects; no statement about timing. (Read 2026-12-11.)
- S15 darkestdungeon.fandom.com "Mark": https://darkestdungeon.fandom.com/wiki/Mark - lists hero skills with damage/crit bonuses against marked targets (Pistol Shot 25-50%, Sniper Shot 50-100% and 9-13% crit) and skills that clear marks; does not say whether the bonus lasts beyond the attack. (Read 2026-12-11.)
- S16 darkestdungeon.wiki.gg "Madman": https://darkestdungeon.wiki.gg/wiki/Madman - Accusation gives horror 3-4 for 4 rounds and a +15% stress-received debuff that stays until the next camp (the install writes `.duration -1`); nothing on horror tick timing. (Read 2026-12-11.)
- S17 TV Tropes "Darkest Dungeon: Monsters": https://tvtropes.org/pmwiki/pmwiki.php/Characters/DarkestDungeonMonsters - the Necromancer's undead minions vanish when he dies (unlike the Shambler's tentacles); an early-build note says the Brigand cannon did not do this. Community page, low confidence. (Read 2026-12-11.)
- S18 wikiwiki.jp memowiki "effect": https://wikiwiki.jp/memowiki/effect - community modding notes: `keyStatus` makes an effect conditional on a status of the target, `monsterType` on a monster type, `combat_stat_buff` marks stat buffs, `queue` runs an effect after the others; several entries marked uncertain by the author. (Read 2026-12-11.)
- S19 Gamepressure "Light level and its influence": https://www.gamepressure.com/darkestdungeon/light-level-and-its-influence/z28424 - light bands (above 75, 51-75, 26-50, 1-25, 0) with only relative markers for stress, monster accuracy/damage, surprise, scouting and loot, and +1/+2/+3% hero crit in the three darkest bands. (Read 2026-12-11.)
- S20 Steam thread on torchlight: https://steamcommunity.com/app/262060/discussions/0/594020645016182064 - players describe directions only (darker = monsters hit harder and crit more, more stress) and band thresholds 0/25/50/75; no numbers. (Read 2026-12-11.)
- Blocked in the 2026-12-11 session (fetch permission not granted, not read): darkestdungeon.wiki.gg "Light_Meter"; two Google Docs modding guides (`docs.google.com/document/d/1ga3FNrL3eGDRMFekLx9-RKhTDLMxPO603XzXcZa8O78`, `.../11gakLZYyt-J-Oj7xJ4muXYzaPYLoUs7TacW0R9yGxRU`). They may settle the torch numbers and the effect-key semantics.
- Not used: darkestdungeon.wiki.gg "Combat_Mechanics" returned a client error in the review session; fandom "Stress"/"Death's Door" were not readable then.
