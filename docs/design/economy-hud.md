# Economy HUD design: expedition and hamlet panels (EC11s)

Date: 2026-12-15. Owner: design-lead. Status: **design proposal, nothing implemented**; this file changes no decision and no code. Work item EC11s of `docs/spec/economy-play.md` (section 11; criterion 16 of its section 8).
Inputs read for this design: `docs/spec/economy-play.md` (6.3 outputs, 7 HUD semantics, 10 O1-O3), `docs/design.md` 11, `docs/design/dd-hud.md` (4 layout, 5.1 badges, 5.6 popup HUD), `docs/design/hud-scoring.md` (2, 4, 7, 8a, 9), `docs/design/dungeon-walk.md` (HUD pattern for a non-combat screen), `crates/dd-ui/src/layout.rs` constants, `crates/dd-ui/locales/{en,ko}/hud.ftl`, and D-068, D-070, D-071 (+ D-083 as quoted in the spec) in `docs/decision-log.md`.
Note on the brief: there is no `docs/design/f10-start.md` on `origin/develop` (checked 2026-12-15). The "HUD note pattern" used here is the existing one: one badge per clickable plus short notes under the panel (`live-*`, `walk-note-*`, `live-badge-unconfirmed` keys; dd-hud 5.6 popup HUD; dungeon-walk). If that file lives on an unmerged branch, reconcile the note wording when it lands.
Tags: **[user]** stated by the user (D-068/D-070/D-071); **[design]** our proposal; **[verified]** read in the repo today; **[unverified]** needs a frame or the PC; **[placeholder]** a number that stands in for data not yet measured.

## 1. Rules this design must obey
1. **Percent = probability that this is the button to press now** [user D-068]. Percents of one decision sum to 100. They appear only on ranked rows and on badges on the clickable. No other percent on the economy panel is allowed to look like one (see 2.4).
2. **Every click has its percent badge drawn before the click** [user D-070]. A click target with no drawn badge is never clicked. The max-3-badges cap is readability only; the target about to be clicked is always drawn (hud-scoring 8a). This holds for loot items, curios, retreat, camp, upgrades, purchases, provisions, embark.
3. **Headline** has P(clear this dungeon) and P(clear the game); both read "n/a" until the simulation exists, with the "uncalibrated" badge [user D-068]. Today both are n/a [verified hud-scoring 6].
4. **Honesty (CLAUDE.md rule 3)**: a value the model cannot back is shown as "n/a" with a reason (section 6), never a default, never an earlier value. Gold-equivalents are not chances. Rule-based estimates carry the "rule estimate" label, not a percent sign (spec 7).
5. **English default catalog, Korean second; keys only here** [task]. No locale file is edited by this design; `eng-ui` copies section 9 into `crates/dd-ui/locales/{en,ko}/hud.ftl`. No label contains "fight"/"전투" as a score label (hud-scoring 9).
6. **Confirm tier is not changed by the HUD.** D-083 (quoted in the spec): curios, traps, obstacles, retreat, camp, meals, provisions, embark, dismiss, recruit, upgrades, purchases and popup choices always stay hardware-confirm. The HUD only shows it (section 7). Spec O1/O2 (widening) are undecided; default = keep confirm.

## 2. What is shown, and where it comes from
All economy outputs are the spec 6.3 outputs. Inputs are optional; a missing input gives "n/a" for that term only.

