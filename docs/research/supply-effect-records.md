# Supply effect records (format only, relayed)

Date: 2026-12-13. Source: **relayed by the test engineer through the head session**, a read-only look at the install's `effects/base.effects.darkest` and the DLC effect files. Nothing in this repository ran against the install: `dd-sim` reads these records through `dd-data` and its tests use **synthetic records in the same shape** (`dd_sim::synthetic::supply_game_data`). Format only; no value was copied. The shape below is what the compiler expects, not a verified reading.

## Record keys per supply item (relayed)
| Item id | Keys of its `effect:` record (besides `.name`, `.item`) |
|---|---|
| `bandage` | `cure_bleed` |
| `antivenom` | `cure_poison` |
| `medicinal_herbs` | `clear_debuff` |
| `laudanum` | `clear` |
| `holy_water` | `duration`, `buff_ids` |
| `dog_treats` | `duration`, `combat_stat_buff`, accuracy and damage fields |

- Records are named after the item id and carry the flag `.item`.
- The torch has **no effect record** (relayed). That its light gain is hard-coded in the game is an **inference**, not a measurement.
- Crimson Court has `district_<item>_override` effects.
- Color of Madness `spice` uses `.sequential_use_effects` with records `spice_0` to `spice_2`.
- Food is separate (`provision_hp_heal`, `meals_table`), not an item effect here.

## What the sim does with them
See `docs/design/dd-sim.md` section 11 (row "Combat item use") and D-077: understood records are applied from the loaded data; `clear` (laudanum) and `sequential_use_effects` (spice) are not understood and stay excluded with the reason; district overrides are not modelled.

## Open (needs the install or the game)
- The value syntax of the keys (`.cure_bleed true` or valueless) and whether records carry `.target` / `.chance`: a record without `.target` is excluded, without `.chance` read as 100% [unverified].
- What `clear_debuff` and `clear` clear in the game.
- The game's rule for a second buff of the same kind (sim: refresh, never stack).
- Install-side check (user PC, read-only): run the compiler over the real `effects/` files and read `Content::report.item_exclusions` to see which records were excluded and why.
