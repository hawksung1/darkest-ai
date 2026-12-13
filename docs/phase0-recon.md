# Phase 0 Recon Results

Labels: [Confirmed] read directly from a primary source (docs/README), [Partial] secondary source such as a community post, or a single person's report, [Speculation] insufficient evidence.
Web content is summarized and copyrighted text is not quoted. Written 2026-12-09. The game is not present in this cloud environment, so no actual game files were inspected.

## 1. Data file structure (heroes/monsters/skills)
- [Confirmed] Mods follow the install folder structure as-is (e.g. `heroes/<class>/<class>.info.darkest`). Global rules are in `shared/rules.json`. Source: official Steam modding guide (steamcommunity.com/sharedfiles/filedetails/?id=819597757, a 2017 post, marked as partly outdated).
- [Confirmed] `.info.darkest` holds stats, skills, and generation info for heroes/monsters, and `.art.darkest` links animations/effects. Monsters have `monster_brain` (AI id), initiative, battle modifiers, etc.
- [Confirmed] Combat skill fields: launch (ranks it can be used from), target (target ranks, with prefixes `@` allies, `~` all, `?` random), atk/crit, dmg (weapon damage %), move, heal, effect (up to 4 per level), per_battle_limit, etc. These are the ingredients of the legal-action filter.
- [Partial] Monster AI is defined by "desire" rules (conditions for skill selection/target selection). A community data-mining list (Steam guide id 1095670238) organized effect/buff/skill parameters, but some sections are incomplete and a notice says the guide was removed from Steam.
- [Unconfirmed] The exact file list of an actual install folder, the data location of the DLCs (Crimson Court, Shieldbreaker, Color of Madness), and the file formats the parser must handle (`.darkest` is presumed to be text key-value but this was not confirmed). -> Experiment E1.

## 2. Save format
- [Confirmed] Saves have a `.json` extension but are binary (DSON). Decoder: robojumper/DarkestDungeonSaveEditor (Java 8+, MIT license, decode/encode/names commands, restores hashes to strings using a names file). Rust implementation `ddsavelib` 0.1.1 (docs.rs): binary<->JSON conversion, `Unhasher`, `name_hash`. The license could not be confirmed on that page.
- [Confirmed] DSON spec (`docs/dson.md`): little-endian, 64-byte header (magic `01 B1 00 00`), object meta (meta1) and field meta (meta2) blocks, data block. String names are often stored hashed with `hash = hash*53 + byte` (32-bit). Field sizes are not stored and are inferred from offset gaps, and type inference relies on some hardcoded names. Some variables are still unidentified.
- [Confirmed] Interpretation: read-only decoding is sufficient. Re-encoding is only safe for JSON decoded without a names file (not applicable, since our project does not write).
- [Partial] Location (Windows/Steam): `Steam\userdata\<ID>\262060\remote\profile_N\` (N = slot). The folder contains `persist.game.json`, `persist.roster.json`, `persist.estate.json`, `persist.upgrades.json`, `persist.quest.json`, `persist.campaign_log.json`, `persist.town_event.json`, etc. The role of each file is mostly community speculation. There is a report that `persist.game.json` holds raid progress flags (in-raid, dungeon values) (soft-lock fix guide), and one user claims `persist.raid` holds a record of recent actions [Partial, single person's claim]. There are also reports about when the game creates the `backup` folder (on reload after exit).
- [Unconfirmed] When in-combat state (enemy placement, stress, turn order) is written to the save. The restore point when quitting/resuming mid-dungeon. -> Experiments E2~E4.

## 3. Realism of candidate state-reading approaches
| Approach | Assessment | Basis |
|---|---|---|
| A Save reading | Realistic for town/roster/upgrades/expedition prep [Confirmed: decoder exists]. Real-time use during combat is unconfirmed | DSON decoder exists, no information on update timing |
| B Screen capture + vision | The only universal path to all information the game renders. Depends on resolution/UI scale/language. LLM vision is slow and costly | [Speculation] no DD1 precedent found yet |
| C Memory/DLL | Real-time is possible but fragile against updates and stability, high risk | [Speculation]. DD1 mods are data-only, so there is no official code-injection path [Partial: the guide covers only data/assets] |
- Note [Confirmed]: the Orak benchmark (arXiv 2506.03610) uses DD1 for a "complete the first expedition" task and gives the state to the LLM as text. Reported scores range from 0 to 93 depending on the model. However, the state extraction method could not be confirmed from the paper summary. Verifying the actual implementation requires reading the Orak repository (not yet investigated, follow-up task R1).
- Tentative conclusion: A for town/persistent state + (depending on experiment results, for combat) B as a supplement. C is on hold.

## 4. Experiments to run on the user's PC (game required)
Common: first copy the whole save folder as a backup and work only on the copy. Do not modify the game/saves. See `.claude/skills/dd1-save-inspection` for detailed procedure.
- **E1 Data folder listing**: save the output of `dir /s /b *.darkest *.json` in the install folder as text and share it. Expected: heroes/monsters/campaign/shared structure and DLC locations.
- **E2 Decodability**: decode the `persist.*.json` files of a copied `profile_N` with DarkestDungeonSaveEditor/ddsavelib, applying a names file (generated from the install folder with `names`). Record: success or not, field list, unknown fields.
- **E3 In-dungeon update timing**: after entering a dungeon, record the file modification times/sizes in the folder before and after each of (a) right after entry (b) room move (c) combat start (d) one skill use (e) combat end (f) retreat, and diff the decoded changed files. Expected: which fields change during combat.
- **E4 Quit/resume**: record the restore point when the game is quit during combat (a normal quit rather than Alt+F4, and a forced quit, each) and then resumed.
- **E5 Screen capture feasibility**: share a few 1920x1080 screenshots (combat, dungeon map, town) in windowed/fullscreen mode. Check: consistency of HP bar/stress/skill button positions, differences per resolution, UI language (whether it is a Korean client).
- **E-ITEM Combat item turn cost (rule 8; read-only, spare slot `profile_1` only, never `profile_0`)**: the sim assumes an item use does **not** end the hero's turn (`SimRules::item_ends_turn = false`; stated by the user 2026-12-13, not measured, no written source found). Measure with dd-advisor's advice/agreement log running (read-only) while the user (or the authorized spare-slot play) uses one torch in a fight with a known torch level below 100 and then acts with the same hero. Record from the save before the use, after the use and after the hero's next action: `torchlight`, the torch stack `amount` and its key in `party.inventory.items`, `round`, `current_turn`, `before_turn_save`, the initiative list, and on the screen which hero's skill bar is active after the use. Questions: (1) does the same hero still act after the use (skill bar active, same `current_turn` step)? (2) is a second torch in the same turn possible? (3) is the torch usable at light 100? (4) does `torchlight` rise by 25 at once and does the band modifier apply to the very next attack? (5) does the stack key equal the grid slot that was clicked (slots 1-4 first; badges for 5-16 stay hidden until measured)? (6) what does the save look like between the use and the next action (does the advisor still find the same actor)? Result goes into `docs/design/dd-sim.md` section 11 (item row) and decides the default of `item_ends_turn`.
- **E6 Input feasibility (before Phase 2)**: manually check whether the game accepts OS click/key input in the background/with admin privileges.

## 5. Follow-up research tasks (no user PC needed)
- R1 Check how DD1 state extraction/action interface works in the Orak repository.
- R2 Check the `.darkest` format spec and monster brain documentation (external community docs).
- R3 Review the ddsavelib license and how to call it from Python (CLI call vs porting).