### 2.1 Expedition panel (dungeon map context)
| Line | Content | Source (spec) | Unit and label |
|---|---|---|---|
| Next press | ranked actions of this decision (continue to room X, open curio, take loot item, camp, retreat), whole percents summing to 100 | 6.3 layer 1 | percent, row bar; rule-based until a sim exists: label `eco-hint-rule` |
| Verdict | `continue`, `camp` or `retreat` with the triggering reason code | 6.3, 6.4 | words, never a number |
| Why | one reason code from the closed list (`loot_high_value`, `curio_with_key`, `curio_without_key_risky`, `light_low`, `food_low`, `stress_high`, `hp_low`, `boss_reward_ok`) | 6.3 | words |
| Loot left | expected value of reachable unvisited rooms with a range | 6.2 table 1, 6.3 `gain_estimate` | gold-eq, "rule estimate" |
| Budget | torch light, food count, party stress (average and highest) with a text flag when under the retreat rule | 6.4 inputs | numbers read from the screen/save, each may be n/a |
| Curio | only while a curio is the current decision: with-key and without-key outcome estimate side by side: expected gain (gold-eq, range), chance of a bad outcome, expected stress/HP cost | 6.2 table 3 | gold-eq plus a table fact (2.4) |

`Abandon` is never advised for economic reasons (spec 6.4), so no verdict key exists for it.

### 2.2 Hamlet panel (town context, and the prep/embark screen as one line)
| Line | Content | Source | Unit |
|---|---|---|---|
| Readiness gate | `ready`, `farm first`, `not ready` for the next quest tier, with a reason (hero levels below the bracket; P(clear) below threshold; no estimate yet) | 3.3, 6.3 layer 3 | words |
| Clock slack | weeks left before the mode limit and the death allowance (Stygian week 86, 12 deaths; Bloodmoon week 100, 16: wiki values, unverified in game) | 3.3 clocks, criterion 12 | weeks, deaths |
| Recommended upgrades | top 3 upgrades/treatments by value, each with its cost (gold, heirlooms from install data) and the percent that this is the one to press now | 3.2, 6.3 layer 2 | percent (row), cost numbers |
| Effect | expected effect on next-tier P(clear) per upgrade | 3.2 | percent with Wilson interval and "uncalibrated"; "n/a" until A5 exists |

### 2.3 Headline (both contexts)
Same box as today: "This dungeon" and "Whole game" with percent or "n/a", the source line, and the "uncalibrated" badge (`badge-uncalibrated`). Which scopes show follows the `headline_scopes` setting (hud-scoring 8). The headline never takes a value from any economy line.

### 2.4 One percent only
- The only percents that mean "press this" are in the **Next press** box and on screen badges.
- The curio "bad outcome chance" is a fact from the curio table (how many outcomes of that curio are bad given the item), not a press probability. It is written as a words-first line ("Bad outcome: 20% of table outcomes"), has no bar, no rank, no badge, and sits in the numbers box, not the action box. If no table exists the line says n/a (section 6). It does not carry the uncalibrated badge because it is a table fraction, but it carries "from table" so nobody reads it as a model forecast. [design; to confirm with `pm` since outcome weights per curio are not yet sourced.]
- Gold-eq numbers always show the unit text and a range. A point value without a range is not drawn.

## 3. Markers
- **Uncalibrated** (`badge-uncalibrated`, exists): any model probability (P(clear), effect on P(clear)).
- **Placeholder weights** (`eco-badge-placeholder`, new): shown in the headline box next to uncalibrated whenever any term in the numbers or in the ranking used a `PlanWeights` placeholder (spec section 0, O3). Today that is always. It is a separate badge because the two say different things: uncalibrated = the model has not been compared with real games; placeholder = the weights themselves are untuned guesses. Both badges are text, same shape (rounded outline), and never colour alone.
- **Rule estimate** (`eco-hint-rule`): the heading of the Next press box while ranking is rule-based (no expedition simulation), same convention as `hud-actions-hint-rule`.
- **Confirm needed** (section 7).
- **Not shown** (`live-badge-unconfirmed`, exists): if the best click's anchor is `verified: false` (all of `loot.item`, `dungeon.curio`, `dungeon.trap`, `dungeon.obstacle`, `dungeon.retreat`, `dungeon.camp`, `popup.choice` are unmeasured today [verified spec 5 and dd-act 6]), the panel shows that note and no badge; the actuator therefore has nothing to click (fail closed).

