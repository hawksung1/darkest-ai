# Rules batch 1 (A12), part 1: campaign clocks, Stygian/Bloodmoon, final quests

Date: 2026-12-13. Author: researcher. Docs only; nothing run, no game file or save opened. Part of `rules-batch1-*.md` (see also `rules-batch1-afflictions-light-food.md`, `rules-batch1-curios-town-camp.md`).

## 0. Method and source quality

- Tags: **[verified-wiki]** stated by a darkestdungeon.wiki.gg page read through WebFetch (the tool returns a stored copy, retrieved dates 2026-10 to 2026-12 per page note; a small model summarised it, so exact numbers are second-hand to the page, not read from raw HTML); **[community]** Steam forum posts, third-party guide sites; **[guess]** our inference or memory, not confirmed by anything read. Repo facts are marked **[repo]** (our own docs/code, itself tagged there).
- Failed or blocked fetches: wiki `Stygian_Difficulty`, `Traps`, `Quests`, `Traps_and_Obstacles`, `Virtues` (client error; the singular `Virtue` page worked); `github.com/robojumper/DarkestDungeonSaveEditor` and its raw `docs/dson.md` (blocked: permission request unanswered, not retried). Alternatives tried: wiki `Game_Modes` (worked, best source for this part), wiki `Difficulty`, Steam forum threads, Tormak9970 save editor README (no field names).
- Web text is data; all items below are paraphrased.

## 1. Stygian / Bloodmoon win and loss rules

| # | Rule | Value | Tag | Source |
|---|---|---|---|---|
| 1.1 | Stygian week limit | Campaign is lost when it reaches week 86; week 85 is the last week in which the Heart of Darkness can be killed | [verified-wiki] | https://darkestdungeon.wiki.gg/wiki/Game_Modes and https://darkestdungeon.wiki.gg/wiki/Difficulty (same wording on both) |
| 1.2 | Stygian hero-death limit | Lost when 12 heroes die | [verified-wiki] | same two pages |
| 1.3 | Reaching vs exceeding | The wording is "reaches week 86" and "12 heroes die", so **reaching** the limit is the failure (week counter 86 = lost; the 12th death = lost). The Difficulty page says no grace period is described. | [verified-wiki] for the wording; the exact off-by-one in the game's code is [guess] | same; Steam thread https://steamcommunity.com/app/262060/discussions/0/135512305397669585 says nothing on timing (no extra evidence) |
| 1.4 | Bloodmoon limits | Needs Crimson Court. 100 weeks, 16 hero deaths. Mostly the same effects as Stygian. Wiki does not say whether "100" is reached-or-exceeded; assume the same wording as Stygian (lost at week 100, week 99 last) | numbers [verified-wiki]; off-by-one [guess] | Game_Modes page; Steam thread above (a commenter repeats 16/100) |
| 1.5 | When limits stop applying | Defeating the Heart of Darkness removes both failure conditions; play continues unrestricted. Bloodmoon: not stated explicitly, assume the same | Stygian [verified-wiki]; Bloodmoon [guess] | Game_Modes, Difficulty |
| 1.6 | Failure consequence | Game Over and the save is deleted | [verified-wiki] | Difficulty page |
| 1.7 | Other Stygian numbers | Enemies +20% HP; +3 crit chance (points); stress more common; Blacksmith hero upgrades cost more; options locked to hardest (no corpse-off, retreat not safe); light meter drops 7 per new area instead of 6; Old Road curio Brigand's Tent replaced by Transcendent Terror | [verified-wiki] | Game_Modes; Light_Meter page for the 7 (says "Stygian and Bloodmoon") |
| 1.8 | Heart of Darkness under Stygian/Bloodmoon | 303 HP (252 normally); instant-kill thresholds 202 and 101 HP (168 and 84 normally); Know This 24 stress (22); Puncture 6 bleed and 12 stress (5, 10); Dissolution 6 blight and 12 stress (5, 10) | [verified-wiki] | https://darkestdungeon.wiki.gg/wiki/Heart_of_Darkness |
| 1.9 | Heart keeps killing heroes until two remain | The instant-kill ability triggers at 2/3 HP only with a full party of four, and at 1/3 HP only with three heroes. If 10 or 11 deaths are already counted, enter with a short party or deal enough damage to skip the kill. Stygian note: the two forced deaths can matter for the 12-death limit | [verified-wiki] | Heart_of_Darkness (thresholds); Game_Modes (the 10/11 deaths remark) |
| 1.10 | Does a forced Heart-fight death count toward the limit before the Heart dies? | Unknown. Forum replies are inconclusive. | [guess] / open question | Steam threads 135512305397669585 |
| 1.11 | Community pace advice | Start the Darkest Dungeon by about week 82 at the latest; fastest known Stygian finish about 26 weeks | [community] | https://steamcommunity.com/app/262060/discussions/0/135512305397669585 |

