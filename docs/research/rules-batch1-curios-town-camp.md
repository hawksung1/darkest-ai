# Rules batch 1 (A12), part 3: curios/traps/obstacles, town stress and hp management, camp skills and meals

Date: 2026-12-14. Author: researcher. Docs only. Tags: [verified-wiki] (wiki.gg page via WebFetch stored copy), [community] (third-party guide or forum), [guess], [repo]. Paraphrased.

Failed fetches: wiki `Traps`, `Traps_and_Obstacles`, `Virtues`. Worked: `Obstacles`, `Camping`, `Camping_Skills`, `Hamlet`, `Abbey`, `Tavern`, `Sanitarium`, `Glossary`. Third-party: gameslikefinder curio cheat sheet, gamesfuze trap guide (both low trust).

## 1. Curios, traps, obstacles

| Rule | Tag | Source |
|---|---|---|
| Obstacle: a corridor tile that blocks the party. Clear with a shovel, or by hand. By hand costs 20% max HP, 15 stress and 20 light (light first, then stress). Weald has many; wiki suggests at least 2 shovels. | [verified-wiki] | https://darkestdungeon.wiki.gg/wiki/Obstacles |
| Courtyard Shifting Mists: needs a torch, not a shovel. By hand: about 18 stress to each party member and a teleport to a random explored place. | [verified-wiki] | Obstacles; Torch page |
| Scouting: a scout check happens on first entry to a room (including the entrance); on success nearby rooms and corridors are revealed. | [verified-wiki] | https://darkestdungeon.wiki.gg/wiki/Glossary |
| Trap resist stat gives a bonus toward avoiding or disarming traps. | [verified-wiki] | Glossary |
| Traps: damage is a percentage of the hero's max HP and can also stress a random party member; they trigger when walked over; heroes have a chance to dodge using Trap Resist. Disarming is not guaranteed: most heroes have about a 10% base disarm chance; Houndmaster, Highwayman and Bounty Hunter about 40%; Grave Robber 50% (highest). Failure outcome not described. | [community] | https://gamesfuze.com/guides/darkest-dungeon-how-to-disarm-traps/ |
| Exact trap damage percent, stress amount, disarm formula (resist added to base?), trap types in hallways vs rooms | [guess] open | n/a |
| Curio provisions (summary): skeleton key opens locked containers (rewards almost always loot); holy water is the most common cleanser (altars, fountains, confession booths, urns...) with rewards of stress relief, heal, quirk removal or buffs; antivenom (luggage, old trees, tide pools, wine crate also needs a shovel); bandage (blade racks, spiderwebs, mummified remains, bone piles also need the Blood); medicinal herbs (Warrens, Cove, Weald curios; alchemy table takes herbs plus a torch); shovel (graves, barnacle chests, bas-reliefs; several curios need shovel plus another item); torch (books, scrolls, cocoons, hives, damned fountain; alchemy table). Dirk not mentioned. | [community] | https://gameslikefinder.com/article/darkest-dungeon-curio-guide/ |
| Without a provision a curio's outcome is random and can include stress, bleed, blight, disease or negative quirks. | [community] | same |
| Some negative quirks force interaction with a curio when in range (skipping the provision choice); some steal items. Afflictions: Fearful ("Worship"), Selfish ("Treasure"), Masochistic ("Torture") 50%; Irrational any curio 7.5%. | quirk part [community]/[verified-wiki] (per rules-coverage W-Quirks); affliction part [verified-wiki] | Afflictions page |
| Specific curio effects: Shambler's Altar sets light 0 and summons the Shambler; Stack of Books +100 stress; Alchemy Table sets light 100; Pile of Scrolls removes one negative quirk; Damned Fountain +5 stress; Throbbing Cocoons heal 30 stress; Thronging Hive effect not given | [verified-wiki] | https://darkestdungeon.wiki.gg/wiki/Torch |
| Per-curio outcome probability tables (the page is 357k characters) are in the install `curios/` data and the wiki Curios page; not re-read in this batch. | [guess] open | n/a |

Sim/planner needs: dungeon-state module with (a) obstacle clear action (shovel consumes 1, hand = -20% max HP to every hero? [guess whether per hero or party], +15 stress, -20 light; unit of "20% HP/15 stress" per hero is [guess]); (b) trap model: scouting reveal chance by light, trap dodge by Trap Resist, disarm chance per class (table above, [community]), damage as percent of max HP, stress to a random member; (c) curio table keyed by curio id with item -> outcome distribution from `curios/` data (needs A11); (d) forced-interaction quirks and afflictions as a filter on advisor curio advice.