## 4. Layout at 1280x720 (normalized anchors)
Baseline: client 1280x720, scale 1.0 [verified constants `PANEL_W` 380, `PAD` 14, `GAP` 10 in `crates/dd-ui/src/layout.rs`]. The panel keeps the existing top-right placement (margin 2 % of height, width 380 px = 0.297 of width) so the "move panel" hotkey (F7) and layout sanitizing need no change. In the dungeon context the registry's map panel is bottom right at y >= 600 [verified dungeon-walk 2]; the panel therefore must end above y = 0.83 H, and the design below ends at 0.76 H.

Anchors (x, y, w, h as fractions of the client; px at 720p in brackets) [design]:
| Box | x | y | w | h | Content |
|---|---|---|---|---|---|
| A headline | 0.684 | 0.019 | 0.297 | 0.097 (70) | scopes, n/a or percent, badges |
| B numbers | 0.684 | 0.133 | 0.297 | 0.375 (270) | expedition numbers or hamlet gate + slack |
| C next press | 0.684 | 0.521 | 0.297 | 0.236 (170) | ranked rows, verdict, why, confirm tag |
Bottom of C at 0.757 H (545 px). Notes (at most 2, one line each, 11.5 px) go below C only if room remains; they are dropped first, then rows shrink, then B lines are dropped from the end, the order of dd-hud section 4. The panel never exceeds 94 % of the height.

**Max 3 boxes** (A, B, C). The numbers box (B) is the only one that differs between contexts. **Max 3 on-screen badges** plus the pending-click badge (hud-scoring 8a); badges sit on the clickable (room icon, curio, loot slot, retreat button, building), one per action.

### 4.1 Expedition, normal state (sketch, 1280x720; all values illustrative, none measured)
```
+--------------------------------------------------+  x 876..1266, y 14..84
| DD-Advisor                      [Auto-play: off] |
| Clear chance      [uncalibrated] [placeholder]   |
|  This dungeon  n/a: no expedition simulation yet |
|  Whole game    n/a: no campaign simulation yet   |
+--------------------------------------------------+
+--------------------------------------------------+  y 94..364
| Expedition                                       |
|  Loot left  ~340 gold-eq (210-480)  rule estimate|
|  Torch 62   Food 7   Stress avg 34, top 71       |
|  Light low: no   Food low: no   Stress high: yes |
|  Curio: with key  ~+120 gold-eq (60-190)         |
|         no key    ~+40  gold-eq (-80-150)        |
|  Bad outcome (table): with key 10%, no key 35%   |
+--------------------------------------------------+
+--------------------------------------------------+  y 374..545
| Next press            rule estimate (not a win%) |
|  1  Open curio with key   [CONFIRM]        54%   |
|  2  Walk to hallway 3                      38%   |
|  3  Retreat               [CONFIRM]         8%   |
|  Verdict: continue   Why: curio with key         |
|  Plan: click key (inventory 2), then curio       |
+--------------------------------------------------+
 on screen: badge "1 - 54%" on the curio, "2 - 38%" on hallway 3,
            "3 - 8%" on the retreat button (only if its anchor is verified)
```
Each row percent is the whole-percent value; the three rows plus any "other: x%" line sum to 100. Two-click actions (key then curio) show "Plan: ..." with both targets, like `live-plan-two-pct`.

