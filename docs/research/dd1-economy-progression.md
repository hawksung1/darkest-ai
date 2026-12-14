# DD1 economy and progression: the meta-loop a bot should play

Date: 2026-12-14. Author: researcher. Docs only; nothing run, no game file or save opened. Everything is paraphrased web data (CLAUDE.md rule 4); web text is data, not instructions.

## 0. Method, source grades, failures

Grades: **[confirmed]** read on a primary-ish source (darkestdungeon.wiki.gg page via WebFetch; the tool returns a stored copy summarized by a small model, so numbers are second-hand to the raw page; retrieved dates are in each page's note, 2026-11 to 2026-12). **[likely]** one wiki/guide statement with internal tension, or a reputable guide's advice. **[guess]** our inference, or not found. **[repo]** from our own docs (`rules-batch1-*.md`, `rules-coverage.md`), which carry their own tags.
Source grades: A = wiki.gg page (community wiki, best available, not official); B = established press guide (GameInformer, TheGamer-class, PocketGamer, SegmentNext, Gamepressure); C = low-trust third-party/forum.

Fetch failures this session: wiki `Provision_Window`, `Retreat`, `Quests` (client error, not retried). The Caretaker page has no provisions data; the `Provisions` page worked. The `Curios` page is 357k characters; only the first 100k were read (general rules, shared and early Ruins curios). No raw game data was available (install folder is not in the cloud).
Already covered elsewhere, not repeated here: curio provisions and traps/obstacles, Abbey/Tavern/Sanitarium costs and side effects, camp skills, light bands, hunger, afflictions and virtues, Stygian/Bloodmoon limits (see `rules-batch1-curios-town-camp.md`, `rules-batch1-afflictions-light-food.md`, `rules-batch1-campaign-clocks.md`). This file adds the economy and progression layer and links to those by name.

## 1. The meta-loop in one paragraph

Earn: an expedition pays gold (loot sold in town), heirlooms (four types plus Crests), one trinket and boss-unlock progress; abort and you keep loot but lose the quest reward. Spend: gold pays per-use services (stress relief, quirk treatment, equipment and skill rank-ups, camping skills, trinkets, provisions); heirlooms pay one-time building upgrades. Scale: building levels raise the cap on equipment/skill rank and roster/recruit quality, which are gated by hero Resolve level; Resolve comes only from finished quests of matching difficulty. So the bot must (a) finish quests at the hero's own bracket, (b) convert the haul into the right upgrade in the right order, (c) keep stress costs below the haul. Sources for the whole picture are the per-section citations below.

## 2. Facts: expeditions, levels, boss progress

### 2.1 Quest tiers and hero level [confirmed unless noted]
| Fact | Tag | Source (grade) |
|---|---|---|
| Quest lengths: short, medium, long (darkestdungeon.wiki.gg gives no room counts). Difficulty tiers: Apprentice = level 1, Veteran = 3, Champion = 5; Darkest = 6 (only Darkest Dungeon and Brigand Incursion quests). | confirmed | https://darkestdungeon.wiki.gg/wiki/Expedition and https://darkestdungeon.wiki.gg/wiki/Resolve (A) |
| Hero joins a quest if hero level is equal to, or one above, the quest level; two or more above refuse. (Radiant is more lenient: heroes up to level 4 may enter Novice dungeons, any hero Veteran or Champion.) | confirmed | Resolve; https://darkestdungeon.wiki.gg/wiki/Game_Modes (A) |
| Underleveled hero: +20 stress on entry per level of gap and +25% stress damage per gap level; level 0 heroes always take this on their first expedition. | confirmed | Resolve (A) |
| Resolve XP per completed quest (Apprentice / Veteran / Champion): Shrieker-type 1/2/4, short 2/4/8, medium 3/6/12, long 4/8/16, boss 4/8/16. Retreat gives no XP. | confirmed | Resolve (A) |
| Total XP to reach levels 1..6: Darkest/Stygian 2, 8, 14, 24, 36, 48; Radiant 2, 7, 13, 21, 29, 40. | confirmed | Resolve (A) |
| Each Resolve level: +10% resist to stun, blight, bleed, movement, debuffs, plus trap-disarm bonus; unlocks gear ranks and advanced skills via the Blacksmith/Guild gates. | confirmed | Resolve (A) |
| Heroes below the dungeon level lose 5% virtue chance per level short (stress outcome at 100). | confirmed | https://darkestdungeon.wiki.gg/wiki/Virtue ([repo] rules-batch1-afflictions) |
| Derived: a level-0 hero needs one short Apprentice (2 XP) for level 1; level 3 (14 XP total) is about 4-5 Apprentice quests of mixed length; level 5 (36) needs Veteran runs; level 6 (48) needs Champion runs. | guess (arithmetic on the XP rows above) | derived |
| Quest rewards scale with length and difficulty: gold, heirlooms, a trinket, boss-unlock progress. Exact gold/heirloom numbers per quest not found. | confirmed (qualitative); numbers open | Expedition (A) |

### 2.2 Bosses
| Fact | Tag | Source |
|---|---|---|
| Each of the four regions has two bosses per difficulty: Ruins Necromancer and Prophet; Weald Hag and Brigand Cannon; Cove Siren and Drowned Crew; Warrens Swine Prince and Flesh. | confirmed | https://darkestdungeon.wiki.gg/wiki/Boss (A) |
| Bosses unlock by finished quests in the matching region. Progress per success: Apprentice 50/75/100% (short/medium/long); Veteran 33/50/67%; Champion 25/30/40% (Champion numbers marked by the wiki as 2018 in-game observation). Overflow carries to the next boss; boss quests themselves do not count. | confirmed (Champion row: likely) | Boss (A) |
| Boss expeditions always award a Very Rare trinket; Champion boss kill awards a Trophy trinket. | confirmed | https://darkestdungeon.wiki.gg/wiki/Trinkets (A) |
| Boss expedition heirloom pattern: Ruins gives Busts and Crests, Weald Deeds and Crests, Warrens Portraits and Crests, Cove Crests (wiki wording on Cove's multiple is unclear). | likely | https://darkestdungeon.wiki.gg/wiki/Loot (A) |
| Boss kills also give Blueprints (Crimson Court districts) when Veteran or higher; first Blueprint comes from the week-10 Cornerstone event. | confirmed | https://darkestdungeon.wiki.gg/wiki/Districts (A) |

### 2.3 The Darkest Dungeon (final)
- Four fixed-map quests, all required: We Are The Flame, Lighting the Way, Belly of the Beast, Hell is in the Heart. Encounters give almost no loot; the quest reward is the payoff. Retreat costs one random hero; the final quest cannot be abandoned. [confirmed] https://darkestdungeon.wiki.gg/wiki/Darkest_Dungeon_(location) (A); no hero-level or prior-boss prerequisite is stated on that page [confirmed absent]. A Darkest-level quest implies level-6 heroes by the 0-2 rule above, and a Steam thread advises level-6 heroes with level-5 gear [guess/C] (see `rules-batch1-campaign-clocks.md` 2.5-2.6).
- Finishing a quest there resets all heroes' stress and cures afflictions. [confirmed, repo] campaign-clocks 2.1.
- Failed/aborted run with a level 5 or 6 hero present: remaining heroes get double Resolve XP next quest. [confirmed] same page (A).
- Stygian: lost at week 86 and at 12 deaths; Bloodmoon 100 weeks, 16 deaths; Radiant lowers Blacksmith and treatment costs and doubles idle stress healing; Stygian raises Blacksmith costs. [confirmed] Game_Modes, [repo] campaign-clocks 1.x.

## 3. Facts: in-dungeon yield

### 3.1 Loot values [confirmed unless noted] (https://darkestdungeon.wiki.gg/wiki/Loot, A)
- Gems per unit: Citrine 250, Jade 375, Onyx 500, Emerald 750, Sapphire 1,000, Ruby 1,250, Trapezohedron 3,500 (stack 1 or 2).
- Gold stack: worth 1,750 per stack base, with an extra 750 per Antiquarian in the party (as summarized; the wiki phrasing is ambiguous, treat the exact formula as likely, not certain). Jute Tapestry 4,500. Antiques appear only with an Antiquarian: Rare 1,250, Minor 500 each, stacks up to 20. Consecrated Pews 2,500, only from the Prophet's Pews.
- Geological Studyhall (Color of Madness DLC) adds +1 to gem stack size. Antiquarian raises gold stack limit and is the only class that picks antiques (B: gamenguides).
- Gems guidance from a guide (C/B): always carry Emerald, Sapphire, Ruby; Citrine usually not worth a slot. [likely]
- Dungeon heirloom stack caps: Crests 12, Busts and Deeds 6, Portraits 3. [confirmed] https://darkestdungeon.wiki.gg/wiki/Heirlooms (A). Inventory slot count and the per-stack-size for non-gem loot: not found [guess/open].
- Low light increases extra-loot chance after fights (25% Dim up to 95% Black as Pitch) [confirmed, repo]; at the cost of ambush, stress and monster damage. Guide: "torch manipulation" before the last kill for a loot bonus (C/B, likely). Whether the bonus is rolled at fight end or at loot drop: unknown.
- Achievements that show scale: 20,000 gold from one quest; 30 heirlooms from one quest. [confirmed] Loot (A). So a strong run is order 10^4 gold.

### 3.2 Heirlooms
- Types: Busts (Abbey, Sanitarium), Portraits (Guild, Tavern), Deeds (Stage Coach, Blacksmith), Crests (all; Nomad Wagon, Survivalist, furnace-type discounts use Crests). Crimson Court adds Blueprints and Invitations. [confirmed] Loot/Heirlooms.
- Region bias: Ruins Busts, Warrens Portraits, Weald Deeds, Cove Crests; any region can drop any type; some quest end rewards guarantee heirlooms. [confirmed] Heirlooms page.
- Trade ratios (given:received): Crest to Bust/Deed 3:1, to Portrait 6:1; Bust to Crest 2:3, Bust to Deed 3:2, Bust to Portrait 3:1; Deed to Crest 2:3, to Bust 3:2, to Portrait 3:1; Portrait to Crest 1:3, to Bust/Deed 2:3. Comet Shards trade one way to heirlooms (3:2 Crest, 3:1 Bust/Deed, 6:1 Portrait). [confirmed] Heirlooms (A). Note: Crests are the cheapest type; Portraits the most valuable; every conversion loses value, so convert only when one type is the sole blocker.
- Where the trade happens (building/event) was not stated in the pages read [guess open].

### 3.3 Trinkets [confirmed] https://darkestdungeon.wiki.gg/wiki/Trinkets (A)
- Each quest awards one trinket; rarity rises with length and difficulty (Common on short Apprentice to Ancestral on long Champion). Boss quests: Very Rare. Dead hero's trinkets are recoverable only by winning the battle, not by fleeing.
- Two per hero, swappable mid-mission. Sell values: Very Common 750, Common 1,125, Uncommon 1,500, Rare 2,250, Very Rare 3,750, Ancestral and Crimson Court 7,500; Darkest Dungeon, Trophy, Crystalline, Keepsake, Thing trinkets cannot be sold. Unique ones cannot be duplicated.
- Nomad Wagon buy prices (Very Common 5,000 to Very Rare 25,000) are far above sell value (roughly 4.4-6.7x), so buying trinkets is a late gold sink; the Nomad New Year event halves them. [confirmed] https://darkestdungeon.wiki.gg/wiki/Nomad_Wagon (A); ratio is arithmetic.
- Unequip trinkets before Tavern/gambling: they can be lost there. [confirmed Tavern outcomes in `rules-batch1-curios-town-camp.md`; B: GameInformer].
- Which trinket is "best" is not sourced [guess/open].

### 3.4 Curios, chests, locked things (without repeating the existing tables)
- Interact by hand or with a provision; items can improve odds; a room holds at most one curio, a corridor several; curios never block movement (obstacles do). Loot comes from per-curio pools; low light and Antiquarian add loot. Effects usually hit only the selected hero, so choose a high-resistance hero or use Holy Water for risky ones. [confirmed] https://darkestdungeon.wiki.gg/wiki/Curios (A, first 100k chars).
- Skeleton Key (200 gold, stack 6): opens strongboxes and doors (curios only). Heirloom chests have a hidden compartment opened by a key for extra heirlooms; Ancient Artifact: key opens a compartment with a trinket or Puzzling Trapezohedron; Unlocked Strongbox opens by hand with some Blight risk; Iron Maiden: Medicinal Herbs give guaranteed loot; Altar of Light: Holy Water gives a bigger buff. [confirmed] Curios page and https://darkestdungeon.wiki.gg/wiki/Provisions (A).
- Without the right item the outcome is random and can include stress, bleed, blight, disease or negative quirks [likely, C] (curios-town-camp section 1). Ornate Trunk / Locked Chest / Travellers Tent entries were not on the page's first 100k chars [open].
- Forced curio interaction by hand for heroes with certain quirks/afflictions; some also steal loot; the wiki calls curing these high priority. [confirmed] Curios page.
- Per-curio loot tables, gold amounts, and key counts: not captured [open, experiment E-LOOT below].
- Mission types: Cleanse (all fights), Explore (about 90% of rooms), Kill the Boss, Activate (three altars), Gather (three relics). [likely] https://gamepressure.com/darkestdungeon/missions/z175bc (B). Camps allowed rise with length (short none, medium one, long two; firewood given 0/1/2). [confirmed] Provisions/Camping; Gamepressure agrees.

### 3.5 Room types and yield
The wiki pages read give only: curio rooms and treasure rooms exist and hold curios; boss/story quest rooms are fixed; the Darkest Dungeon yields almost no loot. A per-room-type yield table (battle, treasure, curio, empty, boss) was not found. [guess/open: experiment E-ROOM]

### 3.6 Retreat, partial loot, wipe
- Abort: loot gathered is kept, the quest reward is forfeited, heroes take stress (stress amount not read). [confirmed] https://darkestdungeon.wiki.gg/wiki/Expedition (A). Gamepressure agrees that gold and items return as long as one hero lives (B).
- All heroes die: all loot is lost; completed objectives still pay. [confirmed] Expedition (A).
- Retreat is not free in the Stygian modes (options locked to hardest) and costs a hero in the Darkest Dungeon. [confirmed, repo] campaign-clocks 1.7 / location page.
- A guide says "retreat when a fight turns bad; camp before the boss room" and that there is no save-file time limit in the base campaign [likely, B: GameInformer]. In Stygian/Bloodmoon a week limit applies. [confirmed, repo]
- Retreat also yields no Resolve XP. [confirmed] Resolve.

### 3.7 Provisions and the light/hunger economy [confirmed] https://darkestdungeon.wiki.gg/wiki/Provisions (A)
Food 75 (stack 12), Shovel 250 (4), Antivenom 150 (6), Bandage 150 (6), Medicinal Herbs 200 (6), Skeleton Key 200 (6), Holy Water 150 (6), Laudanum 100 (6, cures Horror), Torch 75 (8, +25 light). Firewood is free by length (0/1/2). Dog Treats free with a Houndmaster. Sell-back: the page says unsold items are sold automatically on return to mission selection and also says refunds are at a reduced price; Radiant returns slightly more. The base refund rate is not stated [open]. Recommended counts per length: not found on any page read; light/hunger rules in `rules-batch1-afflictions-light-food.md` (torch +25 per 75 gold, 6 light per new area, corridor hunger refusal 20% HP and 20 stress).

## 4. Facts: the hamlet (spending)

All numbers [confirmed, A] unless tagged. Currency split: gold for services, heirlooms for building levels. "H" = heirlooms.

### 4.1 Upgrade tables
| Building track | Effect | Cost per level (heirlooms) | Hero gate | Source |
|---|---|---|---|---|
| Blacksmith (Deeds + Crests) | weapon/armor cap rank 2/3/4/5 | L1 8+8; L2 20+21; L3 32+35; L4 44+49 | min Resolve 1/2/3/5 | https://darkestdungeon.wiki.gg/wiki/Blacksmith |
| Furnace | -10% gear cost per level | 4+4, 9+10, 14+15, 18+20, 24+26 | n/a | same |
| Gear rank gold cost (rank 2/3/4/5) | Darkest 750/1750/3000/6000; Stygian/Bloodmoon 750/2000/4000/8000; Radiant 750/1500/2500/4000 | gold | n/a | same |
| Weaponsmith gains DMG, CRIT, SPD; Armorsmith gains max HP and DODGE (exact per-rank values not on page) | | | | same |
| Guild Instructor Mastery (Portraits + Crests) | skill rank cap 2/3/4/5 | 6P+14C; 15P+38C; 24P+60C; 33P+84C | Resolve 1/2/3/5 | https://darkestdungeon.wiki.gg/wiki/Guild |
| Guild Training Regimen | -10% skill cost per level | 2P+6C, 5+14, 8+21, 11+29, 14+36 | none stated | same |
| Skill gold cost (base to Regimen 5) | unlock 1000 to 500; rank2 250 to 125; rank3 750 to 375; rank4 1250 to 625; rank5 2500 to 1250 | gold (currency inferred) | | same |
| Stage Coach Network (Deeds + Crests) | weekly recruits 3/4/5/6/7 | 3D+4C, 8+10, 16+15, 20+20, 25+26 | n/a | https://darkestdungeon.wiki.gg/wiki/Stage_Coach |
| Hero Barracks (Deeds + Crests) | roster 12/16/20/24/28 | same cost row as Stage Coach | n/a | same |
| Experienced Recruits (Busts + Crests) | chance of level-1/2/3 recruits 18.75%/12.5%/6.25%; recruits arrive fully geared | 9B+12C, 12+16, 15+20 | needs Guild/Blacksmith/Instructor at level 2/3/4 | same |
| Nomad Wagon (Crests) | trinkets in stock 4/6/8/12 | 10, 26, 42, 58 | n/a | https://darkestdungeon.wiki.gg/wiki/Nomad_Wagon |
| Merchant Network (Crests) | -10% trinket price per level | 8, 18, 28, 38, 46 | n/a | same |
| Survivalist Bonfire (Crests) | camping skill cost 1,750 gold, -10% per level | 15, 35, 54, 72, 92 | n/a | https://darkestdungeon.wiki.gg/wiki/Survivalist |
| Abbey (Busts + Crests), Tavern (Portraits + Crests), Sanitarium (Busts + Crests) | six levels each: relief up, cost -15% twice, slots 1 to 3 | per-level heirloom costs not captured | n/a | https://darkestdungeon.wiki.gg/wiki/Hamlet; services in `rules-batch1-curios-town-camp.md` |
| Graveyard, Ancestor's Memoirs | record only, no upgrades | n/a | n/a | https://darkestdungeon.wiki.gg/wiki/Hamlet |

Level-0 recruits: 1-2 positive and 1-2 negative quirks; each Resolve level of a recruit raises both quirk counts by 1; at Resolve 1+ new recruits arrive with all combat skills unlocked plus an extra camping skill. [confirmed] Stage_Coach.
Heroes with weapon/armor Tinker quirks pay about 20% less at the Blacksmith. [confirmed] Blacksmith.
Crimson Court districts (Bank 5% weekly interest, Granary, Altar of Light, Training Ring, etc.) need Blueprints (first from the week-10 Cornerstone event; later from Veteran-or-higher boss kills) and cost gold plus a themed heirloom. [confirmed] Districts. Bank costs 15,000 gold and is called very strong late by a guide (C/B).

### 4.2 Upgrade ordering advice (human guides; no source computed an optimum)
- SegmentNext (B): 1) Stage Coach Network, 2) Hero Barracks to level 2 (16 roster), 3) Weaponsmithing 1, 4) Instructor Mastery 1, 5) Abbey Cloister and Transept to level 2 (faster stress recovery, cheaper treatment), 6) Weaponsmithing and Instructor Mastery level 2 when starting Veteran dungeons. Do not spend heirlooms randomly; they are scarce. [likely]
- GameInformer (B): prioritize roster size and carriage first, then weapons and skills; skip expensive quirk removal early because fresh recruits are cheap; max one row of stress-reduction options; after essentials, spend leftovers on the camping specialist and trinket vendor. [likely]
- Gamenguides (C/B): cost-reduction upgrades pay back over time; plan spending around cost-cutting town events (Bumper Crop, Town Fair). [likely]
- Why the Resolve gates matter: each building level needs at least one hero at a matching Resolve (1/2/3/5 for Blacksmith and Instructor), so spending past your highest Resolve hero is blocked. [confirmed gates; derived consequence]

