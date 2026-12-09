# Installed Game Folder Survey (read-only)

Survey date 2026-12-09. Target: the user's PC `F:\steam\steamapps\common\DarkestDungeon` (Windows x64, device name <PC>).
Method: access to this one folder only was approved via device_request_folder_access, then it was only read with device_bash (ls/find/grep/head). Nothing was written or deleted on the user's PC. Files were not staged; only the needed parts were read as text. The save folder was not requested.
Labels: [Seen directly] confirmed directly in the files this time, [Speculation] insufficient evidence.

## 1. Top-level structure [Seen directly]
- 12,489 files in total. By extension: png 6402, skel 1863, atlas 1863, **darkest 1178**, json 326, loc2 306, tga 142, bank 64, hlsl 41, xbc 36, wbc 34, fnt 30, dll 29, xml 26, times 25, glsl 19, csv 16, txt 15, exe 13, loc 12, etc.
- Folders: `heroes` (15 classes), `monsters` (101 folders, 254 info.darkest files), `campaign` (estate, heirloom_exchange, progression, provision, quest, roster, town, town_events), `raid` (`raid/ai/base.monster_brains.json`, etc.), `shared` (rules.json, buffs, quirk, trait, etc.), `effects` (base.effects.darkest, mode.effects.darkest), `inventory`, `dungeons`, `curios`, `trinkets`, `loot`, `upgrades`, `localization`, `scripts`, `dlc`, `mods`, `addons`, `tools`, `_windows`, `_windowsnosteam`, etc.
- Top-level files: `steam_appid.txt` (262060), `manifest.json`, `pin` (content `#root folder#`), `svn_revision.txt`, `DD1 Mod Manager.exe`, `DD1 Mod Manager Desktop.exe`.

## 2. Version information
- `svn_revision.txt` is a 16-byte binary value, so the text revision number could not be read. [Seen directly: binary, meaning unconfirmed]
- The game build number cannot be determined from this folder alone. If needed, Steam app info or the in-game version label is required.
- `shared/compromised.json` looks like a map of intermediate build artifact filenames -> hashes (presumed for integrity/tamper checks). [Speculation] The game may react if data files are modified, so we only read.

## 3. DLC/mod traces
- 5 entries under `dlc/` [Seen directly]: `1117860_arena_mp` (Arena), `445700_musketeer` (Musketeer), `580100_crimson_court`, `702540_shieldbreaker`, `735730_color_of_madness`. So this PC has the data of all 5 DLCs (whether they are owned/enabled is a separate matter, unconfirmed).
- Crimson Court has dungeons/inventory/raid/ai (`crimson_court.monster_brains.json`) under `dlc/580100_crimson_court/features/crimson_court/`. No hero folder was seen inside this DLC (the location of the Flagellant, etc., is unconfirmed).
- Hero info.darkest files total 146 across base game + DLC (includes duplicates from Arena copies); for monster DLCs, examples such as shieldbreaker (2 snake types) were confirmed. The 15 base-game heroes: abomination, antiquarian, arbalest, bounty_hunter, crusader, grave_robber, hellion, highwayman, houndmaster, jester, leper, man_at_arms, occultist, plague_doctor, vestal. DLC heroes: musketeer, shieldbreaker. The Arena folder also has flagellant, corpse folders, etc.
- **Mod manager installed** [Seen directly]: `DD1 Mod Manager(.exe)`, `tools/mod_manager/addons/{archive_extractor,dson_converter,steam_cloud_register,steam_workshop}`, `addons/conflict_analyzer`. `manifest.json` lists components such as `dson_converter_gdextension.dll` (includes a DSON converter; source/license unconfirmed).
- `mods/` contains only `preview_icon.png` -> no installed mods appear to exist. However, whether base game files were changed by mods cannot be known without a baseline for comparison. [Unconfirmed]

