# Save inspection (E2) and game info (E1 supplement)

Date: 2026-12-09. Language: English (project working language switched today).
Method: read-only access to one Steam save folder (`<Steam>\userdata\<ID>\262060\remote`, user-approved) and to the already-approved install folder. 15 files from `profile_0` plus `steam_init.json` were copied (staged) into a scratch area outside this repo and analysed with a throwaway Python script written in /tmp from the public format spec (robojumper `docs/dson.md`). No downloaded decoder was run. Nothing was written to or deleted from the user's PC. No user ID, PC name, estate name or hero names are recorded here.
Tags: [confirmed] seen directly in the data, [inferred] reasoned, [failed], [unknown].

## 1. Folder layout [confirmed]
`remote\` contains `steam_init.json`, `profile_0\` (the real campaign) and `profile_9\` (arena/multiplayer: banner, circus_estate, mp_progression, prize_booth, rankings; names only, not staged).
`profile_0\` has 15 `persist.*.json` + `novelty_tracker.json`, and a `backup\` subfolder holding an older copy of the same set (about 3.5 hours older; sizes smaller).
Present: campaign_log, campaign_mash, curio_tracker, estate, game, game_knowledge, journal, narration, progression, quest, roster, town, town_event, tutorial, upgrades.
**Absent: `persist.raid.json` and `persist.map.json`.** The save was last written while the player was in town (`inraid` = 0, `raiddungeon` = none, `raid_save` empty). Last modification time of the main files is 2021-11-10. This matches Orak, which reads exactly those two files only while in a dungeon (see `orak-dd1-state.md`). So dungeon and battle state files could not be examined here; that needs the user to play (E3/E4, see `save-experiment-guide.md`).

## 2. Format check against the public spec [confirmed]
- All 15 staged files parse with the documented layout: magic `01 B1 00 00`, 64-byte header, meta1 (objects), meta2 (fields), data block. Header fields at the documented offsets (note: numMeta2 is at byte 44).
- **Field names are stored in plain text inside the data block** (each field starts with its name + NUL; the meta2 hash is a redundant hash of that name). So the *names* of fields do not need "name file" restoration at all. The earlier assumption (R3) that we must generate a names list to recover field names was wrong for this build. The names list matters only for hashed *values* (see section 5).
- Header bytes 6-7 hold the game build that wrote the file: all 15 files say **build 25688** (the user's last session).
- Object nesting reconstructed from meta1 (parent/child counts) is consistent: every file parsed to a full tree; 0 unparsable fields with my heuristics.
- Type recovery is the weak point, as the spec warns (sizes are not stored). My heuristic (name-independent: 1 byte = bool, 4 = int/float, 8 = two ints, length-prefixed NUL string, count-prefixed int vector, string vector) gave plausible values everywhere I looked. Float vs int is ambiguous for 4-byte fields; the reference viewer hard-codes float field names, mine does not. Known float cases by cross-checking Orak's decoded sample: `current_hp`, `m_Stress` are floats holding absolute values (e.g. 33.0 HP).
- Nested files: `persist.roster.json` stores each hero as an embedded DSON file (field `raw_data` inside `hero_file_data`, 4-byte length + a complete `01 B1 00 00` file; embedded build field is 0). It decodes recursively [confirmed, 27 heroes].

## 3. What each file holds [confirmed unless marked]
| File | Contents seen | Use for advisor |
|---|---|---|
| persist.game | version, totalelapsed, **inraid**, **raiddungeon**, raid_save, estate name, game_mode, date_time, dd_options_altered, profile_options (difficulty toggles), dlc lists (arena_mp, musketeer, crimson_court, shieldbreaker, color_of_madness all present) | detect "in dungeon?"; DLC/mode flags; options that change rules (stall penalty, retreats can fail, corpses...) |
| persist.roster | 27 heroes (embedded). Per hero: `heroClass` (English id, e.g. vestal), name (player text), `current_hp`, `m_Stress`, resolveXp, weapon_rank, armour_rank, quirks (objects keyed by quirk id), `skills\selected_combat_skills` (skill id -> level), selected_camping_skills, trinkets, buff_group (buffs with stat_type, amount, duration), roster.status (0/1/3 seen), afflictions, steps_taken, enemies_killed. Also `last_party_guids`, nextGuid, dismissed_hero_count | hero roster, party selection, hero state out of combat |
| persist.town | hero copies with the same actor/quirk/skill structure per town slot (8 sets), buildings/activities | town activities, who is where |
| persist.estate | wallet (gold, heirlooms by type), trinkets, estate_items, endless_wave_highscore | resources |
| persist.upgrades | purchases tree (4208 fields; tree ids are hashed values) | which upgrades bought (skills unlocked, buildings) |
| persist.quest | 12 offered quests: id, type, dungeon, difficulty, length, goal_ids, completion_reward | quest choice before embark |
| persist.progression, campaign_log, game_knowledge, curio_tracker, town_event, campaign_mash, journal, tutorial, novelty_tracker | history/knowledge (game_knowledge has per-monster-skill names seen), tracker data | low priority; game_knowledge could tell which monster skills are known |
| steam_init.json | tiny DSON: transfer_complete, steam_cloud_enabled | none |
Not present and unconfirmed: any in-battle file. [unknown for this PC]

## 4. Where battle state would be [inferred from Orak, not verified here]
Orak's decoded samples show `persist.raid.json` with `inbattle`, `battle.round`, `battle.currentturn`, `battle.enemies` (per enemy: `monster_class`, battle_guid, full actor/buff_group), `battle.initiative` (heroes by roster_guid, monsters by battle_guid), `before_turn_save`, `in_area`, party `heroes` order, inventory, `camp`; and `persist.map.json` for the dungeon map. Hero state in combat comes from the same `persist.roster.json` actor blocks (`performing_turn`, buff_group). Whether the game rewrites these files at every turn on this PC/build is untested: E3/E4.

## 5. Name list for hashed values
- Hash function from the spec (`h = h*53 + byte`, 32-bit) reproduced and verified: `crypts` -> -630469331 equals the `dungeon_history` value in persist.game/town data [confirmed]; `base_root` matches the meta2 hash in `steam_init.json` [confirmed].
- Candidate vocabulary built from the install folder (all path components, file stems, and identifier tokens inside `.darkest`/`.json`, excluding localization): 28,827 strings. Against 2,147 large-integer values found in the saves, 821 resolved to a vocabulary word. Unresolved ones are mostly `tree_id` in persist.upgrades (835; probably ids built from tree names not in my token list, or from a different composition), `rtti` fields (type ids, likely not name hashes), and values that are really floats or counters. [partial; the resolution count is crude because I did not separate floats from hashes]
- Conclusion: a names list for hashed values *can* be generated from the install data; enough for dungeon ids and many ids, not complete. For the advisor, most semantic ids we need (hero class, quirk id, skill id, monster_class, buff id) are already plain strings.

## 6. Build number and language
- Install folder `svn_revision.txt` is 16 bytes of binary that looks like a digest rather than a number; it cannot be read as a build. [confirmed, meaning unknown] `manifest.json` lists the mod-manager components only ("source-build"), no game build.
- **Build from save headers: 25688** [confirmed]: the build that last wrote the saves (Nov 2021). Current Steam build id lives in `steamapps\appmanifest_262060.acf` (field `buildid`, a Steam number, not the same as 25688) which is outside the granted folders; not read. Whether the install was updated after 2021-11 is unknown.
- Game UI language: no option file inside the install or save folders. DD1 follows the Steam language setting for the game (stored in `appmanifest_262060.acf`, also unread), and some options live in the user's Documents folder (not granted). So current language setting is [unknown]. Indirect evidence [inferred]: estate and hero names in the saves are written in Korean, so the game was played in a Korean environment. `localization\` has koreana.loc2 plus 11 other languages.
- Language independence: save data uses English internal ids for everything the advisor needs (hero class, quirks, skills, buffs, monster class, dungeon and quest ids, `duration_type`, etc.). Only free-text fields (hero names, estate name, journal) are in the player's language. Install-side `.darkest`/`.json` data is also language-neutral. So **state read from saves/data files is language independent**; screen capture or OCR would not be. Display names for the UI come from `localization` string tables by id.

## 7. Failures and open items
- [failed/unavailable] Could not examine any dungeon/battle file (none exist in this save).
- [unknown] When the game writes `persist.raid.json`/`persist.roster.json` during battle; what restores on a forced quit.
- [unknown] Exact meaning of some ints (e.g. `mission_count` values look like hashes or packed counters; `roster.status` meanings 0/1/3).
- [unknown] Build id vs. current Steam build; UI language setting.
- Scratch copies live outside the repo (`/mnt/user-data/uploads/remote`, `/tmp/dsonscripts`) and were not committed.

## 8. Implication for the design
A read-only Python DSON reader is feasible (the format is small; names are in clear text); decoding does not need Java if we port the spec, but Orak proves the jar route works. Keep a parser contract: parse -> tree of dicts with raw 4-byte fields exposed as (int, float) until a schema says which, plus a schema table seeded from known field names. Next evidence needed: E3/E4.