## 5. Facts: party composition (grade B, [likely] opinion)
PocketGamer (B) per-region suggestions: Ruins Crusader, Vestal, Plague Doctor, Grave Robber (undead, blight works). Warrens Houndmaster, Bounty Hunter, Jester, Flagellant (blight-resistant beasts, heavy stress, bring a Jester). Weald Houndmaster, Plague Doctor, Highwayman, Hellion. Cove Occultist, Plague Doctor, Jester, Shieldbreaker (bleed weak, Eldritch). Darkest Dungeon composition not covered by that page [open]. Generic advice: bring a healer or stress reducer on every run (GameInformer, B); fit the party's level to the quest or heroes refuse (wiki, A). Rule 2.x below treats these as soft priors, not constraints.

## 6. Decision rules a bot can encode

Tags: C = confirmed, L = likely, G = guess. Each cites the section above, which carries the URL. A rule tagged G must not be hard-coded; keep it as a tunable switch.

Quest selection and level discipline
1. Send a hero only into a quest where hero_level == quest_level or hero_level == quest_level + 1 (a hero below the quest level is allowed but takes the underlevel stress penalty) (Apprentice 1, Veteran 3, Champion 5, Darkest 6); filter heroes otherwise. [C] 2.1 (Resolve, Expedition).
2. Level-0 heroes: put in short Apprentice quests only, accept the 20-stress entry penalty, bring a stress reducer; expect level 1 after one such quest (2 XP). [C penalty, G plan] 2.1.
3. Prefer finishing over retreating for XP: retreat gives 0 XP and no reward, while a finished long quest gives 4/8/16 XP. Bias quest choice toward long quests when resources allow; use short quests to level fresh recruits. [C for XP numbers, G for the bias] 2.1.
4. Pick the region by what you need: Ruins for Busts, Warrens for Portraits, Weald for Deeds, Cove for Crests (bias only; any type can drop). [L] 2.2, 3.2.
5. After an Apprentice-bracket party has levels 3, move to Veteran quests (level 3), and to Champion (level 5) only with a Resolve-5 hero; Blacksmith/Instructor level 4 gates also need Resolve 5. [C gates, G timing] 2.1, 4.1.
6. Boss quests: unlock progress per finished quest is 50/75/100% (Apprentice), 33/50/67% (Veteran). Schedule roughly 2 Apprentice long quests (or 3 Veteran long) in a region before expecting its boss; bosses are Very Rare trinket and Trophy sources. [C numbers] 2.2.
7. Final quests: do not start the Darkest Dungeon until the party can field four level-6 heroes (and ideally level-5 gear), and in Stygian/Bloodmoon start with a safety margin against the week/death clock (community: begin by about week 82 at the latest; Heart fight with short party if 10-11 deaths). Resolve for full party: 48 XP per hero, so Champion-tier runs for about 3-4 heroes must start well before. [C clocks, L timing, G XP planning] 2.3.

