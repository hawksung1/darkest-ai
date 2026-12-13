# Rules batch 1 (A12), part 2: afflictions and virtues, light, hunger

Date: 2026-12-13. Author: researcher. Docs only. Tags as in `rules-batch1-campaign-clocks.md` section 0: [verified-wiki] (wiki page via WebFetch stored copy, summarised by the fetch model), [community], [guess], [repo]. Everything paraphrased.

Failed fetches: wiki `Virtues` (plural), `Traps`, `Torchlight`. Worked: `Afflictions`, `Virtue`, `Light_Meter`, `Hunger`, `Torch`.

## 1. Stress thresholds and the 100-stress check

| Rule | Tag | Source |
|---|---|---|
| At 100 stress a hero rolls virtue vs affliction. Base virtue chance 25%; heroes below the dungeon's level lose 5% per level short (a 6-level gap costs 33%); trinkets can add up to +45% (max 75% total); the result is clamped to 1%..95%. Butcher's Circus base is 0% (not needed). | [verified-wiki] | https://darkestdungeon.wiki.gg/wiki/Virtue |
| Otherwise an affliction is chosen by weight. Each starts at weight 4 (Refracted at 3). Each time a hero gains an affliction its weight rises by 2 with diminishing returns (about 4-5% more chance each time). Virtue weights start at 4 and rise by 1 per acquisition (page example: two Hopeless and one Masochistic gives weights 8 and 6). | [verified-wiki] | https://darkestdungeon.wiki.gg/wiki/Afflictions |
| The page gives no duration for afflictions: they persist until stress goes to 0 (Abbey/Tavern relief, town idle decay, or relief in the dungeon). Heart attack at 200 stress. | [verified-wiki] | Afflictions, Glossary |
| How a specific virtue is picked after a virtue result is not stated. Assume weights as for afflictions (virtue weight 4 each, +1 per acquisition) | [guess] | n/a |
| Completing a Darkest Dungeon quest resets all heroes' stress to 0 and cures afflictions | [verified-wiki] | Locations_(Darkest_Dungeon) page |

## 2. Affliction table (stat changes and act-outs)

Common to all afflictions except Rapturous: Stun, Blight, Bleed, Disease, Debuff, Move and Trap resists each -15%, Max HP -10%. [verified-wiki]. Source for the table: https://darkestdungeon.wiki.gg/wiki/Afflictions . Percentages are the total act-out chance and its split. Game ids: the page gives the internal name only for Hopeless ("depression"); the other ids as the game uses them are **[guess]** until read from `traits/` data (suggested ids: fearful, paranoid, selfish, masochistic, abusive, irrational, rapturous, refracted; confirm with `dd-data` on the install).

| Affliction | Stat changes | Act-out chance and split | Refuses (33% each) | Curio behaviour |
|---|---|---|---|---|
| Fearful | -25% dmg, +10 dodge, +2 speed | 31.5%: 10.5% each party stress, move back 1, pass | being moved, camping skills | "Worship" curios 50% |
| Paranoid | -25% dmg, +10 dodge, +2 speed | 31.25%: 9.4% each party stress, move back 1, random skill; 3.1% attack ally | retreat, being moved/healed/buffed, items, eating, camping skills | none stated |
| Selfish | -5 acc, -10% dmg, +5 dodge | 33.33%: 8.3% each party stress, move back 1, pass, random skill | camping skills | "Treasure" curios 50%, steals loot |
| Masochistic | -15 dodge, -10% max HP | 33.33%: 8.3% each party stress, move forward 1, attack self, mark self 2 rounds | same as Paranoid | "Torture" curios 50% |
| Abusive | -5 acc, +20% dmg, -15 dodge | 29.4%: 23.5% party stress, 5.8% attack ally | being moved, camping skills | none stated |
| Hopeless (id depression) | -5 acc, -5 dodge, -3 speed | 35%: 5% party stress, 10% move forward or back 1, 5% each pass, random skill, attack self, mark self 2 rounds | retreat, buffs/healing, items, eating, camping skills | none stated |
| Irrational | -5 acc, -10% dmg, -5 dodge, +2 speed | 33.33%: 5.2% each party stress, move forward/back, pass, random skill, attack self, mark self; 1.7% attack ally | retreat, moved/buffed/healed, items, eating, camping skills | any curio 7.5% |
| Rapturous (Crimson Court; Flagellant only, always at 100) | +25% dmg, -20 dodge, +3 speed | 41.67%: 8.3% each party stress, move forward, random skill, attack ally, attack self | retreat, moved/healed, items 10%, buffs 10%, camping skills | none stated |
| Refracted (Color of Madness; needs Farmstead visited) | +20% stress taken, -5 speed, +15% bleed/blight skill chance, ignores stealth | 39%: 7.3% each party stress, move fwd/back, pass, mark self, random item; 2.4% attack ally. Its hits inflict Horror 5 | healing/buffs, eating, camping skills | none stated |

