# Town loop (hamlet state machine), rule phase

Date: 2026-12-15. Status: **implemented as pure decision logic in `crates/dd-plan/src/town_loop.rs`, advice-only, unwired, no click path.** Trigger: investor point that after a dungeon (cleared, retreated, abandoned) or at the start of a new game the AI must run the whole hamlet by itself. Basis: `docs/spec/economy-play.md` 3.2 and 6.3, `docs/research/dd1-economy-progression.md` 6 (rules 16-27), `docs/design/dd-act.md` 6 (what the actuator can press), D-083 (which presses need the hardware confirm).
Tags: **[repo]** read in this repo; **[design]** our choice; **[unverified]** not measured. Every number is a caller-supplied placeholder.

## 1. Shape
`plan_visit(snapshot, config, legal) -> VisitPlan`. Pure and stateless: the machine has no cursor. A step is complete when its postcondition already holds in the snapshot, so a lost click, a user action or a restart cannot desynchronise it, and the same snapshot always gives the same answer. `drive_visit` runs it against a state source (the actuator plus screen reader live, a simulator in the tests) until embark, a halt or a stall.

| # | Step | Ops | Choice made by | Needs hardware confirm |
|---|---|---|---|---|
| 1 | dismiss popups | `dialog_choice` close / next / ok | fixed map from popup kind; a yes/no or multi-choice popup is refused | yes |
| 2 | collect loot, inspect | `dialog_choice take_all`; reads gold and heirlooms | fixed | yes |
| 3 | heal | `treat` | `town::plan` over treatments only | yes |
| 4 | upgrades | `upgrade` | `town::plan` over upgrades only, building tiers (`upgrade_priority`) | yes |
| 5 | recruit (dismiss) | `recruit`, `dismiss_hero` | party-fill rule, then `town::plan` over recruits; dismiss off by default, only as the first half of a paired plan | yes |
| 6 | trinkets | `equip` | stash trinkets of the committed `prep` plan | no (D-083 tier) |
| 7 | quest | `navigate prep`, `choose_quest` | `prep::plan`: quest with the largest summed plan probability, kept once chosen | `navigate prep` yes, `choose_quest` no |
| 8 | party | `set_party` | best plan of that quest, minimum party size, optional stress ceiling | no |
| 9 | provisions | `provision` | provision plan, cart never above the wallet | yes |
| 10 | embark | `embark` | only when the selection equals the plan | yes |

## 2. Preconditions and refusals (rule 3)
Every step reads its preconditions from the snapshot. A value that is `None` refuses the step with a named `Unresolved` and a named precondition; nothing is defaulted. Steps 1, 7, 8, 9, 10 are required (a refusal halts the visit and shows "n/a"); steps 2 to 6 are optional (a refusal skips the step and is listed in `VisitPlan::degraded`; skipping spends nothing; `skip_refused_optional = false` halts instead). Global preconditions: the arrival (new game / after an expedition and how it ended), the screen, the popup state.

Standing refusals, listed on every visit (`StepPlan::also_refused`): hero HP (no field, no action; whether the hamlet restores HP by itself is not in the repo docs, [unverified]) and buying trinkets (no stock or price read, no `spend` mapping for trinkets in dd-act). Not implemented: the campaign readiness gate "ready / farm first" of the spec (EC9), the Resolve gate of building levels (no field in `UpgradeOffer`), selling trinkets, quirk lock/removal beyond what `town::plan` models.

## 3. Money
The cost of the committed plan's provisions is reserved before treatments or upgrades are ranked (provisions first is a placeholder policy, [design]); an unreadable prep input therefore refuses steps 3 and 4 instead of spending unknown money. Step 9 keeps the cart within the wallet itself, because `provision_plan` does not subtract the cart from its budget (see "Findings" in the PR).

Treatments never shrink the party: a treated hero is away for the next expedition, so step 3 refuses to treat when the idle heroes left (plus every recruit the roster could still take) would be fewer than `min_party_size` (found by the simulated wipe-then-recruit cycle; an unread hero status makes the count unknown and refuses the step).

## 4. Percents
Never a calibrated probability. `PercentKind::Forced` (a sequencing fact, 100), `RuleUncalibrated` (a `town::plan` entry, rule weights), `PlanUncalibrated` (probability that the committed prep plan is the best candidate; not a per-button HUD percent).

## 5. Wiring preconditions
The caller passes `legal`: the union of the legal actions reachable in the visit (hamlet and prep screens); every op passes `enforce_legal` (rule 2, one exit), and the prep ranking needs its own next steps in it. Reason keys (`town-loop-*`) need entries in the dd-ui catalogs. The popup kind, popup state, arrival and the whole `LiveInputs` conversion must come from the reader; none exists yet. dd-act has no sub-screen reader and most hamlet targets are unmeasured (M-ACT-8..12), so every op is refused at the click layer until measured.