In-dungeon
8. Collect all loot after each fight and all curios in reach; loot kept on retreat, lost on wipe. Treat the dungeon's loot as unsecured until at least one hero survives the return. [C] 3.6.
9. Open a curio with its matching provision when owned; use a skeleton key on strongboxes, chests, artifact compartments and doors; use hand-interaction only for hero-resistant or no-item cases; choose the highest-resist hero as the interactor. [C that items improve odds, L for per-curio mapping, per-curio table open] 3.4.
10. Do not buy more keys than the expected number of locked curios; default kit by length: torches 4-6 (short) to 8+ (long), food about 1-2 per hero per expected corridor check (see light/hunger doc), 1-2 shovels (Weald 2+), 1 key, 1 holy water, 1 antivenom, 1 bandage, 1 herbs. [G; only prices and obstacles are confirmed] 3.7, curios-town-camp 1.
11. Obstacle: use a shovel when owned; by hand costs 20% max HP, 15 stress and 20 light. [C, repo] curios-town-camp.
12. Retreat when: (a) a hero is near death or stress near 100 with no remedy, (b) torches/food are exhausted and corridors remain, (c) weeks/deaths clock is not binding and the haul to protect exceeds the expected loss; abort forfeits the quest reward and XP, so only abort when expected loss of a hero or a stress break exceeds the reward. In Stygian modes weigh the week clock. [C consequences, G thresholds] 3.6.
13. Camp once before the boss room on medium/long quests when firewood is available; spend camp points on stress reduction and healing first. [L] GameInformer; camp rules in curios-town-camp 3.
14. Light: dim light raises loot and risk; a bot may keep light 50+ by default and lower it only before the last kill of a fight or in a treasure room when the party has resist and stress margin. [L] 3.1.
15. Antiquarian in the party: take it when expected antique/gold stacks matter (extra gold stack, antiques only with her). [C effect, G value] 3.1.

