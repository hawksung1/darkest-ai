# Spec: economy play (loot, curios, hamlet growth, campaign progression)

Owner: pm. Status: **proposal for CEO approval** (the CEO owns priorities; this file changes no roadmap text).
Date: 2026-12-14. Trigger: investor correction 2026-12-14 23:39 KST.
Companion research (another agent, reference only, not duplicated here): `docs/research/dd1-economy-progression.md` (by a researcher; may still be in progress, check `docs/research/INDEX.md`; numbers below that depend on it stay tagged `[unconfirmed]` until it lands).

## 0. Basis (reconciled against `origin/develop`, 2026-12-14)
- The first draft was written in a stale checkout and called several facts unconfirmed. They are now checked in the repo: `crates/dd-plan` exists (design `docs/design/planner.md`; modules `town`, `prep`, `dungeon`, `camp`, `camp_skills`, `campaign`, `campaign_sim`, `economy` (gold/heirloom arithmetic and upgrade ordering), `router`, `plan_live`, `headline`, `kernel`, `party`, `provision`, `quirks`, `decision`, `world`, `exped/{mod,provision,sim}`, and since EC3 `reward` (types only, see section 13); the planner is still rule-phase, loot value and curio EV are not in any planner module that is wired); `crates/dd-act` and `docs/design/dd-act.md` exist with the click-target inventory (section 6 there); D-068, D-070 and D-083 rows exist in `docs/decision-log.md`.
- Facts used from those rows (read, not recalled): D-068/D-070 (HUD percent = probability that this is the button to press now, summing to 100 per decision; every click has its badge and number drawn first). D-083 (investor answer 2026-12-14): the hardware-confirm-free auto tier widens to **reversible actions only** (dungeon walking never into the boss room, panel switches, choosing a quest, arranging the party, equipping trinkets); curios, traps, obstacles, retreat, camp, meals, provisions, embark, dismiss, recruit, upgrades, purchases and popup choices **always** stay hardware-confirm; widening is off by default, spare slot only, and approved but not yet applied (waits for the dd-act security blockers).
- Still unconfirmed: the contents of `docs/research/dd1-economy-progression.md`, and every `PlanWeights`/threshold value (placeholders). No game rule is invented. Every number is either sourced (path or URL named), or marked `[unconfirmed]`/`[guess]`, or is a placeholder weight (data, not code).
- Status of this file: proposal in a PR; it changes no roadmap text and no decision. Nothing here is accepted until the CEO and, where it touches safety or permissions, the investor record it.

## 1. Problem
The AI plays fights, but it does not understand what the game is for. Darkest Dungeon 1 is a meta-loop: go into a dungeon, pick up loot, open curios and chests on the map, earn as much currency as possible (gold, heirlooms, trinkets), come back, spend it on hamlet upgrades and hero strength, then clear harder dungeons. Clearing a dungeon is not "reach the boss". Today the planner scores expeditions by goal-met-and-survived and has no value for loot, curios or the resources the hamlet needs. A party that walks straight to the boss and fights well still starves the economy and falls behind the difficulty curve.

## 2. Users
- The investor: wants a full unattended clear (D-057: hardest mode, all story DLCs) that beats human reference runs.
- The advisor user: wants a HUD that says "pick this up / open that curio / retreat now" with a reason in economy terms.
- Internal: planner, simulator and training authors who need a single objective definition to optimise and to test against.

## 3. The objective, in three layers
Each layer's output is the next layer's input. All three are expressed as decision outputs with whole percents (HUD semantics, section 7); none claims a calibrated win chance (a "uncalibrated" badge stays until `docs/design/calibration.md` step 5 passes, per sprint-2 2.3).

### 3.1 Layer 1: per-expedition objective
Maximise **expected resource gain minus risk**, subject to the party coming back usable.
- Gains: gold, heirlooms (busts, deeds, portraits, crests), trinkets, consumed-provision savings, and "strength-relevant" side effects (stress relief and heals from curios, quirk removal).
- Risks and costs: torch light and food spent, stress and HP lost, hero death probability, afflictions, party wipe, plus the opportunity cost of time (week clock, D-057 mode limits).
- Decisions it governs: pick up loot (yes/no per item when space is limited), open a curio (with which item, or not at all), take an optional room or hallway, clear an obstacle (shovel vs by hand), camp or not, **retreat timing** (torch / food / stress / HP thresholds), when to push to the boss.
- Objective is not "reach the boss". Reaching the boss is one option inside the layer, valued by the quest reward plus progression (3.3), not a default.

