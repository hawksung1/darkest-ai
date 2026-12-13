# Start-up slot binding (design, proposed)

Date: 2026-12-13. Status: **proposed, not implemented.** Needs user approval of decision D-069 (`docs/decision-log.md`) before any code. Docs only: no code, rule or setting changes in this PR.
Tags: **[design]** our choice; **[unverified]** needs the game or the user's PC; **[proposed]** needs user approval.
Inputs: `CLAUDE.md` rule 1 (read-only principle), D-052, D-058, D-061, D-064..D-067, `crates/dd-app/src/slot_quiet.rs`, `crates/dd-app/src/main.rs` (first-click gate, `first_party_matches`), `crates/dd-app/src/live.rs` (`screen_vs_save`).

## 1. Goal
Product start-up with no user move: the user starts the game, switches the advisor mode on, and it runs. The advisor must work out for itself which profile slot (`profile_0`, `profile_1`, ...) the game is playing right now, instead of the user passing `--save-dir`. For auto-play the user gives one confirmation (F10) that names the bound campaign. Advice mode needs no confirmation.

Non-goals: choosing slots for the user; reading or writing the game's memory; changing any gate of D-061..D-067 (this design adds a layer in front of them and relaxes none).

## 2. Why a decision is needed
Rule 1 and D-052 allow reading live save contents only in a spare slot (today `profile_1`); other slots may be listed by entry names and modification times only (`slot_quiet`, D-064), and `profile_0` is never opened. Matching the screen against ALL slots means reading the contents of slots other than `profile_1`, which is a widening of what rule 1 allows. Per rule 9 it needs a dated user approval; D-069 is proposed with approver = user. Nothing here is in force until that row is `accepted`. The D-064..D-067 first-click relaxations are untouched and still expire 2026-12-26.

## 3. Threat model
| # | Threat | Consequence | Control |
|---|---|---|---|
| T1 | Wrong slot bound: advice or auto-play is based on a different slot's save | Wrong advice; auto-play clicks on a state the advisor does not understand | Unique match required (4.3); re-checked every heartbeat; any change drops the binding and disarms auto-play |
| T2 | Real campaign damaged: auto-play clicks while the user's real campaign (normally `profile_0`) is on screen | Irreversible loss (Stygian deletes the save on failure, D-057) | `profile_0` disabled by default and not read at all; a possibly active slot we may not read blocks binding (4.4); auto-play only on an enabled slot; user's F10 names the campaign |
| T3 | Stale save matches: an old save of a spare slot looks like the screen | Binding to a slot the game is not playing | Match needs a running battle in the save, a raid file no older than the D-065 limit, and for auto-play the existing screen-vs-save streak; stale-but-identical slots are caught by the uniqueness rule |
| T4 | Two slots match (same party, same HP, e.g. a copied slot) | Cannot tell which is played | Fail closed: no binding, HUD says "ambiguous", no auto-play |
| T5 | Slot contents read for matching leak (logs, HUD, screenshots, uploads) | Privacy; rule 1 spirit | In-memory fingerprints only (4.2); non-bound slots never logged by content; logs stay local (rule 1) |
| T6 | An agent flips the setting that enables `profile_0` or confirms F10 | Rule 9 / rule 6 breach | `profile_0` can only be enabled in the settings file written by the user's F11 settings screen; no CLI flag for it; confirmation only by hardware keypress (D-058 `GestureFilter`); agents never edit settings |
| T7 | Screen ahead of save (the game has not written the last action yet) | False "no match" or a brief false mismatch | Fail closed on mismatch; retry on the next save write; tolerance as D-065 |
| T8 | Unknown screen (town, map, loading, menu) read as a battle | Binding or clicks on the wrong screen | Binding only while the screen reader reports the battle context with the required evidence; any other screen: unbound, no input |
| T9 | Several Steam accounts (several save roots) | Same slot name in two roots | All roots Steam detection reports are candidates; the slot id is (root, profile); a match in two roots is T4 |

## 4. Design

### 4.1 State machine [design]
`Unbound -> Candidate(slot) -> Bound(slot, campaign) -> Armed(slot, campaign)`.
- `Unbound`: nothing is trusted, the HUD shows why ("not a battle screen", "no slot matches", "ambiguous: 2 slots match", "matched slot is not enabled", "a slot that may be active is not enabled").
- `Candidate`: exactly one enabled slot matches on the current screen reading. Needs the same unique answer in N consecutive new screen readings (start with 5, as D-065; [unverified] best N from live data).
- `Bound`: advice is shown for that slot; HUD shows the campaign name; auto-play is not allowed yet.
- `Armed`: the user pressed F10 (4.5). Allowed only from `Bound`.
Any of these drops to `Unbound` and disarms: screen not a battle or unknown, the match is no longer unique or no longer matches, the bound slot becomes disabled, another slot's entries change (4.4), the game process or window changes, the advisor restarts, STOP file, emergency stop. Binding is never remembered across runs.

