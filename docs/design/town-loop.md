# Town loop (hamlet state machine), rule phase

Date: 2026-12-15. Status: **implemented as pure decision logic in `crates/dd-plan/src/town_loop.rs`, advice-only, unwired, no click path.** Trigger: investor point that after a dungeon (cleared, retreated, abandoned) or at the start of a new game the AI must run the whole hamlet by itself. Basis: `docs/spec/economy-play.md` 3.2 and 6.3, `docs/research/dd1-economy-progression.md` 6 (rules 16-27), `docs/design/dd-act.md` 6 (what the actuator can press), D-083 (which presses need the hardware confirm).
Tags: **[repo]** read in this repo; **[design]** our choice; **[unverified]** not measured. Every number is a caller-supplied placeholder.

## 1. Shape
`plan_visit(snapshot, config, legal) -> VisitPlan`. Pure and stateless: the machine has no cursor. A step is complete when its postcondition already holds in the snapshot, so a lost click, a user action or a restart cannot desynchronise it, and the same snapshot always gives the same answer. `drive_visit` runs it against a state source (the actuator plus screen reader live, a simulator in the tests) until embark, a halt or a stall.

| # | Step | Ops | Choice made by | Auto-tier eligible (D-083; `false` = always needs the hardware confirm) |
|---|---|---|---|---|
| 1 | dismiss popups | `dialog_choice` close / next / ok | fixed map from popup kind; a yes/no or multi-choice popup is refused | no |
| 2 | collect loot, inspect | `dialog_choice take_all` only after a cleared quest (a loot window after any other ending is refused); reads gold and heirlooms | fixed | no |
| 3 | heal | `treat` | `town::plan` over treatments only | no |
| 4 | upgrades | `upgrade` | `town::plan` over upgrades only, building tiers (`upgrade_priority`) | no |
| 5 | recruit (dismiss) | `recruit`, `dismiss_hero` | party-fill rule (legal offers only, ranked by class need; refuses when a legal offer's need is unread), then `town::plan` over recruits; dismiss off by default, only as the first half of a paired plan | no |
| 6 | trinkets | `equip` | stash trinkets of the committed `prep` plan | yes (D-083 tier) |
| 7 | quest | `navigate prep`, `choose_quest` | `prep::plan`: quest with the largest summed plan probability, kept once chosen | `navigate prep` no, `choose_quest` yes |
| 8 | party | `set_party` | best plan of that quest, minimum party size, optional stress ceiling (inclusive: a hero at the ceiling is allowed) | yes |
| 9 | provisions | `provision` | provision plan, cart never above the wallet less the prep reserve | no |
| 10 | embark | `embark` | only when the quest, party and cart equal the plan (re-checked by the step itself, not trusted from the earlier steps) | no |

## 2. Preconditions and refusals (rule 3)
Every step reads its preconditions from the snapshot. A value that is `None` refuses the step with a named `Unresolved` and a named precondition; nothing is defaulted. Steps 1, 7, 8, 9, 10 are required (a refusal halts the visit and shows "n/a"); steps 2 to 6 are optional (a refusal skips the step and is listed in `VisitPlan::degraded`; skipping spends nothing; `skip_refused_optional = false` halts instead). Global preconditions: the arrival (new game / after an expedition and how it ended), the screen, the popup state.

Standing refusals, listed on every visit (`StepPlan::also_refused`): hero HP (no field, no action; whether the hamlet restores HP by itself is not in the repo docs, [unverified]) and buying trinkets (no stock or price read, no `spend` mapping for trinkets in dd-act). Not implemented: the campaign readiness gate "ready / farm first" of the spec (EC9), the Resolve gate of building levels (no field in `UpgradeOffer`), selling trinkets, quirk lock/removal beyond what `town::plan` models.

The column is **eligibility only**. `true` (`choose_quest`, `set_party`, `equip`) means the action is in the reversible auto tier of D-083; whether such a press is made without the hardware confirm is decided by the dd-ui policy (the user's opt-in) and the dd-act gate, never by this module. `false` means the press always needs the hardware confirm. A consumer must not read either value as "press without confirm" (field `TownOp::auto_tier_eligible`, formerly `needs_hardware_confirm`).

Ops are raw `Action`s chosen against the snapshot they were planned from, not permits: `dd-act` must re-legalize every op against a fresh observation (`enforce_legal` again, screen and popup re-read) just before pressing and drop it when the state moved.

With `allow_dismiss` the game asks its own yes/no "dismiss?" confirmation after the dismiss press; step 1 refuses a `Confirm` popup, so the visit halts there and a human decides (dismissal is off by default).

A quest already on the selection is kept only while it is among the candidate plans of `prep::plan` (`PrepConfig::max_candidates`, default 40, best plans first); a chosen quest that fell out of the candidates is replaced by the best one. [design]

## 3. Money
The cost of the committed plan's provisions is reserved before treatments or upgrades are ranked (provisions first is a placeholder policy, [design]); an unreadable prep input therefore refuses steps 3 and 4 instead of spending unknown money. Steps 3 and 4 also keep `TownLoopConfig::gold_reserve` and `PrepConfig::gold_reserve` (the provisioning budget is `gold - PrepConfig::gold_reserve`, so spending that earlier would starve step 9). Step 9 keeps the cart within the wallet itself, because `provision_plan` subtracts only the prep reserve from its budget, not the units already in the cart: it buys at most `gold - PrepConfig::gold_reserve - cart cost`, and a cart that costs more than the wallet is refused.

**[unverified] Gross versus net cart.** The formula assumes the wallet gold read from the game is *gross*: the cart units are not yet deducted from it, so the cart cost must be subtracted once. If the game shows the wallet already net of the cart, the cost is subtracted twice and the loop under-buys (it never overspends). Which one holds is not in the repo docs. Experiment E-TOWN-1 (`docs/phase0-recon.md`, 4a) measures it; until it is recorded, treat the number as a placeholder.

Treatments never shrink the party: a treated hero is away for the next expedition, so step 3 refuses to treat when the idle heroes left (plus every recruit the roster could still take) would be fewer than `min_party_size` (found by the simulated wipe-then-recruit cycle; an unread hero status makes the count unknown and refuses the step).

## 4. Percents
Never a calibrated probability. `PercentKind::Forced` (a sequencing fact, 100), `RuleUncalibrated` (a `town::plan` entry, rule weights), `PlanUncalibrated` (probability that the committed prep plan is the best candidate; not a per-button HUD percent).

## 5. Wiring preconditions
The caller passes `legal`: the union of the legal actions reachable in the visit (hamlet and prep screens); every op passes `enforce_legal` (rule 2, one exit), and the prep ranking needs its own next steps in it. Reason keys (`town-loop-*`) need entries in the dd-ui catalogs. The popup kind, popup state, arrival and the whole `LiveInputs` conversion must come from the reader; none exists yet. dd-act has no sub-screen reader and most hamlet targets are unmeasured (M-ACT-8..12), so every op is refused at the click layer until measured.