## 2. Town stress and hp management

All from the wiki (stored copies, retrieved 2026-12-12) unless marked. Cost columns: Apprentice / Veteran / Champion (hero resolve-level brackets; the fetch model inferred the column order from tab labels, flagged as an inference).

### Abbey (https://darkestdungeon.wiki.gg/wiki/Abbey) [verified-wiki]
| Activity | Stress relief base / after first / after second upgrade | Cost base (App/Vet/Champ) | Cost at -15% | Cost at -30% |
|---|---|---|---|---|
| Cloister | 45 / 56 / 70 | 1000 / 1400 / 1800 | 850 / 1190 / 1530 | 700 / 980 / 1260 |
| Transept | 55 / 69 / 86 | 1250 / 1750 / 2250 | 1050 / 1470 / 1890 | 900 / 1260 / 1620 |
| Penance Hall | 65 / 81 / 100 | 1500 / 2100 / 2700 | 1300 / 1820 / 2340 | 1100 / 1540 / 1980 |

- Each visit has a 37.5% chance of a side effect (good or bad). Upgrades: six levels per place; levels 1 and 4 add stress recovery, 2 and 5 cut cost 15%, 3 and 6 raise slots 1 -> 2 -> 3. No weekly limit stated (the slot count is the limit).
- Side effects (percent per visit): Cloister: Balanced and Meditator 3.75% each (good), Enlightened 7.5%, Unquiet Mind 7.5%, Calm 3.75%, vision quest absence for 1 or 2 weeks 5.6% / 1.9%, stay another week 3.75%. Transept: 6.8% stress -20% (good), 3.4% trinket (good); bad: God Fearing 6.8%, Witness 6.8%, stay a week 6.8%, lose 1000 gold 3.4%, vanish 1-2 weeks 2.6% / 0.9%. Penance Hall: 9.4% +20% damage (good); bad: stay a week 9.4%, Faithless 4.7%, Flagellant 4.7%, -25% bleed resist 4.7%, vanish 1-2 weeks 3.5% / 1.1%. (The wiki's good/bad label of some Cloister entries is odd; keep as written, [guess] on labels.)

### Tavern (https://darkestdungeon.wiki.gg/wiki/Tavern) [verified-wiki]
| Activity | Stress relief base / 1st / 2nd | Cost base (App/Vet/Champ) |
|---|---|---|
| Bar | 45 / 56 / 70 | 1000 / 1400 / 1800 (850/1190/1530 at -15%, 700/980/1260 at -30%) |
| Gambling Hall | 55 / 69 / 86 | 1250 / 1750 / 2250 (lowest 900/1260/1620) |
| Brothel | 65 / 81 / 100 | 1500 / 2100 / 2700 (lowest tier 1110/1554/1998) |

- Slots 1 -> 2 (level 3) -> 3 (level 6). Side effect 37.5% per visit. Bar: about 8% positive (+20% max HP), rest negative: benders (multi-week), quirks (Resolution, Tippler), lost trinket, 500 gold lost, temporary accuracy/dodge penalties. Gambling Hall: about 9.3% positive (gain 2000 gold, win a trinket, Skilled Gambler quirk); negatives lose 1000 gold or a trinket, quirks Known Cheat/Gambler/Bad Gambler, away 1-2 weeks. Brothel: about 9.4% positive (temporary speed boost or 25% less stress); negatives include gold/trinket loss, speed loss, Syphilis, quirks, away 1-2 weeks.
- No per-week visit limit stated.

### Sanitarium (https://darkestdungeon.wiki.gg/wiki/Sanitarium) [verified-wiki]
- Remove a negative quirk: 1500 / 2100 / 2700 gold. Remove a locked (chronic) negative quirk: 5000 / 7000 / 9000. Treatment Library levels cut quirk costs by 10% each.
- Lock or remove a positive quirk: 7500 / 10500 / 13500. Both negative and positive in one visit: pay both.
- Disease treatment: 750 / 1050 / 1350. Medical Devices levels 1 and 3 cut it 13% each; levels 2 and 4 raise the chance of curing extra diseases.
- Slots: one medical and one treatment slot at start; Patient Cells upgrades add a second medical, second treatment, third medical, third treatment.
- Limits: one treatment session removes at most one negative quirk and locks/removes one positive quirk; up to 3 positive quirks locked per hero (a fourth needs two weeks: unlock one, lock the new); a hero in disease treatment cannot have quirks treated the same week.

### Other town facts
- Stage Coach: free recruits, new each week; Deeds and Crests grow the available adventurers and roster size; Busts and Portraits raise the maximum resolve level of recruits (needs Guild and Blacksmith upgraded). Guild upgrades skills; Blacksmith upgrades weapons and armour (needs Deeds and Crests). Per-level costs not on the Hamlet page. [verified-wiki] https://darkestdungeon.wiki.gg/wiki/Hamlet
- Idle heroes recover 5 stress per week (15 with the Puppet Theatre district); entering a dungeon above the hero's level costs 20 stress per level gap. [repo, from W-Stress/W-Exped in rules-coverage.md]
- Stygian: Blacksmith upgrades cost more (number not found) [verified-wiki on the fact; value open].
- Per-week limits: not stated anywhere read; a hero away for 1-2 weeks (benders, vision quests) is unavailable [verified-wiki]; a hero can use one activity slot per building visit [guess].

Sim/planner needs: building state (upgrade levels -> slots, relief amounts, cost multipliers); per-hero bracket by resolve level -> cost column; side-effect tables as outcome distributions (apply quirks, gold, absence for N weeks); slot capacity per week; Sanitarium rules (lock cap 3, one negative plus one positive per session, disease vs quirk exclusivity); wallet check before any treatment (A4 acceptance test: never overspend).

## 3. Camp skills and meals

| Rule | Tag | Source |
|---|---|---|
| Camp costs 1 firewood. Medium expeditions grant 1 firewood, Long 2, Exhausting 4. Courtyard curios can yield firewood. | [verified-wiki] | https://darkestdungeon.wiki.gg/wiki/Camping |
| Camp point budget: 12 (14 with Outsiders' Bonfire built and a Leper, Hellion or Abomination in the party). Heroes start with 3 camping skills; more bought at the Survivalist. The Flagellant cannot use the shared skills. | [verified-wiki] | Camping |
| Meals: Starve (0 food, 20% damage, +15 stress), Half (2 food, none), Full (4 food, +10% HP), Feast (8 food, +25% HP, -10 stress); each dead member cuts costs by a quarter; Tapeworm: Feast 10. | [verified-wiki] | Camping |
| Night ambush 33% after camping unless prevented; Shieldbreaker in party may turn it into the snake illusion fight; light resets to 100. | [verified-wiki] | Camping |
| Afflicted heroes may refuse camping skills (33% each, per afflictions) and eating | [verified-wiki] | Afflictions |

Camping skills (cost in camp points) per class, paraphrased from https://darkestdungeon.wiki.gg/wiki/Camping_Skills [verified-wiki]. Shared (2 points each): Encourage (one companion -15 stress), Wound Care (heal 15%, cure bleed and blight; not Flagellant), Pep Talk (-15% stress damage for 4 battles; not Flagellant).

| Class | Skills (points; effect) |
|---|---|
| Abomination | Anger Management (3; self +20 stress, others -10), Psych Up (4; self +25% dmg, non-religious others gain stress), The Quickening (3; self +4 speed), Eldritch Blood (3; self +40% blight/bleed/disease resist, +20% stress) |
| Antiquarian | Resupply (1; random supply item), Trinket Scrounge (2; random trinket), Strange Powders (2; one companion resist buffs), Curious Incantation (1; self -50% stress) |
| Arbalest / Musketeer | Restring Crossbow or Clean Musket (3; self ranged acc/dmg/crit up, -2 speed), Field Dressing (2; companion chance of big heal, removes bleed), Marching Plan (3; all +2 speed), Triage (3; all heal 20%) |
| Bounty Hunter | This Is How We Do It (2; self +10 acc, +8% crit), Tracking (2; surprise modifiers), Planned Takedown (4; bonus vs size 2), Scout Ahead (3; +25% scouting) |
| Crusader | Unshakeable Leader (2; self -25% stress), Stand Tall (3; companion -15 stress, removes Mortality debuffs), Zealous Speech (5; party -15 stress, all -15% stress taken 4 battles), Zealous Vigil (4; self -25 stress, more if afflicted, prevents night ambush) |
| Grave Robber | Snuff Box (3; remove disease), Gallows Humor (4; self -25 stress, companions usually -20, sometimes +10; shared with Highwayman), Night Moves (2; +20% scouting), Pilfer (1; supply item) |
| Hellion | Battle Trance (3), Reject the Gods (2; self -30 stress, non-religious others gain stress), Sharpen Spear (3; +10% crit), Revel (3; party -20 stress plus mixed buffs/penalties 4 battles) |
| Highwayman | Gallows Humor (4), Unparalleled Finesse (4; dodge, speed, melee up), Clean Guns (4; ranged up), Bandit's Sense (4; less surprise, prevents night ambush) |
| Houndmaster | Hound's Watch (4; like Bandit's Sense), Therapy Dog (3; all -10 stress and -10% stress taken 4 battles), Man's Best Friend (2; self -20 stress), Release the Hound (4; +30% scouting) |
| Jester | Turn Back Time (3; companion -30 stress, extra -15 if afflicted), Every Rose Has Its Thorn (3; all -15 stress, -15% stress 4 battles), Tiger's Eye (3; companion +10 acc, +8% crit), Mockery (2; all -20 stress, one companion +20) |
| Leper | Let the Mask Down (1; self -25, others +5), Bloody Shroud (2; resists), Reflection (3; self -20 stress, +10 acc, +8% crit), Quarantine (3; self takes more HP damage; companions may get -20 or -15 stress) |
| Man-at-Arms | Maintain Equipment (4; +15% protection and damage), Tactics (4; +10 dodge, +5% crit self or all), Instruction (3; companion +10 acc, +3 speed), Weapons Practice (4; all +10% damage, chance +8% crit) |
| Occultist | Abandon Hope (1; self -25, others gain stress), Dark Ritual (4; light -100, self +15 stress, companion heals 50% and removes Mortality debuffs), Dark Strength (2; self +15 stress, companion +20% damage), Unspeakable Commune (3; all +7 stress, prevents ambush) |
| Plague Doctor | Experimental Vapours (4; companion heals 50%, increased healing received), Leeches (3; companion heals 15%, removes blight and disease), The Cure (1; self remove disease), Self-Medicate (3; self -10 stress, heals 20%, removes blight/bleed, +10 acc) |
| Vestal | Bless (3; companion +10 acc and dodge), Chant (3; companion stress reduction, more if religious), Pray (3; all stress reduction and protection), Sanctuary (4; heals and stress reduction for Mortality-debuffed companions, prevents ambush) |
| Flagellant | Lash's Anger (1; self +40 stress), Lash's Solace (3; self -50), Lash's Kiss (3; heal 33%, remove bleed/blight, +3 speed), Lash's Cure (2; remove disease) |
| Shieldbreaker | Snake Eyes (3; all +15% armour piercing), Snake Skin (3; self +15% protection and max HP), Sandstorm (3; companion cannot be marked), Adder's Embrace (2; self +20% blight chance and resist) |

Exact numbers for the fuzzy entries (the "bonus damage", "less surprise" strength, "stress reduction" size) were not captured by the fetch summary: treat them as [guess] until read from the install hero `.info.darkest` camping data (`dd-data` does not read them yet). Ambush-preventing skills: Zealous Vigil, Bandit's Sense, Hound's Watch, Unspeakable Commune, Sanctuary [verified-wiki].

Sim/planner needs: camp-skill table keyed by class and skill id (ids [guess]; names in install data), point-budget knapsack (12 or 14), meal tier choice, firewood count by expedition length, 33% ambush with preventing skills, refusals by afflicted heroes (33%), light reset to 100. A6 acceptance item (class skills only if data supplies them) can go ahead using this table as a cross-check, not as the source.

## 4. User PC experiments (items only the game can settle)

1. **E-CAMP**: in a spare slot, open the camping UI with each class; record skill names, point costs and tooltip numbers (screenshots stay local). Expected: the table above. Record any mismatch and the build number.
2. **E-TRAP**: in a spare slot, walk 20 traps with a Grave Robber and a Vestal; record disarm success counts (expect about 50% vs 10%), damage per hero as % of max HP, stress given. Record resist values of the hero.
3. **E-HUNGER**: record every hunger prompt over three expeditions: light band, corridor first visit or re-entry, whether buffered. Expect re-entry chances 7.5/10/12.5% by band.
4. **E-TOWN**: record the exact cost and relief shown for each Abbey/Tavern/Sanitarium activity by hero bracket at upgrade level 0, and what happens when a second hero is sent to a single slot.
5. **E-LIGHT**: record light after each new-area step and explored step; confirm 6 vs 7 under Stygian.

## 5. Unanswered questions

1. Trap damage/stress values and disarm formula beyond the community base chances.
2. Whether obstacle by-hand costs apply per hero or once for the party.
3. Full per-curio outcome tables (install `curios/` data).
4. Weekly limits on town activities (none found); whether one hero can use two buildings in a week.
5. Precise class camping skill numbers and game ids.
6. Stygian Blacksmith cost multiplier.