### 4.2 What is read [proposed, needs D-069]
For each candidate slot folder, read-only handles held briefly with the existing sharing-error retry (rule 1), only these files, parsed in memory into a **fingerprint** and then dropped:
- `persist.roster.json` / `persist.raid.json` (existing `dd_save` readers): number of heroes in the raid party, each hero's class, current and max HP, whether a battle is running, which hero acts (as the save's battle record names it);
- the campaign name: the field that the game's profile screen shows (estate / hamlet name) [unverified: which file and field; `persist.estate.json` or `persist.game.json` are candidates]. If it cannot be read, the label is "slot N" plus the folder's modification time, never a guess (rule 3);
- file modification times (raid file age).
Never read: any other file, `profile_0` unless enabled (4.4), and never copied, written, renamed or deleted (rule 1 unchanged). Raw bytes and parsed documents are dropped after the fingerprint is built; fingerprints live in memory only, are not written to `advice.jsonl`, heartbeats or frames for any slot except the bound one (which carries slot index and campaign name, local only). The listing of slot folders stays in one module (CI guard, 6) and the existing `slot_quiet` listing rules for names/times remain.

### 4.3 Matching and uniqueness [design]
Screen evidence (from `dd_app::screen`): hero count, hero classes where the portrait reader can name them, each hero's HP bar, the acting hero. A slot matches only if ALL hold: the save says a battle is running; hero count equals the screen's; every hero's HP is within 0.05 of the screen's (D-065 tolerance), classes equal as a multiset where the screen reader gave them; the acting hero on screen equals the one the save's battle record names. Minimum evidence for any binding: hero count, HP of every hero and the acting hero are all present (rule 3: missing evidence is "no match", never a default). Class evidence is required wherever the screen reader provides it [unverified: how many classes the reader can name today; if none, the HP vector plus acting hero must still discriminate, otherwise T4 will fire often and the feature will mostly refuse, which is acceptable]. Result: exactly one matching slot among all readable slots (enabled or not) is a match; zero or two or more is no binding. A disabled slot that matches counts as "matched slot is not enabled": the advisor refuses and says so, it does not fall back to another slot.