Act-out general rules [verified-wiki, Afflictions and Virtue pages]: only one act-out chosen per turn (one roll, not per option); the same hero cannot act out twice in a row; two different heroes cannot act out back-to-back; act-outs do not end the turn except random skill and pass; self-attacks deal 10% of max HP; friendly attacks use class-specific damage; comment barks add 6 stress to the whole party (or one ally).

## 3. Virtue table

All five virtues also give +25% to Stun, Blight, Bleed, Disease, Debuff and Move resist. [verified-wiki] https://darkestdungeon.wiki.gg/wiki/Virtue

| Virtue | Passive | Start-of-turn 25% effect |
|---|---|---|
| Stalwart | +15% protection, +8% death blow resist | reduce own stress by 15 |
| Courageous | -33% stress taken, +2 speed | reduce other heroes' stress by 4 |
| Focused | +10 accuracy, +8% crit | buff one other hero +10 accuracy and +10% crit |
| Powerful | +25% damage | buff other heroes' damage +15% |
| Vigorous | +4 speed, +10% dodge | heal self 10% max HP |

A virtue at stress 200 is lost and stress resets, no heart attack ([repo] rules-coverage, from W-Stress). Duration of the virtue: same as affliction (until stress hits 0) [guess].

## 4. What the sim/planner needs (affliction/virtue)

1. Resolve check at 100 stress with the virtue-chance formula (25% base, -5% per level of gap, clamp 1..95%, trinket bonus) as named switches.
2. Weighted affliction pick with per-hero weight state (start 4, +2 per acquisition; diminishing returns unverified - keep a switch). Per-hero history is needed in the roster state (not in dd-sim today).
3. Per-affliction stat table (section 2) as buffs; the repo already applies trait buffs in live advice; check data values against these numbers.
4. Act-out sampler: one roll per turn, no repeat for the same hero, no two different heroes back-to-back, per-affliction splits above.
5. Refusal rules (33% each) for planner actions: retreat, items, eating at camp, camping skills, being moved.
6. Curio auto-interaction rule for afflicted heroes (Fearful, Selfish, Masochistic, Irrational).
7. Virtue start-of-turn effects.

Unverified: the exact movement semantics of "move back 1", what "random skill" can pick, "mark self" duration (2 or 3 rounds, page says 2 or 3), and all game ids ([guess]).

## 5. Light economy

