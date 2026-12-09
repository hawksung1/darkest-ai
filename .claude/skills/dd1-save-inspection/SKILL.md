---
name: dd1-save-inspection
description: Procedure for decoding DD1 saves (profile_N, persist.*.json) from copies and recording when each action updates them. Use for the experiments (E2-E4) that the user performs directly on their PC where the game is installed.
---
Safety principle: only copy the original folder; never modify or delete it (CLAUDE.md rule 1). Do decoding and analysis only on copies. The decoder is a downloaded external tool, so the user runs it directly on their own PC, and the agent does not run it without the user's permission (rule 5).

Location (Windows/Steam, community reports): `...\Steam\userdata\<ID>\262060\remote\profile_N\` (N = slot). Watch out for Steam Cloud sync.

Procedure:
1. With the game closed, copy the whole `profile_N` folder as a backup.
2. Decode the copy to JSON with a decoder (the DarkestDungeonSaveEditor Java tool or ddsavelib). Using a names file (generated from the install/mod folders with the `names` command) makes hashes appear as strings. Do not re-encode the decoded result and write it to the game.
3. Record update timing: before and after one action (room move, combat start, one skill use, retreat), record the file modification times and sizes in the folder, then decode only the changed files and diff them.
4. Record table: time / in-game action / changed files / changed fields.