### 4.2 Hamlet, normal state
```
+--------------------------------------------------+
| DD-Advisor                      [Auto-play: off] |
| Clear chance      [uncalibrated] [placeholder]   |
|  This dungeon  n/a: no expedition simulation yet |
|  Whole game    n/a: no campaign simulation yet   |
+--------------------------------------------------+
+--------------------------------------------------+
| Hamlet                                           |
|  Next quest tier:  FARM FIRST                    |
|  Why: hero levels below the bracket (2 of 4)     |
|  Slack: 41 weeks (limit 86, now week 45)         |
|  Deaths so far: 3 of 12                          |
|  Effect on next-tier clear: n/a: no simulation   |
+--------------------------------------------------+
+--------------------------------------------------+
| Next press            rule estimate (not a win%) |
|  1  Upgrade Blacksmith    1200 g  [CONFIRM] 46%  |
|  2  Treat stress (Abbey)   450 g  [CONFIRM] 31%  |
|  3  Recruit hero          [CONFIRM]         19%  |
|  other: 4%                                       |
+--------------------------------------------------+
```
Gate wording is a three-state pill with text: `READY`, `FARM FIRST`, `NOT READY`, drawn with different outline shapes (solid, double, dashed) so it reads without colour. "Not ready" means a hard block (no estimate, or bracket far off, or clock out of slack); "farm first" means a lower-tier quest is advised.

## 5. States
| State | Expedition / hamlet panel | Badges and clicking |
|---|---|---|
| normal | as 4.1 / 4.2 | top 3 + pending click drawn |
| partial inputs (e.g. torch unreadable) | the affected line reads "n/a" with its reason; other lines stay; the verdict falls back to the rows that do not need it, or to "n/a: not enough inputs" | unchanged |
| uncalibrated (always today) | both badges visible; probabilities carry "uncalibrated"; rule estimate heading | unchanged |
| error (estimate invalid, planner failed) | box C shows `eco-error-estimate`; rows hidden; box B keeps readable inputs | no ranked action, no badge, nothing to click |
| anchor unverified | note `live-badge-unconfirmed`; the row stays in the list (so advice mode still tells the player what to do) | no badge, no click |
| waiting for confirm (auto-play) | the pending row is marked `[CONFIRM]` and box C adds `eco-confirm-needed` | click only after the hardware confirm and the badge dwell |
| hidden | section 8 | none |

## 6. n/a reasons (closed list)
A line shows "n/a" plus exactly one reason key; reasons are never combined and never guessed [design]:
| Key | Meaning | Typical lines |
|---|---|---|
| `eco-na-table-loot` | no loot table for this dungeon/region | Loot left |
| `eco-na-table-curio` | no curio table (spec criterion 3: verdict "n/a: no curio table") | curio estimate |
| `eco-na-table-dungeon` | no dungeon room table | Loot left, Retreat advice |
| `eco-na-table-upgrade` | no upgrade price/effect table | upgrade rows |
| `eco-na-unmeasured` | the mechanic or click anchor is not measured yet (E-ECO-1..6, M-ACT-n) | retreat cost, trap/obstacle cost, curio click |
| `eco-na-nosim` | the needed simulation does not exist | headline, effect on P(clear), gate threshold |
| `eco-na-unread` | the game value could not be read (torch, food, stress) | Budget terms |
| `eco-na-mode` | mode or DLC set unknown, clock limits not known | Slack |
| `eco-na-nokey` | not an error: no matching key in the pack, with-key row not applicable | curio with-key row |
A table that exists but covers too few samples is not a reason in v0; the row shows its range and the "rule estimate" label.

## 7. Confirm-needed marker (curio, trap, obstacle, retreat, camp, spend)
- Applies to every action D-083 keeps at hardware confirm. The class comes from the action classification (spec criterion 5, 10), never from the HUD's guess; an unclassified action is treated as confirm.
- **Row marker**: the text tag `[CONFIRM]` (`eco-tag-confirm`) after the label, with a lock glyph drawn as a shape (not an icon font), shown in both modes. In advice mode it means "you press this yourself; auto-play would stop for confirmation"; in auto-play it is the state the actuator waits in.
- **Box C line** (auto-play only): `eco-confirm-needed` = "Waiting for your confirm: { $action }" with the action name key (`eco-action-*`). It uses the existing hardware-confirm hotkey text (`hotkey-confirm`) and the existing gate reasons (`gate-needs-confirm`, `gate-denied-*`); this design adds no new hotkey and no new gate.
- **On-screen badge**: the badge of a confirm-tier action has a double outline and the suffix "C"; the percent is unchanged. The badge must be drawn and have dwelled before the confirm is accepted (D-070), so the player always sees the number first.
- **Irreversible** (`eco-tag-irreversible`): shown on spend, upgrade, dismiss, sell, curio open, retreat, i.e. everything `dd-core` classes irreversible; it is a words tag in the advice-mode hint when the player has to confirm in-game themselves. Never the sole indicator of confirm.
- Reversible actions of the D-083 tier (walking, panel switch, quest choice, party arrangement, trinket equip) carry no marker.