| Rule | Tag | Source |
|---|---|---|
| Light meter starts at 100 on entering a dungeon. Loses 1 per step through explored areas and 6 per step into new areas (7 in Stygian/Bloodmoon). Manual lowering in steps of 25 or fully; raising costs a torch. Camping refills to full. | [verified-wiki] | https://darkestdungeon.wiki.gg/wiki/Light_Meter |
| Bands: Radiant 76-100, Dim 51-75, Shadowy 26-50, Dark 1-25, Black as Pitch 0 | [verified-wiki] | Light_Meter |
| Scouting: +15% Radiant, +7.5% Dim | [verified-wiki] | Light_Meter |
| Monsters surprised: +25% Radiant, +15% Dim, smaller boosts in Shadowy and Dark | [verified-wiki] | Light_Meter |
| Heroes surprised: none in Radiant/Dim, +15% Shadowy, +25% Dark, +40% Black | [verified-wiki] | Light_Meter |
| Hero stress: +10% in Dim rising to +40% in Black as Pitch (per-band middle values not captured) | [verified-wiki] partial | Light_Meter |
| Monster accuracy: +5 Shadowy up to +12.5 Black; monster damage +10% Shadowy up to +12.5% Black | [verified-wiki] | Light_Meter |
| Loot extra-item chance: 25% Dim up to 95% Black | [verified-wiki] | Light_Meter |
| Hero dodge: +7.5 Radiant, +4 Dim. Hero crit: +1% Shadowy to +3% Black | [verified-wiki] | Light_Meter |
| Numbers shift under Darkest and Stygian/Bloodmoon; the wiki has tables per mode (not captured here) | [verified-wiki] | Light_Meter |
| At 0 light, hallway battles may become a Shambler ambush: 1% Apprentice, 8% Veteran, 12% Champion | [verified-wiki] | Light_Meter |
| Torch: 75 gold, stack 8, +25 light, bought at provisions. In the Courtyard (Crimson Court) a torch gives +3 accuracy for one battle instead (bloodlight) | [verified-wiki] | https://darkestdungeon.wiki.gg/wiki/Torch |
| Curios altering light: Shambler's Altar sets it to 0 and summons the Shambler; Alchemy Table (Ruins) sets it to 100 | [verified-wiki] | Torch |
| Occultist camp skill Dark Ritual lowers torchlight by 100 | [verified-wiki] | https://darkestdungeon.wiki.gg/wiki/Camping_Skills |
| Light "per room/hall": the page speaks of steps into explored vs new areas; whether a hallway tile counts as a step and the per-tile granularity is not stated (exact unit of "area" [guess]) | [guess] | n/a |
| Per-band middle values (stress, accuracy at Dark etc.) and Darkest-mode columns are in the install `rules.json` `darkness.range_table` | [repo] | rules-coverage.md |

Sim/planner needs: band function `light -> band`; per-step loss 1/6/7; band effect table (use game data `range_table` when available; the percentages above are only a cross-check); torch +25 capped at 100 [cap is guess]; camp reset to 100; Shambler ambush roll at 0; scout and surprise modifiers feed fight start.

## 6. Hunger and food

| Rule | Tag | Source |
|---|---|---|
| Hunger check occurs while walking a corridor; the party must choose to eat (cannot skip). Eating consumes food (by default 1 per party member) and heals every hero 5% max HP. Refusing costs each hero 20% max HP and gives 20 stress. Without enough food only refusing is possible. The whole party eats or none. | [verified-wiki] | https://darkestdungeon.wiki.gg/wiki/Hunger |
| Hunger check chance when re-entering an earlier corridor: 7.5% in Radiant/Dim light, 10% Shadowy/Dark, 12.5% Black as Pitch. After a check a "hunger buffer" blocks checks for the current and next corridor; also granted at expedition start and after camping. Walking back to the start room does not use up the buffer. | [verified-wiki] | Hunger |
| Hunger on first entry of a new corridor / the base rate of triggering: not stated on the page (the page speaks of re-entering). | [guess] open | n/a |
| Camp meals (separate from corridor hunger): Starve 0 food, 20% damage, +15 stress; Half 2 food, no effect; Full 4 food, +10% health; Feast 8 food, +25% health, -10 stress. Each dead party member cuts food cost by a quarter (3 heroes: Feast 6). Tapeworm raises Feast to 10. | [verified-wiki] | https://darkestdungeon.wiki.gg/wiki/Camping |
| Afflicted heroes may refuse to eat (more stress and damage) | [verified-wiki] | Camping, Afflictions |

Starvation: the "starvation damage" is the 20% max HP plus 20 stress for refusing a corridor meal, and 20% max HP plus 15 stress for Starve at camp. [verified-wiki combination]. Whether a hero can be killed by starvation damage (goes to Death's Door or dies) is not stated [guess].

Sim/planner needs: corridor hunger event with re-entry probabilities by band and the buffer counter; party-wide eat/refuse choice with food requirement (default 1 per living hero? "per party member" - confirm whether dead heroes reduce it in corridors, [guess]); heal 5%; refusal damage 20% and 20 stress; camp meal table (already in `rules.json` `meals_table`, cross-check with the numbers above); provisions arithmetic (food count by expedition length is the Caretaker's, not sourced here).

## 7. Unanswered questions

1. Game ids for all afflictions/virtues (read from the install `traits/` files).
2. Exact distribution for choosing a virtue.
3. Light per-band middle values and per-mode columns; torch cap; per-hall vs per-room granularity.
4. Base hunger chance on first corridor entry; whether it differs by expedition length; can starvation kill.
5. Diminishing-returns formula of the affliction weights.
