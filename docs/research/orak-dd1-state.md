# Orak: Darkest Dungeon state extraction (read from source, not run)

Date: 2026-12-09. Source: https://github.com/krafton-ai/Orak (MIT, address taken from arXiv 2506.03610), shallow clone at commit c14e5a01f998c222c76e09da2564aa8b72ebc75e, kept under /tmp outside this repo. Code was only read, never executed. Summaries are paraphrases.

## 1. How state is obtained [confirmed from code]
- **Save-file reading, not memory or OCR.** `SaveFileReader.decrypt_save_info(file)` runs `java -jar DDSaveEditor.jar decode -o <out> <save file>` as a subprocess (the robojumper editor v0.0.70, the jar is bundled in the repo, 7.4 MB). The decoded JSON is then loaded with a retry loop.
- Files used: `persist.game.json` (key `inraid`), `persist.raid.json` (the dungeon/battle state), `persist.map.json` (dungeon rooms/hallway tiles), `persist.roster.json` (hero details). Sample decoded files from a tutorial dungeon are in `src/mcp_game_servers/darkest_dungeon/game/utils/game_states/`.
- Hero skill data comes from the install folder: `SkillInfo.py` parses `heroes/<class>/<class>.info.darkest` (launch/target ranks, atk, dmg, crit, move, heal, effects, per_battle_limit); hero max HP is a hard-coded per-class table indexed by armour rank; resolve level from resolveXp thresholds; quirks and diseases formatted by name and rating.
- Input is **simulated gamepad** via the x360ce Xbox-controller emulator plus a config file (`x360ce.xml`), with fixed sleeps (0.7 s before reading the save, 2-3 s after an action) because the save lags the screen. Window must be windowed with a screenshot region assumed for looting. An optional `text_image` mode adds a window screenshot (bitblt). Windows only.
- Setup requires: tutorials off in game options, Java installed, `steam_user_id` and `profile_number` in config.

## 2. Fields that matter [confirmed from the sample and code]
- `persist.game`: `inraid` (bool) decides town vs dungeon.
- `persist.raid`: `inbattle`; `battle.round`; `battle.currentturn` (Orak says not always reliable and keeps its own turn tracking); `battle.initiative.heroes[roster_guid, initiative, is_bonus]` and `.monsters[battle_guid, ...]`; `battle.enemies[i].data` with `monster_class`, `battle_guid`, actor (`current_hp`, `stunned`, `performing_turn`, `buff_group` entries with `id`, `stat_type`, `amount`, `duration`, `duration_type`, `source_guid`), `party.heroes` (order = ranks), `party.inventory.items`, `in_area`, `in_doorway`, `areatile`, `loot.queue_items`, `last_room_id`, `torchlight`, `camp`, `raid_instance` (quest id, dungeon, length, goal progress: `town_progression_battle.current_battle_count`), `battle.party_surprised/monsters_surprised`, `retreatattempts`, `round_stall_count`, `before_turn_save`.
- `persist.roster` hero actor: `current_hp`, `m_Stress`, `stunned`, `performing_turn`, `buff_group`, `resolveXp`, `weapon_rank`, `armour_rank`, quirks, `skills.selected_combat_skills`, camping skills, trinkets.
- Derived by Orak: rank per hero from party order, "already moved" from `performing_turn` vs round plus stun-recovery buff count, enemy rank from formation order, threat/tags (tank, one-hit-kill, low HP, dying) computed in Battle.py (130 KB), bleed/blight amounts from buff ids.

## 3. What the LLM prompt sees [confirmed]
Zero-shot text prompt: acting hero (name, class, rank, HP/max, stress, stunned, already moved, bleed/blight, weapon/armour rank, resolve, buffs, quirks, diseases, trinkets, camping skills, speed) plus its skills each with level, type, accuracy, damage, crit, heal, move, per-battle limit, effects and an AVAILABLE/UNAVAILABLE flag computed from launch rank and target ranks; party list (name, class, rank, HP, stress, stunned/moved); enemy formation (name, battle id, rank, HP, stunned, moved, bleed/blight, stun resist, threat, tags). Action grammar is a few text lines: "attack target X using skill slot Y", "heal target X using skill slot Y", "swap rank R hero forward/backward by D", "swap rank R hero skip". Prompt rules stress that skill target ranks must be respected. The prompt text does not use enemy AI data and has no reflection by default. Score (evaluate): 0.4 x combats cleared up to a cap (4 or 2 depending on task), then plus 0.3 x survivors/4 plus 0.3 x (1 - total stress/800), dead heroes count as 200 stress.

## 4. Lessons for DD-Advisor
1. Confirms the plan: save decode gives complete combat state **if** the game writes `persist.raid.json` during battle. Orak depends on that; it waits 0.7 s and rereads, and states the save can be stale/unreliable for turn order. We should log save mtimes (E3) and compare against what is on screen.
2. Their legal-move logic is the same data we planned to parse (`launch`/`target` from `.info.darkest`). Our parser can be checked against theirs on the same inputs, but licence-wise only ideas, not copied code, unless MIT notice is kept.
3. Their approach is language independent (English ids), apart from the free-text hero names.
4. Weak spots to do better: they do not model monster AI desires (`raid/ai/*.monster_brains.json`), hit/crit math (`shared/rules.json`), or stress, and use zero-shot prompts.
5. Limits: Windows only, Java dependency or a port, gamepad emulator input (we may choose our own input in Phase 2), fixed sleeps.
6. Their hard-coded `maxHp` table matches classes of the base game only; DLC classes need data from install files.
