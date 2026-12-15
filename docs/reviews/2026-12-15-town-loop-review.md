# QA review: town loop (PR #87), 2026-12-15

Reviewer: independent QA reviewer (not the author). Scope: `crates/dd-plan/src/town_loop.rs`, its tests, `docs/design/town-loop.md` at head `a232908`. Verdict: **changes requested** (3 blockers, several advisories). The module is pure decision logic and unwired, so nothing was exposed; the blockers are logic errors that would have shown up at wiring time. All findings were fixed on the same branch in new commits; the fixes are not re-reviewed yet (a second independent review is the next gate).

## Blockers
| ID | Finding | Fix |
|---|---|---|
| B1 | Step 9 `avail = gold - cart_cost` ignored `PrepConfig::gold_reserve`, while `provision_plan` budgets `gold - reserve` and ignores the cart. With reserve 200 and wallets 300 to 3000 (step 25), 8 visits embarked with the reserve spent. | Step 9 buys at most `gold - prep reserve - cart cost`; steps 3 and 4 keep the prep reserve too. Gross-vs-net cart gold marked [unverified] (design section 3) with experiment E-TOWN-1 in `docs/phase0-recon.md`. Sweep test added. |
| B2 | The heal guard counted every offer up to the roster cap as a possible recruit, without checking that `recruit` is legal or that `class_need` is read. | One shared offer filter (legal, class need read) now serves the heal guard and the fill-party rule. |
| B3 | The reserve-order test could not fail (wallet reserve + 1000 is below the 1400 treatment cost). | Boundary tests: heal at reserve + 1399 / + 1400, upgrade at reserve + 699 / + 700. Mutants M01 and M02 now fail. |

## Mutation survivors (now killed by tests)
M04 (heal guard ignores the roster cap), M09 (fill-party legality pre-filter), M15 (stress ceiling `>` versus `>=`), M22 (quest kept once chosen). M23 (dismiss pairing check) was dead code: `town::plan` already guarantees a dismissal only starts a fully legal dismiss-then-recruit pair, so the check was removed and a test pins the guarantee.

## Advisory
A1 loot is taken only after a cleared quest (any other ending with a loot window is refused). A2 the fill-party percent is `RuleUncalibrated`, and the rule refuses when a legal offer's class need is unread. A3 embark re-checks quest, party and cart itself. A4 the refusal for an unread policy or selection names that input, not "shop". A5 documented: with `allow_dismiss` the game's own confirm popup halts the visit. A6 test pins that the committed quest and party do not change during a visit. S1 `needs_hardware_confirm` became `auto_tier_eligible` (eligibility only; the dd-ui policy and the dd-act gate decide the confirm). S2 documented: ops are raw actions and dd-act must re-legalize each against a fresh observation.

## Open items
- Gross versus net cart gold: [unverified], needs experiment E-TOWN-1 on the user's PC.
- A quest already on the selection is kept only while it is among the candidate plans (`max_candidates`); documented, not changed.
- Percents stay uncalibrated; none is a probability.
