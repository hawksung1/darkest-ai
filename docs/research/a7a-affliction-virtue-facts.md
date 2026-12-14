# A7a: affliction and virtue facts behind `dd-sim` `affliction.rs`

Date: 2026-12-14. Author: eng-lead (A7a). Sources: this repository only (no game access, no `profile_0`, no user save, no web fetch in this task). Tags: **[repo-code]** read in the repo's loader code or fixtures; **[wiki-2nd]** the wiki numbers as the researcher paraphrased them in `docs/research/rules-batch1-afflictions-light-food.md` (second-hand: not re-read here); **[invented]** only in the repo's invented test fixture; **[recalled]** written from memory of the game's files, no repo source; **[unverified]** our reading or choice. Nothing here is confirmed against the game itself.

## 1. What is confirmed by a repo source

| Fact | Tag | Source |
|---|---|---|
| The trait library (`shared/trait/trait_library.json`) has per trait: `id`, `overstress_type` (`affliction` or `virtue`), `buff_ids` (the complete stat effect set), `is_generated`, `generate_chance_modifier`, `combat_start_turn_act_outs`, `reaction_act_outs`; an act-out row has `id`, `chance`, `data{number_value,string_value}`, `valid_hero_class_ids` | [repo-code] | `crates/dd-data/src/traits.rs`; `docs/research/darkest-format.md` line 25 (a real-install parse of the act-out keys is not recorded in the repo) |
| Trait stat buffs are applied in live advice (every affliction has max HP -10 %; fearful -10 % checked on a live hero) | [repo-code] + live note | `docs/design/dd-sim.md` ledger row "Hero max HP in live advice" |
| The raid save keeps `combat_start_turn_act_out_counts` (per-battle act-out counts): a validation source for act-out rates, not yet read | [repo-code] | `docs/research/save-inspection.md` line 63 |
| `rules.json` can hold `affliction_base_onset_chance`, `affliction_critical_success_chance`, `affliction_min_chance`, `affliction_max_chance`, `stress_affliction_resisted`, `stress_affliction_critically_resisted` (names seen in third-party documentation of the file, values not in the repo) and `effectiveDifficultyAfflictionOnsetModifiers` (a list, `[0, -0.05, -0.1]` only in the invented fixture) | [repo-code] names only | `crates/dd-data/src/rules.rs` `KNOWN_RULE_KEYS` |

## 2. Rules taken from the wiki (second-hand) and what the sim does with them

| Rule | Tag | Sim |
|---|---|---|
| Check at 100 stress: virtue chance 25 % base, -5 % per level the hero is below the dungeon level, trinkets up to +45 %, clamped to 1-95 % | [wiki-2nd] | resolve check already modelled; level gap through `affliction::apply_level_gap`; bonuses through the existing `VirtueChance` buff stat |
| The same page says a 6-level gap costs 33 %, which is not 6 x 5 % | [wiki-2nd] | discrepancy noted; 5 % per level is used and clamped, and for gaps of 5 or more it makes no difference (25 % - 25 % = 0, clamped to 1 %) |
| Affliction pick by weight: 4 each (Refracted 3), +2 per acquisition by that hero, "diminishing returns"; virtue weights 4, +1 per acquisition [wiki-2nd, conflicting: research doc line 12 vs 14 guess]; the page example (two Hopeless, one Masochistic: 8 and 6) is about afflictions and is linear | [wiki-2nd] (virtue part: conflicting) | linear weights, `AfflictionRules` fields; diminishing returns not modelled |
| Act-out total per affliction (31.5 % Fearful ... 41.67 % Rapturous); the split is in the researcher's table | [wiki-2nd] | not used as numbers: the weights come from the data rows, and the table is the check once the census is read |
| One act-out roll per turn; the same hero cannot act out twice in a row; two heroes cannot act out back to back; only random skill and pass end the turn; self-attacks deal 10 % max HP; barks add 6 stress to the party or one ally | [wiki-2nd] | `act_out_spacing`, kinds `random_skill`, `pass_turn`, `hurt_self`, `bark_stress` |
| Refusals (retreat, being healed or buffed or moved, items, food, camping skills) at 33 % each | [wiki-2nd] | reaction act-outs: listed, not simulated |
| Virtue effects at turn start: Stalwart -15 own stress, Courageous -4 stress to others, Focused and Powerful buff others, Vigorous heals 10 % max HP | [wiki-2nd] | only the self-heal shape (`heal_self`) is modelled; the others wait for the real ids |
| Afflictions last until stress reaches 0 outside the fight; a virtue is lost at 200 stress | [wiki-2nd] | an affliction never ends in a fight; the virtue break already existed |

## 3. Unknown, and how it is settled

| Question | State | How to settle |
|---|---|---|
| The act-out ids the install uses and their `chance` values | **unknown**; `nothing`, `bark_stress`, `heal_self` are [invented] fixture spellings; `change_position`, `pass_turn`, `random_skill`, `hurt_self`, `mark_self`, `attack_friendly` are [recalled]; `block_move` is an [invented] reaction spelling | run `dd-data-check` (read-only, existing tool) on the install: the new "Traits" section prints ids, weights, `is_generated`, `generate_chance_modifier` and the rules onset keys, ids and numbers only; paste the section into this file; then reconcile `affliction::ACT_OUT_IDS` (it is the gate: ids not in it are unsupported) |
| Whether `chance` values are weights normalised by their sum (sim) or percentages with an implicit remainder | [unverified] | the census: rows that sum to 100 with a `nothing` row support the sim's reading |
| What `is_generated` and `generate_chance_modifier` mean for onset | [unverified] (the sim reads `is_generated == true` as "can appear at onset" and ignores the modifier) | census values, then a log of real onsets |
| Whether `affliction_base_onset_chance` is the virtue-or-affliction chance the sim takes from the wiki (25 %) | [unverified] | census prints the key; compare with the wiki's 25 % |
| Whether spacing counts hero turns or all turns; whether a blocked roll re-rolls | [unverified] | `combat_start_turn_act_out_counts` from a spare-slot raid save, compared with the sim's rate |
| Direction of `change_position` numbers, meaning of `heal_self` number, `string_value` of barks | [unverified] | census, then one observed bark and one observed move |

No act-out rate is validated against real play yet. The model stays off by default until the census and an act-out rate check are recorded.