## 4. Data file formats (ingredients for the legal-action filter)
### 4.1 Heroes `heroes/<class>/<class>.info.darkest` [Seen directly: all of crusader]
CRLF text, one record per line, format `record_name: .key value .key value ...`. 56 lines.
- `resistances`, `crit`, `weapon` (5 levels, .atk .dmg lo hi .crit .spd), `armour` (5 levels, .def .prot .hp .spd).
- `combat_skill`: `.id .level(0~4) .type(melee/ranged) .atk .dmg .crit .launch .target .is_crit_valid .effect "name..." .per_battle_limit .move a b .heal lo hi .is_stall_invalidating .generation_guaranteed`
- `combat_move_skill`: `.id "move" .type "move" .move 1 1 .launch 4321`
- `launch`: a list of digits for the **user's own ranks** it can be cast from (e.g. `21` = ranks 2,1; `4321` = all). `target`: a list of digits for target ranks. Prefix `@` = ally target, `~` = all targets (area of effect). An empty target means self (e.g. bulwark_of_faith). The rank digit direction (1 = front) matches the names/skill examples but was not confirmed in a defining document. [Speculation, weak]
- `tag`, `deaths_door`, `controlled`, `skill_selection` (.number_of_selected_combat_skills_max 4), `generation` (number of quirk/camping skills), etc.
- There are 5 rows per skill level -> the row matching the current skill level must be chosen.
- Camping skills were not found in lines 55~56 of this file (no `camping_skill` line). Camping definitions may be in another file. [Unconfirmed]
### 4.2 Monsters `monsters/<id>/<id>_A/<id>_A.info.darkest` [Seen directly: skeleton_common_A]
- `display .size`, `enemy_type .id`, `stats .hp .def .prot .spd .stun_resist ...`, `skill: .id .type .atk .dmg lo hi .crit .launch .target [.move] [.is_crit_valid]`, `monster_brain: .id <brain>`, `loot`, `initiative`, `death_class`, `life_link`, `battle_modifier`, `wave_spawning`. Monster variants are in _A/_B/_C folders.
### 4.3 Monster AI `raid/ai/base.monster_brains.json` [Seen directly]
- Real JSON. 165 brain ids (count of `"id":` in the file). Each brain: `skill_cooldowns`, `skill_selection_desires`, `target_selection_desires`. Desire types seen and counts: specific_skill 331, random_target 183, marked_target 91, performing_turn_skill 53, resistance_target 51, stun_skill 29, stunned_target 28, stress_target 24, ally_alive_skill 17, health_target 16, ally_class_target 13, heal_skill 10, guaranteed 10, random_skill 7, ally_dead_skill 7, ally_actor_class_count 7, effect_key_status_skill 6, rank_target 4, preferred_skill 4, last_skill 3. Usable for an enemy action predictor.
- Each DLC has its own brains file (arena, crimson_court, shieldbreaker, 2 for color_of_madness).
### 4.4 Effects `effects/base.effects.darkest` [Seen directly]
Format `effect: .name "..." .target "target|performer" .chance .on_hit .on_miss .duration .combat_stat_buff .pull .riposte ...`. A skill's `.effect "name"` refers to this name. Buffs are in `shared/buffs/base.buffs.json`.
### 4.5 Global rules `shared/rules.json` [Seen directly: first part]
Pure JSON (17KB). Hit-chance bounds (cutoffAlwaysHit 0.95, etc.), crit multiplier table, crit stress values, retreat chance (`combat_retreat_chance` 0.70, +0.05 per attempt, retreat stress 20), `passed_turn_stress_dmg`, etc. Constants for use in simulation/evaluation.
### 4.6 Campaign JSON [Seen directly: file list only]
`campaign/estate`, `quest/*.json` (quest generation/types), `roster/*.json`, `town_events/*.json`, `progression.json`, `provision.json`. Content was not analyzed this time.

## 5. Korean localization [Seen directly]
- `localization/koreana.loc2` (about 1MB, binary) and per-language `.loc2` files (english, french, german, italian, japanese, polish, russian, schinese, spanish, brazilian, czech). The same folder has the original `*.string_table.xml` files (heroes, curios, journal, names, dialogue, etc.).
- In the XML, CDATA strings sit in per-language `<language id="koreana">` blocks under `<entry id="...">` (e.g. `hero_class_name_crusader` -> the Korean class name; skill names use the key `combat_skill_name_<class>_<skill>`). Korean display names can be mapped via English string ids. It was not confirmed whether the koreana block is complete for every key in this XML.
- Per-DLC localization is also in `dlc/*/localization`. Whether the game UI language is Korean cannot be known from this folder alone (the setting is in the save/settings files, unconfirmed). Fonts such as a Chinese font appear in the font folder.

## 6. Implications for design
- Legal-action filter: hero `launch` (own rank) + `target` (target rank, @/~ rules) + `per_battle_limit`/skill selection (4)/skill-level row selection + move skill `.move`. Parsing these files enables a static filter. Dynamic conditions such as stun, marks, and stunned enemies need save/screen state.
- A parser for two kinds of input, `.darkest` (one-line records, dot-prefixed keys, quoted strings, % values, digit lists) and JSON, appears sufficient. Definitions of this size are easy to read in pure Python.
- The fact that the install folder contains a mod manager with a DSON converter is a candidate path for save decoding, but license/reusability is unconfirmed (see R3).

## 7. Next requests (not done this time)
- Save folder: `<Steam>\userdata\<ID>\262060\remote\` (it may be on the drive where Steam is installed rather than F:; the user needs to confirm). Reason: E2~E4 (decoding, in-dungeon update timing). Work on a copy and access read-only.
- Check the game build number (Steam library properties or the label on the game's main screen).
- Check whether the game UI language setting is Korean.
