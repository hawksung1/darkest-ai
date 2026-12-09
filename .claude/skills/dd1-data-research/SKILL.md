---
name: dd1-data-research
description: Procedure for researching DD1 data files (heroes/monsters/skills), save formats, and modding information on the web and documenting them with source grades. Use when starting DD1 data research.
---
1. Source priority: official Steam modding guide (id 819597757) > robojumper/DarkestDungeonSaveEditor's docs/dson.md > ddsavelib (docs.rs) > Steam community posts/Nexus docs (low trust).
2. For each fact, write the source URL and level: [confirmed] read directly from a primary source / [partial] secondary source / [guess].
3. Data file keywords: `*.info.darkest` (hero/monster stats, skill combat_skill), `*.art.darkest`, `*.effects.darkest`, `*.buffs.json`, `shared/rules.json`, `campaign/`, `localization/`.
4. Skill fields (summary): launch (usable ranks), target (target ranks, @/~/? prefixes), atk/crit, dmg (weapon damage %), move, heal, effect. The legal-action filter uses these values.
5. The install folder is not available in this cloud. Confirming the actual file structure is separated out as a "user PC experiment".
6. Append results to the instructed path (default `docs/phase0-recon.md`). Do not quote web text; summarize it.