### 3.2 Layer 2: hamlet objective
Convert resources into long-term strength.
- Decisions: building and hero-skill/equipment upgrade order with gold and heirlooms, stress treatment and disease/quirk treatment slots (Abbey, Tavern, Sanitarium), recruit and dismiss, trinket buy/sell/equip, provisions to buy for the next quest, roster levelling by bracket.
- Objective: maximise the expected P(clear next-tier dungeon) per resource spent, using the expedition simulator as the evaluator, under budget limits (never overspend, treatment slot limits).

### 3.3 Layer 3: campaign objective
Progress to harder dungeons **only when party strength supports it**, up to the Darkest Dungeon on the hardest mode with all story DLCs (D-057; Stygian, with Bloodmoon as the fallback; Butcher's Circus excluded).
- Decisions: quest difficulty and region order, when to enter a boss, when to farm lower tiers, when to enter the final dungeon.
- Rule: a harder-tier quest is chosen only if the party meets the bracket (hero levels) and the model's estimated P(clear) is above a threshold set in data (`PlanWeights`; placeholder, unconfirmed). Otherwise the planner chooses a farming quest or a hamlet action and says why.
- Clocks: week and hero-death limits of the active mode (D-057/roadmap Phase 7: Stygian week 86 and at most 12 deaths; Bloodmoon week 100 and 16; both from the wiki, unverified in-game). Farming time has a price in weeks.

## 4. Scope and non-goals
In scope: objective definition, reward model inputs/outputs, the mapping to code and the HUD, acceptance criteria, live experiments, work order.
Non-goals: writing code; changing `enforce_legal`, the ConfirmGate deny-list or any permission (investor decision O1 below); calibrating win probabilities (A5 owns that); Butcher's Circus; inventing rule values.

## 5. What exists and what is missing (map to code)
| Area | Today (source) | Gap for economy play |
|---|---|---|
| Action kinds `dd-core` | `Walk`, `Interact`, `UseItem`, `Camp`, `CampSkill`, `Retreat`, `Abandon`, `DiscardItem`, `EnterBoss`, `Embark`, `Recruit`, `DismissHero`, `Spend`, `Upgrade`, `SellItem`, `DialogChoice` (`crates/dd-core/src/action.rs`), plus the D-079 kinds `Navigate`, `ChooseQuest`, `SetParty`, `Equip`, `Provision`, `Meal`, `EndCamp`, `Treat`. No separate "loot pickup" kind. | dd-act already maps loot pickup to `interact` with `object loot` (popup) and `dialog_choice take_all`; whether a separate kind is needed is open (section 12). `Interact`, `DiscardItem`, `Retreat`, `SellItem` are irreversible; `auto_eligible` is combat-only. `UseItem`, `Camp` and `CampSkill` are classed reversible in `is_irreversible` (a documented inconsistency in the source) but are never auto-eligible in any phase, so D-083's "camp always hardware-confirm" holds through `auto_eligible_reversible`. |
| Planner `dd-plan` (`docs/design/planner.md`; module list in section 0) | Goal = met and party back (planner Q1). `economy.rs` does gold/heirloom arithmetic and upgrade ordering only. The expedition simulator has its own ledger, `dd_plan::exped::LEDGER` (20 mechanics): light loss, torch use, light bands, corridor hunger, camp meal, camp ambush, kernel fights, HP carry-over, movement, provisioning are `Approximated`; `Curio`, `Trap`, `Obstacle`, `Boss`, `VoluntaryRetreat`, `CampSkills`, `Afflictions`, `HungerFirstEntry`, `ShamblerAmbush` are `Unsupported` (n/a). There is no loot, gold, heirloom or trinket mechanic row at all. `PlanWeights` did not exist (planner.md T0-b listed it, S0 did not do it) until EC3. No loot value in a wired module, no curio EV, no wired retreat rule. | Reward model (section 6); retreat rule; objective weights. |
| `dd-sim` economy | Fidelity ledger (`docs/design/dd-sim.md` 11) already has rows for torch (M), light bands (A), combat retreat (A, the in-fight button only), equipped trinkets (A; `trinkets` appears in `omitted` only for an unresolved trinket), camp meals (A), obstacle clearing (A) and combat items (A). Loot is ignored in fights (`summon_can_spawn_loot`). No dd-sim row exists for gold, heirlooms, curio outcomes, hunger or dungeon retreat. | Rows for gold, heirlooms, curio outcomes, hunger, loot and dungeon retreat (in `dd_plan::exped::LEDGER` and, where a fight is involved, in dd-sim). Each must reach `modelled` or `approximated` with a switch (sprint-2 A7b/c/d). |
| Town (A4) | Rule phase only: spend, treatment slots, recruit/dismiss. | Value of a purchase = delta P(clear next tier) from the expedition/campaign sim (A5). |
| `dd-act` / click inventory (`docs/design/dd-act.md` 6) | Registry targets: `loot_take_all` (popup, ui, position verified, sub-screen PopupLoot, plan `dialog_choice take_all`), `inventory_1..4` (dungeon, COMMIT, verified; 5..16 unverified), `retreat` (combat, COMMIT, unverified). Own targets, all unmeasured: `loot.item` 1-8 (popup, play, M-ACT-4), `dungeon.curio` / `dungeon.trap` / `dungeon.obstacle` (COMMIT, M-ACT-4), `dungeon.retreat` (COMMIT, M-ACT-6), `dungeon.camp` (COMMIT, M-ACT-7), `popup.choice` 1-4 (COMMIT, M-ACT-2), `dungeon.panel_inventory`, `dungeon.hero` 1-4 (M-ACT-5). Plans (6.3): `interact` loot = loot item `slot + 1` in a popup; `interact` curio/trap/obstacle = [inventory slot], object (COMMIT); `abandon` = retreat button; `discard_item` is not mapped. | Mapping of this spec: loot pickup = `loot_take_all` / `loot.item` (loot window, M-ACT-2/4); curio open with an item = `inventory_n` then `dungeon.curio` (needs `dungeon.hero` only for item targets); chest = `dungeon.curio` (a chest is a curio, same measurement); retreat = `dungeon.retreat`. Every target above stays refused (fail closed) until measured per M-ACT-2/4/5/6 and reviewed. A walk that ends next to a curio needs the reader fact `hazard_in_path` (M-ACT-3/4). |
| Safety | ConfirmGate deny-list covers retreat, abandon, risky curios, discarding loot, boss entry (roadmap Phase 4). D-083 (reversible tier only; curio opening, trap/obstacle handling and retreat stay hardware-confirm, see section 0). In `dd-core` `Interact`, `Retreat`, `Abandon`, `DiscardItem`, `SellItem` are irreversible and not in `auto_eligible_reversible`. | O1, O2. |
| HUD | Whole percents, uncalibrated badge, `ScoreKind` (`docs/design/dd-hud.md`; D-068/D-070). | Economy outputs must fit the same semantics (section 7). |

## 6. Minimal reward model (inputs and outputs only, no code)
All inputs are optional; a missing input gives "n/a" for that term (rule 3), never a default.

### 6.1 Inputs (per decision point)
- Party: per hero HP, max HP, stress, afflictions/virtues, quirks, level, class, trap resist, scouting, equipped trinkets.
- Expedition: dungeon region, difficulty tier, quest goal, rooms visited/unvisited with type (battle, curio, trap, obstacle, hallway, boss, entrance), known-vs-unknown room content (map `knowledge`, meaning unverified, experiment X4), distance to exit, torch light level, food count, inventory with free slots, items on hand (key, shovel, holy water, bandage, antivenom, herbs, torch).
- Wallet and hamlet: gold, heirlooms, building levels, treatment slots, roster, mode clocks (week, deaths).
- Mode: Darkest / Radiant / Stygian / Bloodmoon, DLC set.

### 6.2 Value tables (data, not code; each row tagged with source)
1. **Loot value per room type**: expected gold, heirloom and trinket value of a room, as a distribution by room type and region. Source: install data `loot/`, `dungeons/` (typed loaders A11; schema check B12) first; wiki second; live observation log third. Until sourced: "n/a".
2. **Loot value per item**: gold value, heirloom value (in gold-equivalent via a weight, `PlanWeights`, placeholder), inventory slot cost, stackability.
3. **Curio EV table** keyed by curio ID: for each (item provided or none) an outcome distribution: loot, heal, stress change, quirk gain/loss, disease, bleed/blight, summon, light change. Source: install `curios/` data (`docs/research/rules-batch1-curios-town-camp.md` 1: tables are in the install data; the wiki page is large). Known qualitative rules, tagged [community]/[verified-wiki] in that file: a key opens locked containers with loot-heavy outcomes; with no matching provision the outcome is random and can be negative; some quirks and afflictions force an interaction. Output per curio: EV in gold-equivalents, variance, P(negative outcome), expected stress and HP cost; with key item and without it, side by side.
4. **Trap and obstacle costs**: trap damage as percent of max HP, stress to a random member, disarm chance by class (about 10% base, 40% for three classes, 50% Grave Robber, [community]); obstacle by hand = 20% max HP, 15 stress, 20 light [verified-wiki]; shovel costs one shovel. Per-hero vs per-party application is [unconfirmed] (E-TRAP, E-OBST).
5. **Resource costs**: torch light per step and per explored area (E-LIGHT), food per hunger prompt (E-HUNGER), camp meal cost (dd-sim `camp.rs`), stress per fight and per room.
6. **Retreat/abandon cost**: lost remaining loot, quest reward forfeited, and effects of retreating (documented rule values to be confirmed; research first).

### 6.3 Outputs
- Per candidate action at a decision point: `gain_estimate` (gold-equivalents, with a range), `risk_estimate` (P(hero death), expected stress, expected HP loss, P(wipe)), `resource_cost` (light, food, items, slots), `net_value`, and a reason code from a closed list (e.g. `loot_high_value`, `curio_with_key`, `curio_without_key_risky`, `light_low`, `food_low`, `stress_high`, `hp_low`, `boss_reward_ok`).
- Layer 1 output: a ranked list of dungeon actions as whole percents summing to 100 (HUD semantics) plus the single retreat verdict (continue / camp / retreat / abandon) with the triggering reason code.
- Layer 2 output: ranked hamlet tasks with their expected effect on next-tier P(clear) and spend, flagged irreversible where applicable.
- Layer 3 output: next quest recommendation with "ready / farm first / not ready" and the reason.

### 6.4 Retreat rule (inputs/outputs)
Inputs: torch level, food, party stress and HP distribution, remaining unvisited value on the map (6.2), distance to exit, camp availability, boss reward. Output: `continue | camp | retreat`. The rule compares `expected gain of continuing` (value of reachable rooms discounted by P(death or wipe)) against `loss from stopping`. Thresholds are `PlanWeights` placeholders, to be tuned by simulation paired seeds and then measured in the live game (section 8). It never chooses `Abandon` for economic reasons without O1 confirm.

## 7. HUD semantics (D-068/D-070, rows in `docs/decision-log.md`)
- Whole percents summing to 100 across ranked tasks; the next-click percent equals the sum over live tasks (sprint-2 A3 criterion 2).
- Economy numbers (gain estimates, net values) are shown as gold-equivalents or "n/a", never as a "chance". Only probabilities in the model (P(clear)) use percent, always with the "uncalibrated" badge and source line until calibrated (dd-hud.md line 40).
- Rule-based scores carry the rule-score label, not a percent sign (dd-hud.md `ScoreKind`, review M-2).
- Every new string goes through the message-key catalog (CLAUDE.md i18n).

## 8. Acceptance criteria (numbered; QA evidence named)
Common: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` all exit 0 (QA pastes the three exit codes); no game file or save in the repo; unverified constants are `PlanWeights` fields tagged [unverified]; a `None` input yields "n/a".

**Layer 1 (expedition)**
1. Objective is stated as data: `dd_plan::reward::PlanWeights` (EC3; this spec's earlier name `ExpeditionObjective` is dropped) has weights for gold, heirloom, trinket, stress, HP, death, wipe, light, food, time; each has a documented source or [unverified] tag (`WeightField::source`). Evidence: rustdoc list and a test that fails if a weight lacks a tag (`placeholder_weights_are_tagged_and_uncalibrated`).
2. Loot value: for 5 hand-built dungeon fixtures (rooms with known loot) the planner prefers picking up and detouring to a high-value room when the party is healthy, and skips it when torch or food is below the retreat rule. Evidence: 5 named tests, expected action printed.
3. Curio EV: for 3 fixture curios from install-schema-shaped synthetic data, the model prints EV with key and without key; with key EV is higher when the table says so; with a missing table the verdict is "n/a: no curio table" (never a guess). Evidence: test names plus the printed table.
4. Retreat rule: on a paired-seed expedition simulation (N reported, Wilson 95% interval of the difference), the economy-aware policy beats "go straight to boss" on mean resource gain per expedition and does not exceed it in hero deaths by more than a threshold set by the CEO (default: no worse than the baseline, interval excludes a worse result; unconfirmed). Evidence: `cargo run --release -p dd-plan --example econ_ab` output.
5. Every curio opening, trap disarm and obstacle action is classified irreversible/confirm per O1 resolution; a test lists each action kind and its class and fails on an unclassified one.
6. `enforce_legal` is the single exit for every economy action (router test names the path); a loot or curio action not legal on the current screen is rejected (test).

**Layer 2 (hamlet)**
7. Spend tasks never exceed gold/heirloom wallet or slot limits (property test over random wallets, as sprint-2 A4 1).
8. Upgrade order: for 3 hand-built hamlet states the planner's choice differs from a fixed-order baseline and wins on paired campaign-sim seeds, or the test reports "n/a: A5 not ready". Evidence: printed intervals.
9. Heal/de-stress/recruit/dismiss tasks appear with the `source-plan-rule` label and "uncalibrated" flag while the sim is not calibrated (test on the model output).
10. Dismiss, sell, permanent upgrades are flagged irreversible for ConfirmGate (test against the action classification).

**Layer 3 (campaign)**
11. "Ready / farm first / not ready" output exists for a quest tier; for a fixture party below the bracket the planner never selects the harder quest (test); above the bracket and above the P(clear) threshold it may.
12. Clock awareness: with week and death limits of Stygian and Bloodmoon as data, the planner reports slack in weeks and does not recommend a farming loop that exhausts the limit in a simulated campaign (test on a campaign-sim fixture).
13. Headline numbers (P(clear dungeon), P(clear game)) show Wilson intervals and the "uncalibrated" badge until the calibration plan step 5 passes.

**Ledger and data**
14. Ledger rows (`dd_plan::exped::LEDGER`, and the dd-sim ledger where a fight is involved) for gold, heirloom, trinket, loot, curio, trap, obstacle, hunger and voluntary retreat each show status `modelled` or `approximated` with a switch and source tag, or stay unsupported with an "n/a" test. Today light, torch, camp meal and corridor hunger are already `Approximated`; curio, trap, obstacle and voluntary retreat are `Unsupported`; the other rows do not exist. Evidence: the ledger diff in the PR.
15. Typed loaders for `curios/`, `loot/`, `dungeons/` parse repo synthetic fixtures and return per-file errors on garbled input (A11 criterion 1).

**HUD**
16. Economy HUD lines (loot value, curio EV, retreat verdict, next-quest readiness) render with i18n keys, whole percents where a probability, "n/a" where missing; a golden frame test at 1280x720 is attached by QA.

**Live validation (user-PC experiments, spare slot only, section 9)**
17. At least 3 live expeditions on a spare slot record predicted vs observed gold/heirloom per room and curio outcome; deltas are written to `docs/research/` (counts, no raw saves). Mechanics outside tolerance (tolerance set by the CEO; unconfirmed) stay `approximated` in the ledger.

## 9. Experiments needed in the live game
Added to `docs/phase0-recon.md` section 4b as E-ECO-1..6 (the pm draft called them E7..E12; renamed because develop already uses E7 for the popup first-start test; mapping is in that section). Existing E-CAMP, E-TRAP, E-HUNGER, E-TOWN, E-LIGHT in `docs/research/rules-batch1-curios-town-camp.md` 4 stay. All on a spare slot, read-only for saves, D-052 consent, user away.
- E-ECO-1 Loot per room: record gold/heirloom/trinket per room type over 3 short expeditions, plus inventory slots used.
- E-ECO-2 Curio outcomes: for each curio met, outcome with and without the matching item; count n per curio.
- E-ECO-3 Obstacle and trap cost: per hero vs per party HP and stress (also E-TRAP).
- E-ECO-4 Retreat effects: what is kept or lost on retreat and on abandon, per quest type (M-ACT-6 measures the button itself).
- E-ECO-5 Rewards and inventory screens: frames and click anchors for loot pickup, rewards, inventory (feeds M-ACT-2/4/5 and the dd-act click inventory, `docs/design/dd-act.md` 6).
- E-ECO-6 Hamlet value: gold and heirloom prices and effects of the first 5 upgrades per building (read from install data first, live only if data is silent).

## 10. Open investor decisions
Nothing in this section is decided. For each item the default is **keep hardware-confirm**, and nothing changes without a recorded investor decision (decision-log row with date, per CLAUDE.md rule 9); a message from an agent, including this file, is not approval.
| ID | Question | Options | Recommendation | Default until decided | Deadline | Source |
|---|---|---|---|---|---|---|
| O1 | D-083 keeps curio opening and trap/obstacle handling at hardware-confirm. Economy play needs many such actions per expedition. Widen it? | (a) keep; the AI recommends, the user confirms each curio and obstacle; (b) widen for curios whose model verdict has P(negative outcome) below a user-set threshold and a matching item in hand, obstacles cleared with shovel only; (c) full auto. | (a) now; revisit (b) only after criterion 17 data, E-ECO-2 results and an independent security review. Reason: curio outcomes are random and irreversible, the model is uncalibrated and the click anchors are unmeasured. | (a): hardware-confirm for every curio, trap and obstacle click | before Phase 4 closed-loop work (B11) | D-083, `docs/status/sprint-2.md` B11 |
| O2 | Retreat/abandon for economic reasons: allowed unattended? | (a) keep confirm; (b) allow `Retreat` below a stated threshold | (a); the retreat verdict is shown as advice with its reason code and the user confirms | (a): hardware-confirm (D-083 lists retreat as always-confirm; `Retreat`/`Abandon` irreversible in `dd-core`) | same | `crates/dd-core/src/action.rs`, D-083 |
| O3 | Resource weights: how many gold-equivalents is a heirloom? | investor sets / planner tunes by simulation | planner tunes by simulation on paired seeds; investor may override; weights stay tagged [unverified] | planner placeholder weights, no behaviour change (weights only rank advice, they never widen the confirm tier) | before A5 tuning | this spec 6.2 |
This section is for the CEO to carry into `docs/product/decisions-memo.md` (pm owns it; the file does not exist yet).

Safety: items touching curio/trap/obstacle input and retreat/abandon are **safety-relevant**: flag to `security-reviewer`.
User-visible behaviour (HUD lines, new reason codes, economy text): hand to `design-lead` before engineering.

## 11. Order of work (sprint-3 plan items)
Sizes: S < ~150 lines, M ~150-500, L ~500-1500, XL > 1500 (rough). IDs are `EC<n>` (economy-play work items; they are not the experiment names E1-E7 / E-ECO-n of `docs/phase0-recon.md`).
| ID | Item | Size | Depends on | Parallel group |
|---|---|---|---|---|
| EC0 | Re-verify this spec against `origin/develop` after the dd-plan wiring PRs land (module contents, ledger rows); the 2026-12-14 reconciliation covered docs only | S | none | start |
| EC1 | Research: `docs/research/dd1-economy-progression.md` follow-up, install-data measurement for `loot/`, `curios/`, `dungeons/`, `buildings`, prices (B12, A11 schema) | M (docs) | none | P1 |
| EC2 | Typed loaders: curios, loot, dungeons, upgrade tables (A11 scope) | L | EC1 schema | P1 |
| EC3 | Reward model types and `PlanWeights`: objective weights, value-table structs, reason codes | M | EC0 | P2 |
| EC4 | `exped` economy terms: loot value per room, light/food costs, obstacle/trap costs wired (A7b/d) | L | EC3, W0 | P2 |
| EC5 | Curio EV module (A7c scope) with key/no-key outcomes | XL | EC2, EC3 | P3 |
| EC6 | Retreat rule and economy-aware expedition policy | M | EC4 | P3 |
| EC7s | Sim ledger economy rows: gold, heirloom, trinket, curio, retreat (`modelled` or `approximated`) | L | EC4, EC5 | P3 |
| EC8s | Town value model: upgrade/treatment/recruit value via the campaign sim (A4+A5) | L | EC7s, A5 | P4 |
| EC9s | Campaign readiness gate (3.3): ready / farm first / not ready, clock slack | M | EC8s | P4 |
| EC10s | Action classes and click anchors for loot, curio, inventory, rewards (needs O1 and live E-ECO-5; security review) | M | O1, E-ECO-1..6 live | P4 (live-blocked) |
| EC11s | HUD lines for economy outputs (design-lead first) | M | EC3, design | P3 |
| EC12s | Live validation runs (criterion 17) | M | EC10s anchors, spare slot | last |
| EC13 | Paired-seed A/B harness `econ_ab` | M | EC6 | P4 |
Parallelism: P1 (EC1, EC2) and EC3 can start together; EC4 and EC11s design work follow EC3; at most 3 parallel hires without CEO approval (CLAUDE.md). Critical path: EC0 -> EC3 -> EC4 -> EC5/EC6 -> EC7s -> EC8s -> EC9s.

## 12. Open questions
- Whether a separate loot-pickup action kind is needed (screen click vs `Interact`).
- How `Interact` is split into reversible (loot pickup) and irreversible (risky curio) classes without weakening the deny-list.
- Per-hero or per-party application of obstacle and trap costs (research file open question 2).
- The save fields for loot found, quest reward and torch/food at sample time (feeds E-ECO-1 and A9).
- Whether the game allows Stygian with all DLCs (D-057 fallback Bloodmoon).

## 13. EC0 verification and EC3 status (2026-12-15, against `origin/develop` at `de2b9c2`)
EC0 (spec vs develop's dd-plan). Checked by reading the source and docs; nothing was run in the game.
- Right as written: `crates/dd-plan` and its design doc exist; `economy.rs` is gold/heirloom arithmetic and upgrade ordering only; no loot value or curio EV in a wired module; D-068, D-070, D-072, D-083 rows exist; `Interact`, `DiscardItem`, `Retreat`, `SellItem` are irreversible and `auto_eligible` is combat-only; the dd-act click targets named in section 5 (`loot_take_all`, `loot.item`, `dungeon.curio`/`trap`/`obstacle`/`retreat`/`camp`, `popup.choice`, `dungeon.panel_inventory`, `dungeon.hero`) are in `docs/design/dd-act.md` 6 with the effect classes stated; the research file's clock numbers (Stygian 86 weeks and 12 deaths, Bloodmoon 100 and 16) match section 3.3.
- Wrong or incomplete, now fixed above: (1) the module list omitted `camp_skills`, `plan_live`, `headline`, `kernel`, `party`, `provision`, `quirks`, `decision`, `world`, `exped/mod`; (2) the action-kind list omitted the eight D-079 kinds; (3) the ledger statement: dd-sim already has rows for torch, light bands, combat retreat, trinkets, camp meals, obstacle and combat items, `trinkets` is in `omitted` only when unresolved, and the planner-side ledger `dd_plan::exped::LEDGER` (20 mechanics, curio/trap/obstacle/boss/voluntary retreat `Unsupported`, no loot/gold/heirloom row) was not mentioned; (4) `PlanWeights` was assumed to exist or be pending wiring, but it was never built (planner.md T0-b lists it, S0 skipped it); (5) `Camp`, `CampSkill` and `UseItem` are classed reversible in `dd-core` (never auto-eligible), which section 5 and D-083 did not say.
- Still true and not yet built: `cargo run --release -p dd-plan --example econ_ab` (EC13) does not exist; criteria 2 to 13 and 15 to 17 have no implementation.

EC3 status: `dd_plan::reward` (types and two pure functions, not wired to any module, router or HUD) provides `PlanWeights` (placeholder, `[unverified]` per field), value tables whose every number is `Option`, the closed `Reason` list for every n/a (missing table, unmeasured room yield, unmeasured curio, missing curio side, missing or invalid input, bad weight), `curio_compare` (with and without the matching item, criterion 3), `expedition_value` and `retreat_decision` (verdict `Continue | Camp | Retreat`, never `Abandon`). Outputs are gold-equivalents flagged `uncalibrated` while the weights are placeholders; none is a probability. Not covered: criteria 2, 4 to 6 (those need EC4 to EC6).