### 4.4 Which slots are readable and enabled [proposed]
- Default enabled set: `{profile_1}`. Any other slot (2, 3, ...) is readable for matching but only usable after the user enables it in settings (so a second spare slot works, and a look-alike slot is seen as a rival match).
- `profile_0`: **off by default; contents not read.** It can be enabled only by an explicit user setting (a key in the advisor's settings file that the F11 settings screen writes after a confirmation dialog that names the real-campaign risk; takes effect at the next advisor start; no CLI flag). When off, its entries are still checked by names and times only, as `slot_quiet` does today (D-064). A running battle on screen could belong to a slot we may not read, so binding to any other slot requires that every non-readable slot looks idle: no raid file (a campaign in town cannot show a battle) and no entry newer than the advisor's start. If `profile_0` has a raid file, binding is refused with "a slot that may be active is not enabled". This keeps the real campaign safe without reading it: a battle on screen plus no raid file in `profile_0` means the battle is not in `profile_0`.
- After binding, watching continues as in D-065: if any non-bound slot's entries change, the binding drops.

### 4.5 Auto-play confirmation [proposed]
- Entering auto-play needs the user's F10 while the state is `Bound`. The HUD shows a prompt naming the campaign and slot, e.g. "Auto-play on campaign <name> (slot 1)? Press F10 to confirm. Esc/any other key cancels" (strings through `Catalog`, rule i18n). The press must be a **hardware** key event (`control::GestureFilter`, never `WM_HOTKEY`), as D-058 requires for F9/F10. The confirmation is valid only for that (slot, campaign) and for `Armed`; any drop in 4.1 revokes it; it is not stored.
- Conflict with D-058: D-058 has F10 toggle auto-play and a hardware F9 as the confirmation. This design asks for F10 itself to be the naming confirmation, which changes D-058's mapping. D-058 is not edited here; D-069 proposes the change and the open question in section 8 asks the user whether to keep F9.
- Auto-play needs every existing gate in addition (STOP file, reason, pacing, caps, battle screen only, `agree`, `slot_live`, the D-064..D-067 paths while they are in force, `act2.ps1` heartbeat checks). The heartbeat gains `bind_state`, `bound_slot`, `bound_campaign`, `candidates`, and helpers refuse unless `bind_state = armed` and `bound_slot` equals the slot they act for. Agents still never write heartbeats (D-061).

### 4.6 UI and CLI shape [design]
- HUD: a one-line header on the panel: `Campaign: <name> (slot N)` with a state tag (Bound / Armed / Unbound: reason). Always visible while advice is shown. In `Unbound` the panel shows the reason and no advice.
- Settings (F11): list of slots with campaign names when readable (names only; never HP or party), an enable checkbox for slots 2+, and a separate, confirmed switch for `profile_0`.
- CLI: `dd-advisor advise --auto-bind [--enable-slot N]...` (N >= 2; `--enable-slot 0` is rejected: slot 0 is only enabled through the settings file). `--save-dir` keeps today's behaviour (a fixed spare slot, `profile_0` refused) and is not changed. `--once DIR` unchanged. `--auto-bind` and `--save-dir` together are an error.
- Logs: `advice.jsonl` records `bound_slot` and a `bind_state` change line (slot index, campaign name, evidence summary counts, never other slots' contents).

## 5. Fail-closed rules (summary)
Never act (no binding, no advice for a slot, no auto-play) if: the screen is not a battle or not a known screen; evidence is missing; zero or more than one slot matches; the match is not enabled; a slot we may not read looks active; any read, parse or listing error; the match has not held for N new readings; the save is stale (raid file older than the D-065 limit or no battle running); the settings file is unreadable; STOP file present. Auto-play additionally needs a live F10 confirmation naming the bound campaign. Unknown is never defaulted (rule 3).

## 6. Tests
- Pure matcher unit tests over synthetic fingerprints (no files): unique match; two identical slots; none; HP at 0.05 and just over; class mismatch; missing evidence; stale raid; disabled slot matches (refuse, no fallback); acting hero differs.
- State machine tests: N-reading debounce; every drop reason; confirm only from `Bound`; confirmation revoked on rebind; restart forgets.
- Reader-seam test with an injected slot reader that fails the test if `profile_0` contents are requested while it is disabled, and that returns "raid file present" for `profile_0` to check the T2 block.
- Fixture tests with synthetic save folders (no real saves in the repo) for multi-root and look-alike slots.
- CI guard: extend the existing check so only the new module (and `slot_quiet`) lists slot folders or opens other-slot files; grep that no CLI path can enable slot 0.
- PowerShell helper tests (`tools/pc-helpers/tests/`): `act2.ps1` refuses without `bind_state=armed` and a matching `bound_slot`.
- HUD golden for the header and the confirmation prompt (Korean and English strings).
- Manual Windows procedure for `docs/phase0-recon.md` (rule 8): start game with a spare slot mid-battle, verify bind and campaign name; look-alike copy slot gives "ambiguous"; `profile_0` in a dungeon gives "may be active"; nothing is run on the user's PC by this PR.

## 7. Roll-out
1. User decides D-069 (and the F10/F9 question). 2. Implement the matcher and state machine behind `--auto-bind`, advice mode only (no confirmation needed, no input). 3. Add the heartbeat fields and the helper checks, then auto-play arming. Rule 1 in `CLAUDE.md` is amended by the head only after D-069 is accepted; this PR does not edit it.

## 8. Open questions
1. [unverified] Which save file and field hold the campaign name the game shows; what the profile-select screen shows for an unnamed slot.
2. [unverified] How many classes `dd_app::screen` can name from portraits today; without classes, how often will two slots collide on HP and acting hero.
3. [unverified] Whether a campaign in town never has `persist.raid.json` (the T2 argument depends on it; D-064 assumes it) and whether a leftover raid file can survive after a run ends.
4. [unverified] Save-write latency versus the screen (T7); right N for the debounce.
5. User: keep D-058's F9 confirmation after F10, or make F10 itself the confirmation as asked?
6. User: is "blocked while `profile_0` has a raid file" acceptable, since it refuses when the real campaign is in a dungeon even if the battle on screen is a spare slot's?
7. User: should the default enabled set be `{profile_1}` only, or any slot except `profile_0`?
8. User: D-064..D-067 expire 2026-12-26; should binding be tied to those gates (it only adds checks) or does auto-play after that date need its own renewal?
9. [unverified] Several Steam accounts and Steam Cloud sync writing a slot while the game is closed (mtime noise in the "idle" checks).