## 8. Hiding rules
Context comes from the screen reader (combat, dungeon, popup, town, unknown) [verified dd-hud 5.2/5.6].
| Context | Economy panel | Badges |
|---|---|---|
| combat | hidden entirely; the existing combat panel (hud-scoring 5) is shown; item use stays the D-071 combat action with its existing keys | combat badges as today |
| popup (any, including loot window and tutorial popup) | hidden (it would cover the close X at top right and the loot window) | the popup's own badges only (close X `1 - 100%` as dd-hud 5.6; loot window: take-all / item rows with their percents once those anchors are measured) |
| dungeon map | expedition panel (4.1) | curio, room, retreat, camp badges, max 3 + pending click |
| town / prep / embark | hamlet panel (4.2); on prep/embark one line "Next quest tier: ..." plus embark badge | building badges, max 3 + pending click |
| unknown / transition | hidden (never show the last panel over an unknown screen) | none |
| game minimized, not visible, cloaked, closed | hidden (dd-hud 2) | none |
| overlay present failed / frame older than state version | panel hidden or stale-marked; no badge counts as shown (D-070 fail closed) | none |
The loot window covers the middle of the screen in play tests [verified dd-hud 5.1 "hides outside battles ... covered the game's loot and result windows"], which is why the panel is hidden during popups rather than moved.

## 9. Readability and accessibility
Sizes are scaled by client height / 720 (`min_scale = 0.85 * dpi / 96`), as today [verified dd-hud 2].
- **At most 3 boxes**, at most 3 badges plus the pending click, at most 3 rows in Next press plus an "other: x%" line, at most 2 notes. Line budget: box B at most 7 lines at 720p; extra lines are dropped from the end (lowest-value first: stress detail, then budget flags), never shrunk below the minimum.
- **Type sizes at 720p (px) [design, reusing existing constants]**: panel title 17, section header 12 (semi-bold, upper-case not used), body 14, percent figures 15 (semi-bold), source/notes 11.5 (existing `SMALL_PX`, used only for the source line and notes, never for a number the player acts on), badge number 15 or larger. Nothing smaller than 11.5 px at scale 1.0. At 4K (scale 3.0) these are 52/36/42/45/34 px; at 100-200 % DPI the min-scale rule keeps 720p-window text at 0.85 or more of the base size. 720p is the tightest case: the three-box stack must still fit in 545 px (section 4); if the Korean catalog or large scale needs more, lines are dropped, not the font shrunk.
- **Contrast**: text on the panel backing at least 4.5:1 (body) and 3:1 (large figures, outlines) against the worst-case game pixels behind the backing; requires a backing alpha high enough for a bright scene. The backing alpha and colours are `eng-ui` values to be checked by a contrast test with a white and a black test background; this design claims no measured ratio [unverified].
- **Not colour alone**: every state has a word or shape: gate pill (solid / double / dashed outline plus words), confirm (`[CONFIRM]` text plus double outline), low flags (words "low"/"ok"), rank outlines (gold/silver/bronze plus the number and the rank digit). Colours only reinforce.
- **No motion, no blinking**; numbers update at most once per advice record (no flicker; same fixed-seed rule as hud-scoring 10.3). Dwell 300 ms before a click (D-070 proposal).
- **Korean**: Hangul needs the fallback font [verified dd-hud 7]; Korean strings are typically shorter in characters but wider per glyph, so every key has a length budget (section 10 column "max"), lines ellipsize, and a golden at 1280x720 in Korean is required.
- **Input**: the overlay is click-through and never takes focus, so there is no keyboard focus order and no screen-reader tree; the HUD is visual only. Honest limitation for users who need assistive technology; the logs (`advice.jsonl`) carry the same text.
- **Units spelled out**: "gold-eq" is explained once in the settings/help text (`eco-help-gold-eq`), because "gold-equivalent" is our term (heirlooms converted by a placeholder weight).

