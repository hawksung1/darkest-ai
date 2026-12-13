# DD1 rules coverage: what the game has, what we model, what the advisor uses

Date: 2026-12-13. Author: research engineer. Trigger: user instruction 2026-12-13 ("the AI must know every Darkest Dungeon 1 rule"). Docs only; nothing was run on the user's PC and no game file is in the repo.

## 1. Method, sources, and how to read this

- **Wiki pages read** (WebFetch, paraphrased; the fetch tool returns a stored copy, dates in each page note are 2026-10 to 2026-12): [Stress](https://darkestdungeon.wiki.gg/wiki/Stress) (W-Stress), [Torch](https://darkestdungeon.wiki.gg/wiki/Torch) (W-Torch), [Camping](https://darkestdungeon.wiki.gg/wiki/Camping) (W-Camp), [Curios](https://darkestdungeon.wiki.gg/wiki/Curios) (W-Curios, first 100k of 357k characters only), [Quirks](https://darkestdungeon.wiki.gg/wiki/Quirks) (W-Quirks), [Hamlet](https://darkestdungeon.wiki.gg/wiki/Hamlet) (W-Hamlet), [Difficulty](https://darkestdungeon.wiki.gg/wiki/Difficulty) (W-Diff), [Afflictions](https://darkestdungeon.wiki.gg/wiki/Afflictions) (W-Afflict), [Trinkets](https://darkestdungeon.wiki.gg/wiki/Trinkets) (W-Trinkets, first 100k of 349k characters only), [Bosses](https://darkestdungeon.wiki.gg/wiki/Bosses) (W-Bosses), [Heroes (Darkest Dungeon)](https://darkestdungeon.wiki.gg/wiki/Heroes_(Darkest_Dungeon)) (W-Heroes, first 100k of 214k), [Obstacles](https://darkestdungeon.wiki.gg/wiki/Obstacles) (W-Obst), [Expeditions](https://darkestdungeon.wiki.gg/wiki/Expeditions) (W-Exped).
- **Pages that failed to fetch** (client error): Torchlight, Combat, Traps, Dungeons, Stygian_Difficulty. `Status_Effects` is only a redirect stub. So **no wiki source was obtained this session for**: light-meter band numbers, trap rules, per-dungeon monster lists, per-boss mechanics, status-effect numbers, hero skill tables. Those rows rely on the repo's own references (design doc S-numbers, `rules.json`) and are marked accordingly. Follow-up: retry with other page names or the Fandom mirror, or read the numbers from the install via `dd-data` on the user's PC.
- **Game-data names** (`shared/rules.json`, `heroes/<class>/<class>.info.darkest`, `monsters/`, `effects/`, `buffs/`, `quirks/`, `traits/`, `dungeons/<d>/<d>.<level>.mash.darkest`, `modes/new_game_plus`, `dlc/<appid>_<name>/`) come from the repo's own docs (`docs/research/darkest-format.md`, `docs/design/dd-sim.md`, `crates/dd-data/src/loader.rs`). They were not re-checked against an install in this task.
- **Code paths** were read, not run. "Modeled in dd-sim" uses the repo's fidelity ledger (`docs/design/dd-sim.md` section 11) cross-checked against `crates/dd-sim/src/{sim,rules,content}.rs`.
- **Tags**: [wiki] stated by a page above; [data] read from a game data file by the repo's parser; [design] repo design doc; [unverified] not confirmed by any source read this session (includes everything from my memory of the game).
- **Priority for beating Stygian** (P0 = decides runs, P1 = clearly matters, P2 = polish or late, P3 = not needed): judged from the run structure (roster, stress, light, provisions, boss fights), [unverified] as a ranking; it is a judgement, not a measurement.
- **Advisor** = `dd-advisor` live path (`dd-app`: `live.rs`, `advice.rs`, `clickflow.rs`, rule Brain in `dd-brain`). Today it advises **combat turns only**: no code outside dd-sim/dd-brain produces `Walk`, `Camp`, `Interact`, `Embark`, `Spend`, `Recruit` or other non-combat `ActionKind`s (grep of `crates/`, 2026-12-13), although `dd-core` defines them and `dd-ui` has clickable anchors for some town/dungeon buttons.
- Wiki text is not copied; short paraphrased facts only.

## 2. Matrix

Columns: **Rule** | **Source** | **Modeled in dd-sim?** | **Used by advisor?** | **Priority (Stygian)**.

### 2.1 Combat core

| Rule | Source | dd-sim | Advisor | Prio |
|---|---|---|---|---|
| Initiative: speed plus a die roll, ties unknown | [data] `rules.json` `initiative_die`; design S6/S8 | yes: `sim::start_round`, tie rule approximated [unverified] | yes (turn order in obs) | P1 |
| Hit chance = accuracy - dodge (+ hidden bonus), floor 5%, ceiling | [data] `rules.json`; [unverified] ceiling | partly: `sim::hit_chance`, ceiling is our choice | yes | P0 |
| Crit chance and crit multiplier tables | [data] `rules.json` crit tables | yes: `sim::crit_chance`, `crit_mult` | yes | P1 |
| Damage roll, protection (cap), rounding, min damage | [data] hero/monster `.info.darkest`; cap/rounding [unverified] | partly: `sim::damage_range`, `prot_factor`, `final_damage`; rounding is a switch | yes | P0 |
| Death's Door, deathblow resist, DD recovery debuffs | [data] hero `deaths_door`, `rules.json`; W-Stress (heart attack puts a hero on DD) | yes/partly: `sim::enter_deaths_door`, `kill_hero`; recovery buffs approximated | yes | P0 |
| Stun and stun recovery buffs | [data] effects, `rules.json` `stun_recovery_buffs` | partly: stun yes, recovery buff no (ledger X) | partly | P1 |
| Bleed / blight DoT stacks, crit adds duration | [data] effects; design S3 | partly: `sim::tick_dots`; DoT-crit bonus missing | yes | P1 |
| Riposte | [data] hero `riposte_skill`; design S4 | yes for heroes; no for monsters (`scenario` rejects) | yes | P1 |
| Guard / protect, marked (tag) targets | [data] effects, hero `tag` | yes/partly: `sim::clear_guarding`, mark yes, redirect rule [unverified] | yes | P1 |
| Push/pull/move, shuffle, size-2 units | [data] move specs | partly: moves yes, size-2 approximated; shuffle (`shuffleparty`, `shuffletarget`) no | partly | P1 |
| Corpses (kill then corpse unit) | [data] monster `death_class` | partly: design 5.1 | yes | P2 |
| Monster brain (skill/target desires, cooldowns) | [data] `monster_brains`; 23 desire kinds outside parser enum | partly (A): other desire kinds ignored | n/a (opponent model) | P1 |
| Multi-turn monsters, summons, life links | [data] monsters | partly (summon table one unit; life link approximated) | n/a | P1 |
| Captures, control (hero controlled by monster), stealth, prop units, size-3 units | [data] `controlled`, effects | no (scenario unsupported, ledger) | no | P1 |
| `?` random target skills; bonus initiative desires | [data] | no | no | P2 |
| Surprise and stall penalty in a fight | W-Exped (surprise rolled at battle start; light can trigger ambushes); stall: [data] key `does_count_towards_stall_penalty` | no (ledger X; keys treated benign) | no | P1 |
| Passing a turn costs stress (base 5 per W-Exped) | W-Exped; [data] `passed_turn_stress_dmg` | yes: `passed_turn_stress_dmg` key | yes | P2 |
| Retreat from a fight, failed retreat loses the turn | W-Exped | partly: `combat_retreat_chance` or 0.75 fallback | partly | P2 |
| Combat items (herbs, holy water, etc.) | repo `ActionKind::UseItem`; [data, relayed] `effect:` records flagged `.item` named after the item id (record keys relayed by the test engineer 2026-12-13, format only; `docs/research/supply-effect-records.md`; not run on the install by this code) | partly (D-077, `dd-sim::items`): torch (+25 wiki, no data record) and every supply whose record the compiler fully understands (bandage `cure_bleed`, antivenom `cure_poison`, medicinal herbs `clear_debuff` [semantics unverified, switch], holy water `buff_ids`, dog treats stat keys), applied from the loaded data; laudanum (`clear`), spice (`sequential_use_effects`) and any record with an unread field stay excluded and listed; district overrides not modelled; hero target picked by the sim [unverified]; turn cost user-stated, not measured | live: torch only (percent, no drawn badge: inventory anchors unverified); cure/clear/buff items are excluded live because the save reading provides no bleed/blight/buffs (own note) | P1 |
| Skill limits (`per_battle_limit`, `per_turn_limit`) | [data] hero skills | partly: battle limit read, turn limit only checked in content | partly | P2 |

### 2.2 Stress, resolve, afflictions, virtues

| Rule | Source | dd-sim | Advisor | Prio |
|---|---|---|---|---|
| Stress gauge 0-200; resolve test at 100; heart attack at 200 | W-Stress | yes: `sim::add_stress`, `enter_deaths_door`; stress after attack 150 [unverified] | yes | P0 |
| Virtue base chance 25%, then affliction by weight | W-Afflict | partly: chance modeled; weights not (afflicted flag only) | partly (flags from save) | P0 |
| Afflictions: Fearful, Paranoid, Selfish, Masochistic, Abusive, Hopeless, Irrational (base); Rapturous (Crimson Court); Refracted (Color of Madness) | W-Afflict | no act-outs (ledger X); stat changes via trait buffs yes in live advice | partly (buff part only; `affliction act-outs` listed in `omitted`) | P0 |
| Virtue types and buffs (names not read this session) | [data] `traits/` library | partly: buffs only; start-of-turn virtue effects no | partly | P1 |
| Virtue at 200 is lost and stress resets, no heart attack | W-Stress | yes | yes | P1 |
| Onset weight growth per repeated affliction (+2 with diminishing returns) | W-Afflict | no | no | P2 |
| Stress heal/relief: crits, kills (about 50% chance per W-Stress), crit heals, trap disarm, curios | W-Stress; [data] `rules.json` keys | yes/partly: kill/crit relief via data keys; curios no | yes (combat part) | P1 |
| Death witness stress, Death's Door companion stress | [data] `rules.json` | yes (`death_party_stress_*`, `deaths_door_*`) | yes | P1 |
| Horror stress over time | [data] | partly | yes | P2 |
| Entering a dungeon above hero level: 20 stress per level gap | W-Exped | no | no | P1 |
| Idle heroes recover 5 stress a week (15 with Puppet Theatre district) | W-Stress | no | no | P2 |
| Hero level (resolve level) raises resistances; levels gate dungeon brackets (Apprentice 1, Veteran 3, Champion 5, Darkest 6; heroes 2+ levels over refuse) | W-Heroes, W-Exped | partly (2026-12-13): `HeroSpec::level`, +10% per level to five resistances [wiki]; bracket gating and stress gap no | yes (level from save XP and mode) | P0 |

### 2.3 Heroes, skills, equipment

| Rule | Source | dd-sim | Advisor | Prio |
|---|---|---|---|---|
| Base classes (15): Abomination, Antiquarian, Arbalest, Bounty Hunter, Crusader, Grave Robber, Hellion, Highwayman, Houndmaster, Jester, Leper, Man-at-Arms, Occultist, Plague Doctor, Vestal | W-Heroes | partly: any class in `heroes/` loads (630 skill rows over 18 classes incl. DLC per `darkest-format.md`); strict compile only checked a 4-hero party | yes for skills it can resolve | P0 |
| DLC classes: Flagellant (Crimson Court), Shieldbreaker, Musketeer (free DLC); W-Heroes also lists Duelist and Runaway "from The Fire's Edge" | W-Heroes; Fire's Edge is **[unverified]** and outside the user's DLC list | no (Flagellant self-damage, Shieldbreaker tokens X) | no | P1 (Flagellant, Shieldbreaker) / P3 |
| 4 combat skills equipped from 7; 5 skill levels bought at Guild; weapon/armour 5 levels at Blacksmith | W-Heroes, W-Hamlet; [data] hero rows | yes for stats from level rows; skill selection is scenario input | partly (reads the save's selection) | P0 |
| Camping skills (each one level, bought at Survivalist, 3 at start) | W-Camp | no | no | P1 |
| Quirk caps: 10 total, 5 positive, 5 negative; 11th replaces a random one | W-Quirks | no | no | P1 |
| Quirk combat effects (stat buffs) at fight start | [data] `quirks/` (213 quirks) | partly: max HP and listed buffs in live advice; conditions the save cannot decide dropped | yes (partial, `quirk max HP conditions` in `omitted`) | P0 |
| Forced-curio-interaction quirks (about 20), some steal loot | W-Quirks, W-Curios | no | no | P2 |
| Diseases: caught in curios, combat effects | W-Curios; [data] | partly (caught in fight at most; weights unverified) | partly | P1 |
| Trinkets: 2 slots per hero; rarity tiers; class-restricted; set bonuses | W-Trinkets | partly (2026-12-13): `dd-data` loads `trinkets/*.entries.trinkets.json`; always-active modelled buffs, class restriction and max HP applied; conditional rules and sets not | yes for resolved trinkets; an unresolved one is listed in `omitted` and makes the screen/save party check fail closed | P0 |
| Trinket effects incl. combat buffs and unique/trophy rules | W-Trinkets | no | no | P0 |

### 2.4 Light, dungeon, curios, traps, obstacles

| Rule | Source | dd-sim | Advisor | Prio |
|---|---|---|---|---|
| Torch item: 75 gold, stack 8, +25 light | W-Torch; [data, relayed] no torch effect record found (light gain hard-coded in the game is an inference) | partly: torch changes in combat and the torch item use (D-075/D-077, `dd-sim::items`; +25 is the wiki figure, approximated; turn cost unverified); other supplies are modelled from effect data | yes (torch percent; no drawn badge, inventory anchors unverified) | P1 |
| Light meter bands and their effect on monsters, heroes, loot, surprise, scouting | [data] `rules.json` `darkness.range_table` (six combat columns, five out-of-combat); band semantics [unverified] (W-Torch gave no numbers) | partly: `sim::light`, `LightBand`, units unverified except hero crit | partly: scenario start torch level read from save | P0 |
| Light changes: curios (Shambler's Altar sets to 0 and summons the Shambler; Alchemy Table sets to 100), camp resets to 100, hand-clearing an obstacle costs 20 | W-Torch, W-Camp, W-Obst | no | no | P1 |
| Shambler ambush at torch 0 | W-Bosses | no | no | P1 |
| Curios: interact by hand or with a provision item; outcomes loot/stress/heal/DoT/disease/buff/quirk change | W-Curios | no (curio outcome effects `curio_result_type` read as benign, ~1270 effects) | no | P0 |
| Curio catalog (shared: Crate, Sack, Sconce, Stack of Books, Heirloom Chest, Ancient Artifact; Ruins: Alchemy Table, Altar of Light, Bookshelf, Confession Booth, Decorative Urn, Iron Maiden; more per dungeon) | W-Curios (partial page) | no; `dd-data` skips `curios/` dir | no | P0 |
| Specific curio effects: Stack of Books +100 stress, Pile of Scrolls removes a negative quirk, Damned Fountain +5 stress, Throbbing Cocoons heals 30 stress | W-Torch | no | no | P1 |
| Traps: scouting, disarm chance, trap resistance, damage/stress/disease outcomes | none read (page failed); [data] `trap` resistance in hero info | no (trap resistance dropped in live advice as meaningless in a fight) | no | P0 |
| Obstacles: shovel clears; by hand costs 20% max HP, 15 stress, 20 light | W-Obst | no | no | P1 |
| Courtyard Shifting Mist (torch clears; by hand about 18 stress each, teleport) | W-Obst | no | no | P2 |
| Hunger / food, starvation damage | W-Camp (meal tiers); [data] `rules.json` `meals_table` read by dd-data | no | no | P0 |
| Dungeon layout, rooms, corridors, doors, scouting, quest goals (Cleanse, Explore 90%, Gather, Activate, Boss) | W-Exped; [data] `.mash.darkest` tables; save `persist.map` | no (sim is combat only; save map view exists, meanings of `kind/knowledge/content/trap` numbers undocumented) | no | P0 |
| Expedition lengths short/medium/long (and exhausting per W-Camp); provisions bought at the Caretaker | W-Exped, W-Camp | no | no | P0 |
| Aborting an expedition: keeps loot, stress, quirk risk; one hero dies in Darkest Dungeon/Brigand runs | W-Exped | no | no | P2 |
| Inventory 16 slots, Collector ambush when at least 13 full | W-Bosses (13), slot count [unverified] | no | no | P2 |

### 2.5 Camping

| Rule | Source | dd-sim | Advisor | Prio |
|---|---|---|---|---|
| Camp in cleared rooms (not entrance) on medium+ expeditions; costs 1 firewood (1 medium, 2 long, 4 exhausting) | W-Camp | no | no | P0 |
| Meal tiers: Starve (no food, 20% damage, +15 stress), Half (2 food, no effect), Full (4 food, 10% heal), Feast (8 food, 25% heal, -10 stress); dead heroes cut cost by a quarter | W-Camp | no (meal table is parsed in dd-data, not used) | no | P0 |
| 12 camp points (14 with Outsiders' Bonfire and Leper/Hellion/Abomination) | W-Camp | no | no | P1 |
| Shared skills: Encourage (2 pts, -15 stress), Wound Care (2 pts, heal 15%, cure bleed/blight), Pep Talk (2 pts, stress dmg -15% for 4 combats) | W-Camp | no | no | P1 |
| Class camping skills (about 4 per class) | W-Camp says not listed; [data] hero `.info.darkest` camp skills not read by dd-data (loader has no camp-skill record) [unverified] | no | no | P1 |
| Night ambush 33% after camp unless prevented; light resets to 100 | W-Camp | no | no | P1 |

### 2.6 Dungeons, monsters, bosses

| Rule | Source | dd-sim | Advisor | Prio |
|---|---|---|---|---|
| Ruins, Weald, Warrens, Cove, Darkest Dungeon (and Courtyard, Farmstead for DLC) monster families and encounter tables | [data] `dungeons/<d>/<d>.<lvl>.mash.darkest`; design 11.1 | partly: first four dungeons level 1 strict-compile 34-45 of 44-48 fights each (11.1); higher levels and Darkest Dungeon not compiled | partly (monsters resolved by id) | P0 |
| Boss pairs: Ruins Necromancer/Prophet, Weald Hag/Brigand Pounder, Cove Siren/Drowned Crew, Warrens Swine Prince/Flesh; Darkest Dungeon bosses (Shuffling Horror, Templar Impaler/Warlord, Mammoth Cyst, Heart of Darkness) | W-Bosses | partly: boss records compile or are rejected (design 5.1); boss-specific mechanics (summons, life link, phases) partly | partly | P0 |
| Wandering bosses: Shambler (torch 0), Collector (13+ slots), Fanatic (2+ cursed heroes), Thing from the Stars (50% weekly shift) | W-Bosses | no | no | P1 |
| Event bosses Brigand Vvulf, Shrieker | W-Bosses | no | no | P2 |
| Monster skills, resistances, HP by mode | [data] `monsters/` (335 monsters, 742 skills) | yes/partly | yes | P0 |
| Brigand Incursion / Darkest Dungeon level 6 gating | W-Exped (names only) | no | no | P1 |

### 2.7 DLC (Crimson Court, Shieldbreaker, Color of Madness; Butcher's Circus excluded)

| Rule | Source | dd-sim | Advisor | Prio |
|---|---|---|---|---|
| Crimson Court: Crimson Curse (blood craving/satiation, Bloodlust/ bloodlight), Courtyard dungeon, Flagellant, Fanatic, Courtyard bosses (Crocodilian, Baron, Viscount, Countess, Garden Guardian), districts | W-Stress, W-Torch, W-Bosses, W-Hamlet; [data] `dlc/580100_crimson_court` | no (design DLC table: all X) | no | P1 |
| Bloodlight replaces torch effect with +3 accuracy for one battle in the Courtyard | W-Torch | no | no | P1 |
| Shieldbreaker: hero, snake illusion fight replacing the night ambush | W-Camp, W-Heroes | no | no | P1 |
| Color of Madness: Farmstead, Miller, The Sleeper, Thing from the Stars, Refracted affliction, Horror | W-Bosses, W-Afflict | no | no | P1 |
| Butcher's Circus (PvP) | excluded by the user | n/a | n/a | P3 |

### 2.8 Town and meta

| Rule | Source | dd-sim | Advisor | Prio |
|---|---|---|---|---|
| Buildings: Abbey, Tavern, Blacksmith, Guild, Sanitarium, Stage Coach, Nomad Wagon, Survivalist, Graveyard, Ancestor's Memoirs (plus Caretaker/Cartographer type features [unverified]) | W-Hamlet | no | no (the save's upgrade purchases are decoded read-only: `dd-save` `UpgradesView`) | P0 |
| Heirloom economy (Deeds, Crests, Busts, Portraits) and upgrade costs | W-Hamlet; save `persist.upgrades` | no | no | P0 |
| Stress treatment (Abbey, Tavern; Tavern riskier) and slot capacity | W-Hamlet, W-Stress | no | no | P0 |
| Sanitarium: remove one negative quirk and lock one positive a week (max 3 locked positives); negative quirks can become locked | W-Quirks | no | no | P1 |
| Stage Coach: weekly recruits with at least one positive and one negative quirk | W-Quirks, W-Hamlet | no | no | P1 |
| Nomad Wagon weekly trinket stock, trinket sale values 1 to 7500 | W-Hamlet, W-Trinkets | no | no | P2 |
| Weekly cycle; town events | W-Hamlet (events not described) | no | no | P1 |
| Roster management: dismiss, hero death permanent, Graveyard | W-Hamlet | no | no | P1 |

### 2.9 Modes

| Rule | Source | dd-sim | Advisor | Prio |
|---|---|---|---|---|
| Darkest, Radiant: mode choice fixed at campaign start | W-Diff | partly: unscaled | yes | P3 |
| Stygian: about 20% more monster health, slightly higher crit, more stress, options locked max; fail at week 86 or 12 hero deaths until the Heart is defeated | W-Diff | partly: HP x(1+0.2) applied in live advice from `new_game_plus_monster_max_hp_modifier`; crit/stress deltas and failure clocks not modeled | partly (HP only; `monster HP mode scaling` omitted when unknown) | P0 |
| Bloodmoon (needs Crimson Court): like Stygian, limits 100 weeks, 16 deaths | W-Diff; live run 2026-12-13 measured 15 -> 18 HP on skeleton defender (ledger) | partly (HP) | partly | P0 |
| Mode overlay files (`modes/new_game_plus`, `dlc/**/modes/bloodmoon`): other rules, effects, monsters | [data] | no: only the HP modifier is read (`mode_monster_max_hp_modifiers`) | no | P0 |
| Campaign clocks (week counter, hero-death counter) | W-Diff; save | no | no | P0 |

## 3. Coverage summary

- **Combat resolution core** is mostly modeled and used. The gaps that change decisions: affliction act-outs, trinkets, hero level, combat items, stall/surprise, monster ripostes, captures/controls, DoT crit bonus.
- **Everything outside a single fight** (dungeon walking, curios, traps, obstacles, light economy, hunger, camping, provisions, town, roster, upgrades, campaign clocks) has **no model and no advice**. The `ActionKind` set exists in `dd-core`; nothing produces those actions.
- **Data is partly read but unused**: `rules.json` `meals_table`, `darkness.range_table` out-of-combat columns, `affliction_onset_modifiers`; save views for map, estate, upgrades. `curios/`, `loot/`, `campaign/`, `dungeons/` are in `SKIP_DIRS` of `crates/dd-data/src/loader.rs` (only the first-dungeon mash tables are read by an example in dd-sim).
- Winning Stygian is mostly a **campaign-level resource problem** (roster, stress relief, trinkets, provisions, light) feeding fights, not only fight tactics [unverified, judgement]. That is why the backlog starts with the data pipeline and the out-of-combat rule models.

## 4. Backlog: the 20 most valuable missing rules

Sizing: **S** under ~150 lines, **M** ~150-500, **L** ~500-1500, **XL** over 1500 (code plus tests, rough). Order = value for beating Stygian per unit of work, [unverified] judgement. "Data" means reading game data through `dd-data` (read-only).

| # | Missing rule | Why it matters | Where | Size |
|---|---|---|---|---|
| 1 | **Trinket data and effects** (load `trinkets/`, rarity/slot/class rules, combat buffs, apply in live advice and sim) | Trinkets are among the largest stat sources; `trinkets` is listed as omitted in every live decision, so HP, dodge, crit, stress and resistances are wrong | `dd-data` loader + `dd-app/live.rs`, `dd-sim/content.rs` | L |
| 2 | **Affliction and virtue behavior** (act-outs, onset weights, per-affliction stat effects, virtue start-of-turn effects) | Afflicted heroes disobey and stress the party; this is the main Stygian run killer and is currently only a flag | `dd-data/traits.rs`, `dd-sim/sim.rs` | L |
| 3 | **Hero level / resolve level** in `HeroSpec` (resistance growth, bracket rules, 20 stress per level above entry) | Resistances and bracket gating change effect odds and who may go where; review M-7 open | `dd-sim/content.rs`, `dd-app/live.rs`, `dd-data/hero.rs` | M |
| 4 | **Light meter economy** (full band table semantics incl. loot, scouting, surprise, torch item +25, camp reset, curio set-to-0/100, Shambler at 0) | Light decides monster accuracy/crit and stress and drives provisioning; band units are unverified except hero crit | `dd-sim/rules.rs`, new dungeon-state module | M |
| 5 | **Curio catalog and outcomes** (load `curios/`, item interaction table, outcome distributions, forced-interaction quirks) | Curios give both the best loot and many deaths/diseases; the advisor cannot say "use key/holy water/skip" | `dd-data` + new `dd-sim` dungeon module | XL |
| 6 | **Trap and scouting model** (disarm chance, trap resistance, damage/stress/disease outcomes, scouting chance) | Needed for corridor walking; wiki page not fetched, so numbers must come from data | `dd-data` + dungeon module | L |
| 7 | **Obstacle clearing** (shovel vs hand: 20% max HP, 15 stress, 20 light; Shifting Mist) | Cheap, well-sourced rule; feeds provisioning advice | dungeon module | S |
| 8 | **Hunger and meal model at camp** (4 meal tiers, food cost scaling with deaths, starvation) | A camp is the main heal; the table is already parsed (`meals_table`) but unused | `dd-sim` new camp module, `dd-data/rules.rs` | S |
| 9 | **Camping skills** (shared Encourage/Wound Care/Pep Talk plus class camping skills, 12/14 points, buy at Survivalist, night ambush 33%) | Main stress/HP relief and ambush control; class skill data not yet read | `dd-data/hero.rs` + camp module | M |
| 10 | **Dungeon map model** (rooms, corridors, doors, tile kinds/knowledge/content decode, quest goals, path planning with scouting) | The advisor needs the map to recommend where to walk; save map numbers are undocumented | `dd-save/views/map.rs`, `dd-sim` or new `dd-plan` | XL |
| 11 | **Provisioning and inventory** (food/torch/shovel/key/holy water counts by expedition length and quest; 16-slot inventory; Collector ambush) | Under-provisioning is the common loss mode; pure arithmetic once data is read | new `dd-plan`; `dd-save/views/raid.rs` | M |
| 12 | **Combat items** (herbs, holy water, antivenom, bandages, etc.: effect data and `UseItem` in the mask) | **Done for the understood records (D-077, 2026-12-13)**; open: laudanum `clear`, spice `sequential_use_effects`, district overrides, heal/stress item effects, bleed/blight/buffs in the live save reading (until then cures, clears and buffs are excluded live), measured turn cost and target rule | `dd-sim/items.rs`, `content.rs`, `dd-brain` | M |
| 13 | **Stygian/Bloodmoon mode overlay** (load the mode `rules.json` and effect/monster overrides: crit, stress, extra monsters; week/death clocks) | Today only the HP multiplier is applied; crit and stress deltas are in the mode files | `dd-data/loader.rs`, `dd-sim/rules.rs` | M |
| 14 | **Town economy planner** (Abbey/Tavern/Sanitarium treatments, weekly slots, heirloom costs, upgrade value ordering, recruit choice by quirks/class, dismiss rules) | Wasting gold/heirlooms is how Stygian runs stall; save upgrades already decodable | new `dd-plan`; `dd-save/views/{upgrades,estate}.rs` | L |
| 15 | **Quirk system** (positive/negative caps 5/5, replacement, lock, Sanitarium removal/locking, post-raid quirk rolls, disease cures) | Roster quality over weeks; `quirks/` data (213) is read but only combat buffs applied | `dd-data/quirks.rs`, `dd-plan` | M |
| 16 | **Surprise, ambush, and stall penalty in combat** (start-of-fight surprise by light/scouting, stall penalty counter, `does_count_towards_stall_penalty`) | Changes who acts first and punishes pass/stall play; ledger X | `dd-sim/sim.rs`, `rules.rs` | M |
| 17 | **Boss-specific mechanics** (phase/summon/life-link/shuffle per boss, Darkest Dungeon final fights, Shambler/Collector wandering bosses) | Victory requires the Darkest Dungeon bosses; compile coverage of higher-level and final-dungeon tables is unmeasured | `dd-sim/content.rs`, scenario tests | L |
| 18 | **DLC combat mechanics** (Crimson Curse and blood, Flagellant, Shieldbreaker tokens/snakes, Farmstead waves and Thing from the Stars, bloodlight) | User goal is Stygian/Bloodmoon with all story DLCs (D-057); all X today | `dd-sim`, `dd-data/dlc/**` | XL |
| 19 | **Monster riposte, captures/control, stealth, shuffle, size-3 units, `?` targets** | These shapes are rejected by strict scenarios, which blocks many real fights (design 11.1 counts) | `dd-sim` | L |
| 20 | **Rule validation harness against the real game** (damage histogram, hit/effect-rate oracles, rounding, tie order, duration tick, prot cap) | Many core rules are [unverified] switches (ledger L-confidence rows); every other item above depends on them being right | `dd-train`/`dd-app` logs, user PC experiments in `docs/phase0-recon.md` | L |

### Suggested order of attack
1 (trinkets), 3 (hero level), 8, 7, 13, 16 are small or medium and improve the live advice immediately. 2, 4, 20 are the highest-leverage accuracy items for fights. 5, 6, 10, 11, 14, 15 form the out-of-combat planner and need a decision on whether it lives in `dd-sim` or a new `dd-plan` crate (needs a design note first; proposed in `docs/design/planner.md`, D-072: new `dd-plan` crate). 17 to 19 widen the real-content compile coverage.

## 5. Open questions and unverified items

- Light-band numbers, trap rules, per-boss mechanics, status-effect numbers, hero skill tables, per-dungeon monster lists: no wiki source read in this session (pages failed to fetch or were truncated). Rows are based on repo docs and are tagged accordingly.
- W-Heroes mentions "The Fire's Edge" with Duelist and Runaway classes. [unverified] by any second source and outside the user's DLC list; confirm before adding any work.
- W-Camp lists an "Exhausting" expedition length while W-Exped lists only short/medium/long [unverified which is current].
- Inventory size (16 slots), camp "about 4 class skills per class", and the Caretaker/Cartographer entries are from memory [unverified].
- Install-side check (user PC, read-only, `dd-data-check`): confirm that `trinkets/`, `curios/`, `campaign/` and `dungeons/` parse into typed tables before items 1, 5, 10 start.