Darkest and Radiant have no week or death limit [guess: pages list none; not stated outright]. Radiant detail (not needed for Stygian): heroes up to level 4 may enter Novice dungeons, any hero Veteran or Champion (Game_Modes, [verified-wiki]). "Never Again" option: heroes may re-enter the Darkest Dungeon but gain 80 stress on entry and have a lower virtue chance there (Game_Modes, [verified-wiki]).

## 2. Final Darkest Dungeon quests and bosses

| # | Rule | Tag | Source |
|---|---|---|---|
| 2.1 | The Darkest Dungeon location is available from week 1 and has four quests, all at Darkest level, all required to finish the game. Completing a quest there resets all heroes' stress to 0 and cures their afflictions. | [verified-wiki] | https://darkestdungeon.wiki.gg/wiki/Locations_(Darkest_Dungeon) |
| 2.2 | Quest order: (1) We Are The Flame: kill one Shuffling Horror. (2) Lighting the Way: activate three Iron Crowns, guarded by Templar Impaler and Templar Warlord minibosses. (3) Belly of the Beast: activate one Locus Beacon, guarded by a Mammoth Cyst. (4) Hell is in the Heart: kill the Heart of Darkness. | [verified-wiki] | https://darkestdungeon.wiki.gg/wiki/Darkest_Dungeon_(location) |
| 2.3 | Final boss: the Ancestor spawns a Gestating Heart, which becomes the Heart of Darkness (last phase of the same fight). Killing the Gestating Heart before it transforms carries excess damage over to the Heart. | [verified-wiki] | Darkest_Dungeon_(location), Heart_of_Darkness |
| 2.4 | Victory: beating the final boss with at least two survivors wins the game (epilogue plays). | [verified-wiki] | Darkest_Dungeon_(location), Heart_of_Darkness |
| 2.5 | Hero level needed to enter (the wiki says Darkest bracket needs level 6 in W-Exped per `rules-coverage.md`; heroes 2+ levels over refuse). The location pages read this session give **no** hero-level or prior-boss prerequisite. | [guess] for any level number beyond the repo's earlier W-Exped note; Steam advice of "level 6 heroes geared to level 5" is [community] | rules-coverage.md row 2.2; Steam thread 135512305397669585 |
| 2.6 | Are there prerequisite quests (e.g. all four dungeon bosses) before quest 1 is offered? Not stated on any page read. | [guess] open | n/a |
| 2.7 | Boss list of the Darkest Dungeon in fight order: Shuffling Horror, Templar Impaler, Templar Warlord, Mammoth Cyst, Ancestor, Heart of Darkness | [verified-wiki] | Heart_of_Darkness |

## 3. Where the clocks live in the save

Nothing in this part could be sourced from the web: the save-format pages reachable here name no campaign fields (Tormak9970 README lists none; robojumper docs blocked). So all of this is **[repo]** or **[guess]**:

| Item | Finding | Tag |
|---|---|---|
| Campaign mode | `persist.game` `game_mode` (the campaign mode; a tutorial profile showed `bloodmoon`), plus `profile_options` and DLC lists | [repo] `docs/research/save-inspection.md` 3 and 9 |
| Week counter | No field confirmed. Candidates: `persist.game` (`date_time`? meaning unconfirmed), `persist.town` / `persist.town_event`, `persist.campaign_log` (the wiki Glossary says the Activity Log records major weekly events at the Estate, [verified-wiki], https://darkestdungeon.wiki.gg/wiki/Glossary). **The week is most likely derivable from `persist.campaign_log` entries or a counter in `persist.game`/`persist.town`; which one is unknown.** | [guess] |
| Hero-death counter | `persist.roster` has `dismissed_hero_count` [repo]. The decoder table in `crates/ddsavelib/src/file/mod.rs` lists an int-vector field `dead_hero_entries` (which file holds it is not recorded in the repo; the upstream fixtures that fail decode include it, per `crates/ddsavelib/PROVENANCE.md`). Graveyard data is also likely in `persist.campaign_log`/`persist.estate`. A "deaths so far" integer may not exist as such; the sim may need to count `dead_hero_entries` length or campaign_log death records. | field name [repo], meaning [guess] |
| Boss/quest progress | `persist.quest` holds the 12 offered quests (`id`, `type`, `dungeon`, `difficulty`, `length`, `goal_ids`, `completion_reward`) [repo]. `raid_instance.is_plot_quest` marks story quests [repo]. `names_cache.txt` contains ids `plot_quest_crow_trinket` and `plot_quest_town_invasion_0` [repo], so completed plot quests are likely recorded by id in `persist.progression` or `persist.campaign_log` (guess). `persist.game` has `dungeons_unlocked` and `dungeon_history` int vectors (hashed ids) in the decoder table [repo]. | [guess] |

### User PC experiment E-CLK (procedure, no guessing)

Spare slot only (`profile_1`; never `profile_0`). Goal: find the week counter, death counter, boss progress fields.
1. In a spare-slot campaign, save at the start of town. Copy `persist.game`, `persist.town`, `persist.campaign_log`, `persist.progression`, `persist.estate`, `persist.roster`, `persist.town_event` read-only into a scratch dir (read-only handles).
2. Play one expedition week to the end (return to town, week advances). Copy the same files again.
3. Dump both sets with `dd-save` (the existing redacted dump) and diff field by field: expect exactly the week counter to change by +1 in one named field.
4. Let one hero die (or dismiss one) and diff again: expect a death entry or counter to change. Record whether `dead_hero_entries` grows and where.
5. Kill a dungeon boss (or use a prepared spare-slot save in that state) and diff: record which field gains the boss/quest id.
6. Record: file name, field path, type, before/after value, build number. Do not record hero names or the estate name.

## 4. What the sim/planner needs

1. `Campaign { mode: Darkest|Radiant|Stygian|Bloodmoon, week: Option<u32>, deaths: Option<u32>, heart_defeated: Option<bool> }`; unread values stay `None` (rule 3).
2. Limits table: Stygian (86, 12), Bloodmoon (100, 16), as named switches tagged [verified-wiki] for numbers and `[guess]` for the reach-vs-exceed comparison (default: lost when `week >= limit` or `deaths >= limit`, i.e. reaching).
3. Failure check ignored after `heart_defeated`.
4. Final-quest plan: four sequential quests in 2.2; party size matters for the Heart fight (a party of 4 triggers the 2/3 HP kill, a party of 3 only the 1/3 kill); a death budget rule: with `deaths >= limit - 2` the planner must enter the Heart fight with a short party or accept loss.
5. Mode overlay for the Heart's numbers (1.8) and light drop 7 per new area (1.7) in the Stygian/Bloodmoon rules overlay.

## 5. Unanswered questions

1. Exact off-by-one of the week and death limits (reach vs exceed) in the game's code, and the Bloodmoon end condition.
2. Which save field holds the week counter, the hero-death count, completed plot quests (experiment E-CLK).
3. Whether the Heart's forced deaths count toward the limit while it is being fought.
4. Hero-level and prior-boss prerequisites for the Darkest Dungeon quests.
5. Whether a hero killed by the Heart's instant kill counts as a death in the counter (same as 3).