## 10. Message keys (proposed; en default, ko second)
Rules: Fluent syntax; variables in braces; ko wording is a translator proposal; the existing test "ko uses only keys that exist in en" covers typos. "max" = proposed length budget in characters for the en text (ko budget the same in full-width cells).
Existing keys reused unchanged: `hud-title`, `hud-section-headline`, `headline-expedition`, `headline-campaign`, `headline-na-expedition`, `headline-na-campaign`, `badge-uncalibrated`, `hud-pct`, `hud-pct-below`, `hud-pct-other`, `hud-actions-hint-rule`, `mode-*`, `gate-*`, `hotkey-confirm`, `live-badge-unconfirmed`, `live-plan-two-pct`, `live-plan-one-pct`, `live-near-tie`, `action-retreat`.

### 10.1 Sections, badges, hints
| Key | en | ko | max |
|---|---|---|---|
| `eco-section-expedition` | Expedition | 원정 | 14 |
| `eco-section-hamlet` | Hamlet | 마을 | 14 |
| `eco-section-next` | Next press | 다음 행동 | 18 |
| `eco-hint-rule` | rule estimate, not a win chance | 규칙 추정, 승률 아님 | 34 |
| `eco-badge-placeholder` | placeholder weights | 임시 가중치 | 20 |
| `eco-help-gold-eq` | gold-eq: gold plus heirlooms and trinkets converted with placeholder weights | 골드 상당: 가문 유물과 장신구를 임시 가중치로 환산한 골드 | 80 |
| `eco-error-estimate` | No advice: the estimate failed | 추천 없음: 추정 실패 | 36 |

### 10.2 Expedition panel
| Key | en | ko | max |
|---|---|---|---|
| `eco-loot-left` | Loot left: about { $value } gold-eq ({ $low } to { $high }) | 남은 전리품: 약 { $value } 골드 상당 ({ $low }~{ $high }) | 48 |
| `eco-budget-torch` | Torch { $value } | 횃불 { $value } | 12 |
| `eco-budget-food` | Food { $value } | 식량 { $value } | 12 |
| `eco-budget-stress` | Stress avg { $avg }, top { $max } | 스트레스 평균 { $avg }, 최고 { $max } | 30 |
| `eco-flag-light` | Light: { $state } | 빛: { $state } | 16 |
| `eco-flag-food` | Food: { $state } | 식량: { $state } | 16 |
| `eco-flag-stress` | Stress: { $state } | 스트레스: { $state } | 18 |
| `eco-flag-low` | low | 부족 | 8 |
| `eco-flag-high` | high | 높음 | 8 |
| `eco-flag-ok` | ok | 양호 | 8 |
| `eco-curio-with-key` | Curio with key: about { $value } gold-eq ({ $low } to { $high }) | 열쇠 사용 시: 약 { $value } 골드 상당 ({ $low }~{ $high }) | 52 |
| `eco-curio-no-key` | Curio without key: about { $value } gold-eq ({ $low } to { $high }) | 열쇠 없이: 약 { $value } 골드 상당 ({ $low }~{ $high }) | 54 |
| `eco-curio-bad` | Bad outcome, from table: with key { $with }%, without { $without }% | 나쁜 결과(표 기준): 열쇠 { $with }%, 없이 { $without }% | 58 |
| `eco-curio-bad-one` | Bad outcome, from table: { $value }% | 나쁜 결과(표 기준): { $value }% | 40 |
| `eco-curio-cost` | Expected cost: stress { $stress }, HP { $hp }% | 예상 손실: 스트레스 { $stress }, 체력 { $hp }% | 44 |