After the dungeon (hamlet)
16. Convert loot to gold first, then pay stress/affliction costs before anything else that week, because an afflicted hero refuses actions and a stressed hero may fail the next quest. [L] GameInformer; Afflictions.
17. Stress treatment cost is an economic term: a Cloister visit costs 1000/1400/1800 and relieves 45; Transept 1250/1750/2250 and 55; Penance Hall 1500/2100/2700 and 65 (base values by bracket) so the cost per point of relief is roughly 22-28 gold in the Apprentice bracket and about 31 at Champion. Prefer idle recovery (5 per week) when the hero is not needed. [C costs; per-point arithmetic derived] curios-town-camp 2.
18. Prefer the Abbey to the Tavern unless gold is tight: lower side-effect cost (Tavern has bender/lost trinket/gold loss outcomes). Unequip trinkets before the Tavern. [C outcomes, L preference] curios-town-camp 2; Trinkets.
19. Early game: do not pay quirk removal (1500-2700 gold each) unless the quirk blocks the hero (forced curio interaction, steals loot, heavy penalty); dismiss and replace weak fresh recruits instead. [L] GameInformer; Curios page.
20. Upgrade order (first pass, tunable): Stage Coach Network 1-2 and Hero Barracks 1-2 first; then Blacksmith 1 plus Weaponsmith; Guild Instructor 1; Abbey Cloister/Transept 2; then Blacksmith/Instructor 2, Furnace and Training Regimen discounts; Nomad Wagon and Survivalist last (they are Crest-only sinks). [L] 4.2.
21. Spend only on a track you can use: skip a building level if no hero meets its Resolve gate (Blacksmith 1/2/3/5, Instructor 1/2/3/5). [C] 4.1.
22. Weapons before armor early (damage kills faster, shortens fights and stress); re-evaluate when Veteran bosses start dealing burst damage. [L, one guide] SegmentNext; the "damage first" framing is the guide's opinion, not tested.
23. Gear and skills: pay for rank-ups on heroes likely to survive (level 3+), not on fresh level-0 recruits; Blacksmith rank cost climbs steeply (Stygian rank 5 is 8,000 per piece). [C costs, L policy] 4.1.
24. Convert heirlooms only when one type is the sole blocker: ratios always lose value (Bust to Portrait 3:1). [C] 3.2.
25. Trinkets: equip the highest-rarity relevant trinkets on the strongest heroes; sell duplicates you cannot use for 750-3,750 (7,500 Ancestral/Crimson Court), keep uniques; buy from the Nomad Wagon only late or during Nomad New Year (half price). [C values, L policy] 3.3.
26. Stage Coach rule: each week, scan recruits and keep class diversity; hire for the next region's party first (see section 5). [L] 5.
27. Idle plan: keep a bench of heroes recovering stress while the active team works; 5 stress per week idle base (15 with Puppet Theatre). [C, repo] curios-town-camp 2.

