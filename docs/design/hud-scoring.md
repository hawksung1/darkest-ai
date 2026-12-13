# HUD scoring design: what the numbers mean (v0 proposal)

Date: 2026-12-13. Status: **phase 1 implemented 2026-12-13 (branch `feature/hud-scoring-phase1`); phases 2-3 and section 5a (items) are design only**. Source: user instruction of 2026-12-13, recorded as D-068 in `docs/decision-log.md`; the one-engine and badge-before-click directions of the same day are D-070. Supersedes two parts of `docs/design/dd-hud.md` (see section 11): "headline = best row = best badge" (5.4) and "every number is P(win the fight | action)" (5.4).
Tags: **[user]** stated by the user; **[design]** our proposal, needs review; **[verified]** checked in the repo on this date; **[unverified]** unknown or to be measured. Every weight or threshold below is a placeholder, not a tuned value.

## 1. What the user asked for [user]
1. The percent next to each ranked action and on each badge is the probability that **this is the button to press now** (same meaning as in spire-advisor; that meaning is the user's statement, not checked by us [unverified]). All actions of one decision sum to 100 %. No win chance, no negative numbers, no "fight" label, no HP-loss rows shown as percents.
2. Actions are ranked by a value that judges the **whole expedition/campaign**, not the single fight: damage taken in a skirmish is acceptable if the overall outcome is better. The value combines deaths, HP kept, stress gained (afflictions, heart attack risk), resources and longer-term effects. How the per-action probability is derived is ours to propose (section 4).
3. The headline shows **two** numbers: P(clear this dungeon/expedition) and P(clear the game/campaign). A setting chooses which are shown (either, both; default both). Both are "n/a" until the needed simulation exists; the "uncalibrated" badge stays (section 7).
4. Korean UI text never says "fight"; labels use the "승률" style per catalog `ko` (section 9).

## 2. The numbers on screen
| Number | Meaning | Source today | Shown when |
|---|---|---|---|
| Action percent (row, badge) | P(this action is the best one to press now), judged on the whole expedition/campaign. Sums to 100 % over all legal actions of the decision | phase 1: combat-level value (section 5); phase 2: expedition value (section 6) | an advice exists |
| Headline "clear expedition" | P(the party clears the current dungeon/expedition) | none: needs the expedition sim (section 6) | "n/a" until phase 2 |
| Headline "clear campaign" | P(clear the game on the chosen mode, D-057) | none: needs the campaign sim | "n/a" until phase 3 |
| Notes line | what the action percents rest on, e.g. "combat-level value, N rollouts" | the estimator | always |

Not shown any more: the per-fight P(win), "win % if chosen", "party HP lost if chosen". The fight win estimate stays in `advice.jsonl` as a diagnostic (`win_p`, hp lost, deaths per row; fields exist today, [verified] `crates/dd-app/src/live.rs`) and as one of the terms of the value; whether it may also appear as a small optional detail line is an open question (section 12).

The headline no longer has any relation to the rows: it is a property of the run, the rows are a property of the decision. So "headline = best row = best badge" is dropped; the consistency rules are in section 10.

## 3. Why the old number cannot be reused
[verified] Today the rows are ordered by P(win the fight | action) (`advice::rollouts_after`: the action first, then the same Brain plays every hero turn, 200 rollouts, fixed seed), with a saturation fallback to "party HP lost". Both are fight-local: they prefer the action that wins this fight most often even if it costs a hero's life or 80 stress that the next three fights pay for. They are also not "the probability that this button is right": two near-equal actions show e.g. 99 % and 99 %. The new value fixes the first problem, the new percent definition the second.

## 4. From value to "probability this is the button" [design]
Let `A` be the legal actions of the decision, `U_k(a)` the utility (section 5) of rollout `k` that starts with action `a`, `k = 1..N`.

**Procedure**
1. **Paired rollouts.** Rollout `k` uses the same seed for every action (the code already derives the stream from `(run, env = k, episode)` [verified] `rollouts_from`), so the per-action means share their noise (common random numbers). Divergent trajectories still add noise; that is what step 3 measures.
2. **Mean value** `Ubar(a) = mean_k U_k(a)`.
3. **Probability of being best, with uncertainty.** Bootstrap over the `N` paired rollouts: in each of `B` resamples (default `B = 200` [unverified], fixed seed so the display does not flicker) recompute `Ubar*(a)`. Let `S` be the set of actions with `Ubar*(a) >= max_b Ubar*(b) - eps`, `eps` = indifference margin (placeholder 0.01 utility units; it is the "difference worth caring about"). Each resample gives share `1/|S|` to every `a in S`, 0 to the rest. `P(a)` = mean share over resamples.
4. **Properties.** `sum_a P(a) = 1` exactly (each resample distributes exactly 1). Ties are split fairly, so similar options look similar and no arbitrary order decides who gets 100 %. Uncertainty flattens: with few rollouts or a noisy value, the leader's `P` drops below 100 % instead of showing false confidence. A clearly dominated action gets 0.
5. **Display.** Percent = `P * 100` with largest-remainder rounding over the actions shown so the shown integers sum to 100; a nonzero value that rounds to 0 shows "<1%" (same convention as `hud-pct-below`). Rows beyond the top N (default 8) and unshown clickables are summed into one line "other: x%" [design], so the visible column never silently loses mass. Order: descending `P`; exact ties keep the Brain's deterministic order (as today).
6. **Alternative considered** (not chosen): softmax of `Ubar` differences with temperature. It needs a temperature that has no meaning in utility units, and it does not respond to uncertainty or to the practical-indifference margin. Kept as a fallback if the bootstrap is too slow [unverified: cost; 200 resamples over stored per-rollout utilities are cheap next to the rollouts themselves, but not measured].
7. **Click flow (D-055 amendment, section 5.2 of dd-hud).** Actions that share one clickable are mutually exclusive, so probabilities add. Step A: the badge of a command (skill slot) = sum of `P` over its targets; move, pass, retreat as themselves. Step B (a skill is selected): the percents are renormalized over the actions that use that skill, so they sum to 100 within the step; the "switch to another slot" options are shown with their step-A sums and the box says so. This replaces "max over targets".
8. **Cost.** Same number of simulator steps as today (the rollouts already run per action); only utilities are stored per rollout instead of counts, plus the bootstrap. Latency impact [unverified].

**Saturation (many actions equally good).** Handled by the construction, not by a second display mode: if all actions are within `eps`, every resample has `S = A` and every action shows `100/|A|` %. The HUD then adds one note ("choices are nearly equal", key `live-near-tie`) so the player does not read equal percents as "the AI has no opinion". The old switch to "party HP lost" rows is removed. Gold/silver/bronze outlines: by rank with exact-tie order from the Brain; whether all tied actions should be gold is open (section 12). When some actions tie at the top and others are clearly worse, the tied ones split the mass (e.g. 3 equal best actions: 33/33/33/1).

## 5. Phase 1: combat-level value, usable now with the existing combat sim
Phase 1 keeps the combat simulator (`dd-sim`, one fight per episode [verified] `docs/design/dd-sim.md` 1) and makes `U` include what the expedition cares about, so the ranking already prefers "win with everyone alive and calm" over "win at any cost".

**Utility of one rollout** [design, all weights placeholders]
`U = O - D - H - S`
- `O` outcome: victory 0; defeat (party wiped) `-L_def`; retreat `-L_ret`; stalled/failed rollouts are not outcomes: they invalidate the estimate exactly as today ("n/a", counted, reported) [verified] dd-hud 5.
- `D` deaths: `c_death * (number of hero deaths)`, optionally weighted per hero (level, trinkets, quirks) in phase 2.
- `H` HP: `lambda_H * (party HP lost / party max HP)`, from existing `RolloutStats` fields `hero_hp_lost`, `hero_hp_max`, `hero_deaths` [verified].
- `S` stress: `lambda_S * (stress gained / (200 * heroes))` plus `lambda_R` per resolve test passed through 100 (afflicted or virtuous outcome, both change the next fights), `lambda_A` per hero afflicted at the end, `lambda_HA` per heart attack (stress 200 [verified] ledger row "Heart attack at 200", stress after it 150 [unverified]).
Ordering constraints rather than numbers: one hero death costs more than any plausible HP loss of a surviving party; a heart attack costs more than a death-free HP loss of the same size; defeat dominates everything. Initial values to be set by the head and the user, then checked on recorded decisions (section 10, test "hand-labelled cases").

**What the sim already provides [verified]:** per-rollout deaths and HP lost (`RolloutStats`), per-hero HP lost and deaths, stress tracked per hero in `BattleState` (`stress`), resolve check at 100, virtue/affliction flags, heart attack at 200 (ledger rows).
**What phase 1 needs added (code, later):** per-rollout utilities instead of summed counters (for the bootstrap); stress gained, resolve tests, afflicted-at-end and heart-attack counts per rollout (not in `RolloutStats` today [verified]); affliction behaviour is ledger row X (afflicted flag only), so the *cost* of an affliction is a weight, not a simulated consequence [verified].
**Limits (state them in the notes line):** the value sees only this fight. It cannot know that the party has no healer left for the boss, that the torch is low, or that camping is available. It is a proxy for expedition value; the weights stand in for what phase 2 will learn.

## 5a. Item use is a combat action (D-071, user correction 2026-12-13)
Using an item (torch, holy water, antivenom, herbs, bandages and the other inventory items) is part of combat. The earlier exclusion ("Combat item use: X, no action", D-032 amendment, [verified] `docs/design/dd-sim.md` ledger and the 22-action encoding of D-032) is wrong for the product and is superseded for the HUD and the sim by this section.
- **First-class ranked action.** Each usable item (and each target it needs) is a legal action in the ranked list with its percent like any other action (section 4); percents still sum to 100 over all legal actions including item uses. Its badge sits on the inventory slot or the target like other clickables, and the badge-before-click invariant (8a) applies. Inventory slots 1-16 are `verified: false` in the combat registry (D-075 security review B1) [verified dd-hud 5.1], so item badges (and item clicks) stay off until those anchors are measured.
- **Value.** Items are valued by the same utility `U` (section 5): HP healed, bleed/blight/disease cured, stress relieved, deaths avoided, plus the resource cost of consuming the item (a term `X` that phase 1 sets as a placeholder constant per item class and phase 2 learns from the expedition value). A torch changes light, which changes monster stats and stress gain; the sim already has torch state and `rules.json` light bands [verified dd-sim 5.1, ledger "Torchlight band modifiers": approximated, torch usually unknown], so its value is only as good as that model.
- **Phase-1 prerequisites for the sim [design]:** (1) a `UseItem` action kind in the action encoding and mask (the 22-action layout has no slot for it; extending it touches `dd_core::Action`, `enforce_legal`, the Brain feature encoder and the model's output size, so it is a breaking change to trained checkpoints); (2) the inventory read from the save (battle snapshot does not carry it today [unverified]: check `BattleSnapshot` and the raid/roster views) with item counts; (3) item effects from game data (`dd-data` item/effect tables; whether combat-usable items are fully described there is [unverified]); (4) rollouts that let the Brain choose items, with consumption tracked per rollout; (5) the rule Brain gets item heuristics, or items are only ranked by the rollout value in the interim.
- **Exact in-game rules are [unverified]** until the rules-coverage research confirms them: which items are usable in combat, whether using one costs the hero's turn, whether it can target allies/enemies, limits per turn, torch use in combat, and interaction with stun, death's door and corpses. The sim must treat any item whose rule is not confirmed as unsupported (excluded and reported), never approximate silently (same policy as dd-sim 1).
- **Implemented 2026-12-13 (branch `feature/use-item`, D-075), partly.** `use_item{id, slot}` is a `dd_core` action (`Action::use_item`), the sim action space is 30 wide (items = `22..30`, one per verified item kind), the inventory is read from the save (`BattleSnapshot::inventory`, `party.inventory.items`), the rule Brain and the feature encoder know item uses, rollouts count consumed items (`Weights::item`, placeholder 0.02 per item), the click flow treats an inventory slot as a command (one click, step-A percent), and the HUD labels it (`action-use-item`). **Only the torch item is modelled** (+25 light, through the light model); every other item is excluded and reported (note `live-items-excluded`, `omitted`), because no source in the repo confirms its effect. The user stated (2026-12-13) that an item does not end the hero's turn: the sim lets the same hero act again (`SimRules::item_ends_turn = false`), the save after the click has a new hash so the advice is recomputed for the same hero, and the HUD says item advice is provisional (`live-item-turn-unverified`) until experiment E-ITEM (`docs/phase0-recon.md`) measures it. Unverified and still open: the turn cost (measurement), the save-key = grid-slot mapping, which items are usable in combat at all, targets of healing items. **Inventory badges are off in combat** (security review B1, 2026-12-13): `registry(Combat)` lists inventory slots 1-16 with the combat context and `verified: false`, so an item row has its percent but never a drawn badge, never a click, and the HUD says the best click is not shown (`live-badge-unconfirmed`) when it is the best. Re-enabling needs a recorded measurement: E-ITEM Q5 (save key = grid slot) and a combat-frame probe of the four slot positions (the positions come from a dungeon-view screenshot). A stack over 255 is excluded, not clamped. No click path and no ConfirmGate change: `UseItem` is not `auto_eligible` in any phase.
- Tests added to section 10: items appear in the ranked list and the sum-to-100 test; an item with no confirmed rule is never ranked; the inventory-slot badge exists before an item click; hand-labelled cases (heal herb vs attack at low HP, antivenom vs ignore, torch at low light).

## 6. Phase 2: expedition and campaign simulation
What is missing today [verified: dd-sim 1 "Not in v0: dungeon/expedition layer, town, afflicted-hero autonomy, DLC mechanics, trinkets and quirks"; dd-hud 5.1 "dungeon and town buttons ... need a non-combat Brain first"; dd-sim 11.1 "no boss fight compiles"]:
1. **Dungeon layer**: map, rooms, hallways, encounters, traps/obstacles, curios, torch over time, loot, provisions, scouting, and the choices between them.
2. **Camping**: camp skills, meals, stress relief, hero interactions.
3. **Afflictions and virtues as behaviour** (random acts, party stress; ledger row X), heart-attack consequences confirmed in game.
4. **Hero build state**: trinkets, quirks, diseases across fights, level, skill choices.
5. **Town** for the campaign: heal/stress buildings, recruiting, equipment, hero death and replacement, the week/event clock.
6. **Boss mechanics** and the DLC set required by D-057 (Crimson Court, Shieldbreaker, Color of Madness; hardest mode).
7. A **non-combat Brain** (route and resource decisions) so that the percents also exist for dungeon and town screens, and a trained or searched **expedition value function** `V_exp(state)` that replaces the hand weights of section 5: combat utility becomes `V_exp(after fight) - V_exp(before)` plus the outcome terms.
8. **Headline estimators**: P(clear expedition) = share of full-expedition rollouts that clear it; P(clear campaign) = share of campaign rollouts that clear the game on the chosen mode. Each with a Wilson 95 % interval like today's win estimate [verified] `WinEstimate::ci95`.
Rough scope (effort not estimated [unverified]): items 1-4 are the expedition sim (a new layer on top of `dd-sim`, with its own fidelity ledger and oracle tests against recorded runs); 5-6 are the campaign sim; 7 depends on both. The headline for a dungeon can arrive before the one for the campaign.
**Honest display until then:** both headline values show "n/a" with the source line "no expedition simulation yet" (campaign: "no campaign simulation yet"). No stand-in number (for example the fight win estimate or a value-head output) may be shown in the headline, because a number under that label would claim a meaning it does not have.

## 7. Headline and the "uncalibrated" badge
- Two `WinEstimate`-like readouts keyed by scope (`Scope::Expedition`, `Scope::Campaign`; the enum already has both plus `Fight`, [verified] `crates/dd-ui/src/model.rs`), each with percent or "n/a", interval, source, and the "uncalibrated" badge while `calibrated == false` (always today). Calibration against real-game outcomes stays as in dd-hud 11.2.
- A scope hidden by the setting is not drawn and takes no space; the panel layout rules (rows shrink first, then notes) are unchanged.
- The "n/a" state is also what a failed or invalid estimate shows, as today.

## 8. Settings option
- Name: `headline_scopes`, values `both` (default), `expedition`, `campaign` [design]. "None" is not offered (open question). The "uncalibrated" badge and the percent semantics are not settable.
- Where: a field of the HUD options next to `OverlayOptions`/`LayoutOptions` [design]; CLI flag `--headline both|expedition|campaign` for `dd-advisor` and `dd-hud-demo`; the F11 settings window (dd-hud section 6, not built [verified]) gets it when it exists. Persistence format and location of a settings file: [unverified] (no settings file found in the HUD design; to decide with the settings window).
- Layout sanitization (dd-hud 4): an unknown value falls back to `both`.

## 8a. One engine, two modes; badge-before-click invariant (D-070, user instruction 2026-12-13)
**One engine [user].** As in spire-advisor there is one decision engine. Auto-play is its full capability on every screen (combat, dungeon, popups, town, campaign). Advice mode is the same engine with clicking switched off: it only shows the numbers and the player clicks. The mode setting is therefore only `advise` vs `auto-play` (a toggle like spire-advisor's F10; D-058 already maps F10 to auto-play [verified `docs/design/dd-hud.md` 6]). The numbers shown (action percents, headline) are **identical in both modes**: same estimator, same seed, same values; auto-play never uses a number the player could not see.
**Safety gates belong to the actuator, not to a separate product.** ConfirmGate, the emergency stop (`Pause`, `Ctrl+Break`, `Ctrl+Shift+Backspace`), the spare-slot/`profile_0` rules (CLAUDE.md rule 1, D-052, D-061..D-067) and the hardware-gesture rule are conditions the *Actuator* checks before it sends input ([verified] `dd_ui::control`, dd-hud section 8); the engine and HUD do not know about them. Advice mode has no actuator, so the gates are idle there. Existing `Single step` (F9, dd-hud 6) and `Stopped` are states of the actuator (how much it may do without a confirmation, and a latched stop), not extra modes of the numbers; whether the single-step state stays user-visible next to the two-value setting is open (section 12).

**Hard invariant [user rule 2026-12-13]: every click, on every screen (combat, popup, dungeon map, town, prep), has its percentage displayed before the click.**
- Definition of "displayed": the frame containing the badge **with its number** for exactly that click target (for a two-click action, the click about to be sent) has been presented on screen and has stayed for at least the minimum dwell. The mechanism exists for confirmations: `Gate::mark_shown` called by the renderer after the frame is presented, `MIN_CONFIRM_DWELL` (300 ms) [verified `crates/dd-ui/src/control/`]. The idea is extended: the renderer reports the ids and numbers of the badges of each presented frame; the actuator may click a target only when the latest reported frame contains that target's badge, the number equals the number of the advice record the click comes from, the frame is for the current state version, and the dwell has elapsed. Badge dwell: reuse 300 ms unless the head sets another [design, open].
- **Fail closed:** no badge rendered (overlay hidden, game not in front, unverified or uncalibrated anchor, failed present, frame older than the state version, number mismatch, dwell not elapsed) means **no click**. The actuator reports "not shown" and does not retry with a different target. Unverified anchors are never drawn (dd-hud 5.1), therefore never clicked; today that excludes enemy ranks 3-4, retreat, inventory 5-16 and trinkets.
- **Readability cap vs invariant:** the "at most 3 badges" cap (dd-hud 5.1/5.2) stays as a readability limit only; the action about to be clicked is always among the shown badges (if it is not one of the top 3, its badge is drawn in addition or in place of the third and marked as the pending click).
- Screens the engine does not score yet (dungeon map, town, prep: they need the non-combat Brain, section 6) have no percents, so auto-play has **nothing it may click** there until phase 2. That is the intended fail-closed result.
- The number on the badge is the logged advice value (`advice.jsonl` row of that decision), not a recomputation; a click without a logged advice value is refused.

## 9. i18n keys
Source catalog `crates/dd-ui/locales/en/hud.ftl`; Korean `locales/ko/hud.ftl` is a 7-key stub today [verified]. Rule: no string in either catalog contains "fight"/"전투" as a score label; Korean uses "승률" for probabilities of success and "확률" for the action percent.

New keys (en / ko, Korean wording is a proposal for the translator):
| Key | en | ko |
|---|---|---|
| `hud-section-headline` | Clear chance | 클리어 승률 |
| `headline-expedition` | This dungeon | 이번 원정 승률 |
| `headline-campaign` | Whole game | 전체 캠페인 승률 |
| `headline-na-expedition` | n/a: no expedition simulation yet | 해당 없음: 원정 시뮬레이션 없음 |
| `headline-na-campaign` | n/a: no campaign simulation yet | 해당 없음: 캠페인 시뮬레이션 없음 |
| `hud-actions-hint-best` | chance this is the best press | 지금 누를 확률 |
| `hud-pct-other` | other: { $value }% | 기타: { $value }% |
| `source-combat-value` | combat-level value, { $n } rollouts | 전투 단위 평가, 시뮬레이션 { $n }회 |
| `live-near-tie` | Choices are nearly equal | 선택지가 거의 비슷함 |
| `setting-headline` | Headline numbers | 상단 수치 |
| `setting-headline-both` / `-expedition` / `-campaign` | Both / Dungeon only / Whole game only | 둘 다 / 원정만 / 캠페인만 |

Existing keys to retire from the display (kept in the catalog until the code stops using them): `hud-actions-hint-win`, `hud-actions-hint-hp`, `hud-hp-lost`, `hud-pct-neg`, `live-saturated`, and `scope-fight` as a displayed label. Existing `scope-expedition`, `scope-campaign`, `win-na`, `badge-uncalibrated`, `hud-pct`, `hud-pct-below`, `hud-pct-above` stay. The ko stub must gain every key above plus the keys the live HUD already uses before the HUD is offered in Korean; the existing test "other locales use only English keys" covers typos [verified dd-hud 7]. Hangul rendering still needs the fallback font [verified dd-hud 7].

## 10. Test plan (when implemented)
1. **Sum to 100**: for random and recorded decisions, unrounded `P` sums to 1 (1e-9) and shown integers (largest remainder, "<1%" excluded) plus "other" sum to 100.
2. **Ties**: N identical actions give equal `P` (1/N); a dominated action gets 0; duplicating an action splits its mass, it does not double it.
3. **Determinism**: same state, seed, rollouts, bootstrap seed -> bit-identical percents (no flicker); 1 vs 4 threads.
4. **Monotonicity**: adding rollout noise to a clearly worse action does not move it above a clearly better one; more rollouts never make a fixed true gap look smaller on average (statistical test with a tolerance).
5. **Whole-expedition behaviour cases**: hand-built states where the old fight-local rule and the new rule disagree (a win that kills a hero vs a safer slower line; a heal vs an attack at high stress), asserting the new ranking. Weights are checked against these cases, not the other way round.
6. **Badge/row consistency** (replaces `headline_equals_the_best_row_and_the_best_badge` in `crates/dd-app/tests/live.rs` [verified]): step A badge = sum of its rows; step B percents sum to 100 within the step; the best action's clickable is gold and carries the largest badge; unverified anchors never get a badge (existing rule).
7. **Headline independence**: with the setting `both` the panel shows two readouts, `expedition`/`campaign` one; with no simulation each shows "n/a" and the "uncalibrated" badge; changing the rows never changes the headline; the headline never takes a value from the combat estimator (unit test on the model builder).
8. **i18n**: all keys of section 9 exist in en; ko has them; no ko or en catalog value used as a score label contains "fight" or "전투"; goldens re-rendered in ko with the fallback font for at least one scene.
9. **Goldens**: `crates/dd-ui/tests/golden/*.scene.txt` and `crates/dd-app/tests/golden/step_a_*`/`step_b_*` change (labels, percents, near-tie note, two-number headline); each changed golden is reviewed by hand, never regenerated blindly.
10. **Calibration of the proxy** (later, needs recorded play): do top-ranked actions agree with the outcomes of the real runs better than the old fight-local rule? No claim until measured [unverified].
11. **Invariants for clicks** (D-070): (a) every click the actuator sends is preceded by a presented frame whose badge list contains the click's target with a number equal to the advice record's value, dwell elapsed (property test over recorded and random decisions, with a fake actuator and the real gate); (b) fail closed: for each of hidden overlay, unverified anchor, number mismatch, stale state version, dwell too short, failed present, the click is refused and logged; (c) the badge cap never drops the pending click's badge; (d) advice and auto-play modes produce identical numbers and scenes for the same state and seed; (e) no actuator path exists on screens without percents.

## 11. Relation to existing docs
- `docs/design/dd-hud.md` 5, 5.1, 5.4: statements about "win probability per scope", "headline = best row = best badge", "every number is P(win the fight | action)", and the HP-lost saturation display are **superseded** by this document; the old text stays as history, with a pointer note added there. Unchanged: top-3 badges, one badge per action, trust rules, anchors, click flow structure (only the number on a badge changes meaning, section 4 step 7), "uncalibrated" badge, interval display conventions.
- Decisions: D-068, D-070 and D-071 (`docs/decision-log.md`). D-069 was taken by the start-up slot binding design on another branch.
- `docs/design/dd-sim.md`: the fidelity ledger rows for stress, afflictions and heart attacks decide how far phase 1 can be trusted; phase 2 adds a dungeon-layer section there.

## 12. Open questions [unverified]
1. **Weights** (`L_def`, `L_ret`, `c_death`, `lambda_*`, `eps`): who sets them and on what evidence before phase 2 can learn them? Proposal: the head sets placeholders, the hand-labelled cases of test 5 constrain them.
2. **Is the bootstrap "best arm" probability the meaning the user expects** from spire-advisor's percent (a probability of being best, with ties split), or a policy-style distribution? We did not read spire-advisor's own definition.
3. **Fight win estimate**: remove from the screen entirely (current proposal), or allow a small optional detail line (without the word "fight" in Korean)?
4. **Near-tie outlines**: when several actions tie at the top, do all get gold, or only the first in Brain order?
5. **Setting values**: should "none" (no headline) be allowed? Where is the settings file and its format (the F11 window is not built)?
6. **Click-flow semantics** of step A sums and step B renormalization (section 4 step 7): does the user want skill-level percents in step A?
7. **Stress valuation without affliction behaviour** (ledger X): is a constant cost per affliction acceptable until the behaviour is simulated, and what is the heart-attack stress after the attack (150 is one forum claim)?
8. **Headline for the dungeon**: counted as "clear" when the party finishes the dungeon objective alive, or when no hero dies? The campaign "clear" follows D-057 (hardest mode with the story DLCs); the exact end condition is not defined in the repo yet.
9. **Cost**: the bootstrap and per-rollout storage versus the 3 s latency goal (not met today, click to advice 3-12 s bounded by the game [verified] HANDOFF).
12. **Item use**: which items are usable in combat and whether it costs the turn (research), and the breaking change to the 22-action encoding and checkpoints (section 5a).
11. **Mode setting vs existing states**: is `Single step` (F9) kept as a visible actuator state under the two-value setting `advise`/`auto-play`? Badge dwell: 300 ms as for confirmations, or different?
10. **Dungeon/town screens**: percents there need the non-combat Brain; until then those screens show no percents (current behaviour: no advice outside battles).