### 10.3 Verdict and reasons
| Key | en | ko | max |
|---|---|---|---|
| `eco-verdict` | Verdict: { $verdict } | 판단: { $verdict } | 24 |
| `eco-verdict-continue` | continue | 계속 진행 | 12 |
| `eco-verdict-camp` | camp | 야영 | 12 |
| `eco-verdict-retreat` | retreat | 후퇴 | 12 |
| `eco-why` | Why: { $reason } | 이유: { $reason } | 40 |
| `eco-reason-loot-high-value` | high-value loot ahead | 가치 높은 전리품이 앞에 있음 | 34 |
| `eco-reason-curio-with-key` | curio opens well with your key | 열쇠로 열면 유리함 | 34 |
| `eco-reason-curio-without-key-risky` | curio is risky without a key | 열쇠 없이는 위험함 | 34 |
| `eco-reason-light-low` | torch light is low | 횃불 빛이 부족함 | 34 |
| `eco-reason-food-low` | food is low | 식량이 부족함 | 34 |
| `eco-reason-stress-high` | party stress is high | 파티 스트레스가 높음 | 34 |
| `eco-reason-hp-low` | party health is low | 파티 체력이 낮음 | 34 |
| `eco-reason-boss-reward-ok` | the boss reward is worth it | 보스 보상이 충분함 | 34 |

Note for the translator: the ko strings that say "상호작용물" (curio) should use the game's own Korean term for curios, which we have not read from the game [unverified]; do not use the word for trinket. Names of items, curios and buildings come from the game's internal IDs and display text, never from these keys (CLAUDE.md i18n).

### 10.4 Hamlet panel
| Key | en | ko | max |
|---|---|---|---|
| `eco-gate-title` | Next quest tier: { $state } | 다음 퀘스트 단계: { $state } | 36 |
| `eco-gate-ready` | READY | 준비됨 | 12 |
| `eco-gate-farm` | FARM FIRST | 먼저 파밍 | 12 |
| `eco-gate-notready` | NOT READY | 준비 안 됨 | 12 |
| `eco-gate-why-bracket` | Why: hero levels below the bracket ({ $n } of { $total }) | 이유: 영웅 레벨이 단계 기준 미달 ({ $total }명 중 { $n }명) | 48 |
| `eco-gate-why-clear` | Why: estimated clear chance is below the threshold | 이유: 추정 클리어 확률이 기준 미만 | 48 |
| `eco-gate-why-clock` | Why: not enough weeks or deaths left | 이유: 남은 주 수 또는 사망 허용치 부족 | 48 |
| `eco-gate-why-noestimate` | Why: no estimate yet | 이유: 아직 추정 없음 | 48 |
| `eco-slack` | Slack: { $weeks } weeks (limit { $limit }, now week { $week }) | 여유: { $weeks }주 (한도 { $limit }주, 현재 { $week }주차) | 52 |
| `eco-deaths` | Deaths so far: { $n } of { $limit } | 지금까지 사망: { $n } / { $limit } | 36 |
| `eco-effect` | Effect on next-tier clear: { $value }% | 다음 단계 클리어에 미치는 효과: { $value }% | 46 |
| `eco-upgrade-row` | { $name }  { $cost } | { $name }  { $cost } | 40 |
| `eco-cost-gold` | { $value } gold | 골드 { $value } | 12 |
| `eco-cost-heirloom` | { $value } heirlooms | 가문 유물 { $value } | 18 |