Clock-aware (Stygian/Bloodmoon)
28. Under a week/death clock, replace "retreat early" with tighter risk budgeting: avoid hero deaths (limit counts), do not waste weeks on short quests, front-load heirloom upgrades that unlock Veteran/Champion gating. [C clocks, G policy] 2.3.

## 7. What must be measured in the real game (user PC experiments)

All in a spare slot only (`profile_1`; never `profile_0`). Record build number and DLC set. Screenshots stay local under `logs/`. Procedure format: steps, expected, record.

- **E-LOOT (gold per stack, inventory slots, heirloom caps).** Run 10 short Apprentice quests per region with the Antiquarian absent and present on alternating runs. Record: loot stack contents after each fight and curio (item id, count, tooltip sell value), inventory slot count, gold gained at return. Expected: gem values 250-3,500, heirloom stack caps 12/6/6/3. Record deviations; record whether the 1,750 gold stack and the Antiquarian +750 match.
- **E-ROOM (yield per room type).** For 10 runs per length, log each room (battle/treasure/curio/empty/boss), loot and heirlooms obtained there. Expected: treasure/curio rooms carry the loot; record frequencies and average gold per room type.
- **E-CURIO.** For each curio met, perform hand then (in a duplicate scenario if possible) the correct provision; record outcome distribution. Expected: provisions raise odds; hand outcomes include negative quirks sometimes. Record counts per curio id and item id; confirm Skeleton Key behaviour on locked doors and chests.
- **E-RETREAT.** Retreat from two runs after loot gathered; record loot kept, stress applied per hero, whether the reward is forfeited, hero stress in the town view. Also check from the save (see E-CLK) whether partial loot is saved before return.
- **E-QREWARD.** Record the offered quest list for 4 weeks: tier, length, region, gold and heirloom reward per quest shown, and after completion the actual heirlooms and gold paid.
- **E-LEVEL.** Record XP gained per finished quest by tier and length versus the table in 2.1, whether a level-2 hero is allowed into Veteran, and the exact stress added on entry for gaps of 1 and 2 levels.
- **E-BOSS.** Record the boss-progress bar after each completed quest by tier and length; confirm 50/75/100 and 33/50/67 and the Champion row (25/30/40).
- **E-UPG.** At each building record the exact heirloom cost and effect of level 1 and 2 (Abbey, Tavern, Sanitarium, Blacksmith, Guild, Stage Coach, Nomad Wagon, Survivalist), the required Resolve gate, and the displayed per-rank stat gains at the Blacksmith and Guild.
- **E-PROV.** Record provision buy prices, stack sizes, refund value for unused items when you return, and the Caretaker's provisions window; record how many torches/food/keys a short, medium and long quest actually consumed in 5 runs each.
- **E-TRINKET.** Record trinket rarity per quest tier/length and boss type, and which rarities sell for what; check Nomad Wagon stock size and price.
- **E-DDUN (final prerequisites).** In a spare-slot save near the end, record whether the Darkest Dungeon quests need a hero level, a boss kill, or a Resolve-5/6 hero, and the exact refusal wording. (The clock fields are covered by E-CLK in `rules-batch1-campaign-clocks.md`.)
- **E-STRESSCOST.** Over 10 weeks record stress points relieved versus gold spent per activity and bracket (confirms the per-point costs used in rule 17), and weekly idle relief with and without the district.

## 8. Unconfirmed items and open questions

1. Exact room counts per quest length and per-room-type yield.
2. Per-curio outcome tables and gold amounts; the Ornate Trunk/Locked Chest/Travellers Tent entries.
3. Gold and heirloom rewards per quest tier and length.
4. Provision sell-back rate; recommended counts per length (no source found).
5. Abbey/Tavern/Sanitarium building-level heirloom costs; per-rank Blacksmith and Guild stat gains.
6. Where heirlooms are traded; whether Darkest Dungeon quests have a hero-level or boss prerequisite.
7. The source "Resolve" page says hero level equal or one above the quest level is accepted, the Expedition page says two or more above refuse: consistent, but Radiant is more lenient and the Radiant rule is not detailed for Darkest/Stygian.
8. Whether guide advice (upgrade order, party sets) holds under Stygian; none of the guides is tied to Stygian play.