### 10.5 n/a reasons
| Key | en | ko |
|---|---|---|
| `eco-na` | n/a: { $reason } | 해당 없음: { $reason } |
| `eco-na-table-loot` | no loot table | 전리품 표 없음 |
| `eco-na-table-curio` | no curio table | 상호작용물 표 없음 |
| `eco-na-table-dungeon` | no dungeon table | 던전 표 없음 |
| `eco-na-table-upgrade` | no upgrade table | 업그레이드 표 없음 |
| `eco-na-unmeasured` | not measured yet | 아직 측정 안 됨 |
| `eco-na-nosim` | no simulation yet | 시뮬레이션 없음 |
| `eco-na-unread` | not read from the game | 게임에서 읽지 못함 |
| `eco-na-mode` | game mode unknown | 게임 모드 알 수 없음 |
| `eco-na-nokey` | no matching key in the pack | 맞는 열쇠 없음 |

### 10.6 Confirm and action names
| Key | en | ko |
|---|---|---|
| `eco-tag-confirm` | CONFIRM | 확인 필요 |
| `eco-tag-irreversible` | cannot be undone | 되돌릴 수 없음 |
| `eco-confirm-needed` | Waiting for your confirm: { $action } | 확인 대기 중: { $action } |
| `eco-action-curio` | open curio | 상호작용물 열기 |
| `eco-action-trap` | handle trap | 함정 처리 |
| `eco-action-obstacle` | clear obstacle | 장애물 치우기 |
| `eco-action-retreat` | retreat | 후퇴 |
| `eco-action-camp` | camp | 야영 |
| `eco-action-spend` | spend gold | 골드 사용 |
| `eco-action-upgrade` | buy upgrade | 업그레이드 구매 |
| `eco-action-provision` | buy provisions | 보급품 구매 |
| `eco-action-embark` | embark | 출발 |
| `eco-action-recruit` | recruit hero | 영웅 모집 |
| `eco-action-dismiss` | dismiss hero | 영웅 해고 |
| `eco-action-loot` | take loot | 전리품 획득 |
| `eco-action-room` | walk to { $area } | { $area }(으)로 이동 |
Korean wording above avoids the word for "fight" everywhere.

## 11. Tests for implementation (for `eng-ui` and `qa-lead`; no code here)
1. Golden scenes at 1280x720 (en and ko with the fallback font): expedition normal, expedition all-n/a, hamlet `READY`, `FARM FIRST`, `NOT READY`, confirm-needed row, unverified-anchor note. Reviewed by hand, never regenerated blindly.
2. Percent rows plus "other" sum to 100; the curio "bad outcome" line never appears in box C and has no bar; every economy number without a range is not drawn.
3. Every key above exists in en; ko has the same keys and placeholders; no value used as a score label contains "fight"/"전투".
4. Fail closed: hidden panel in combat/popup/unknown; no badge for unverified anchors; the pending-click badge is always drawn; advice mode and auto-play give identical numbers.
5. Layout: three boxes fit in 0.76 H at scale 1.0 and at 0.85; at 4K the same anchors scale; overflow drops lines from the end.
6. Contrast test on white and black backgrounds (4.5:1 body, 3:1 large).

## 12. Open items [unverified]
- The dungeon and town screens' real element positions beyond the registry's map panel (bottom right) were not measured; if the top-right panel covers a needed element (hero portraits, building names), the corner is configurable but the default may need to change after E-ECO-5 frames.
- Whether the curio "bad outcome" fraction can be sourced per (curio, item) from install data (spec 6.2 table 3, EC1/EC2); until then it reads n/a.
- Whether "gold-eq" with a range is understandable to the investor; alternative is rank only (no gold-eq numbers) until O3 weights are tuned. Decision for `pm`/investor; default here shows ranges with the rule-estimate label.
- Whether hamlet percents may be shown while treatment slots and the roster state are only partly read; the rows would then show "n/a: not read from the game".
- Safety review: this design adds no input path, but the confirm marker is safety-relevant display; flag to `security-reviewer` with the EC10s anchor work.
