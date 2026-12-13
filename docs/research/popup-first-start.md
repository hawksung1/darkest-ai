# Popup already up when the advisor starts: why the gate stays closed, and a minimal proposal

Status: the proposal of section 5 is implemented behind the flag
`--popup-first-start` (default OFF; D-076, user decision 2026-12-13, branch
`feature/popup-first-start`, security review pending). The head enables it only
after the R1 experiment (`docs/phase0-recon.md` E7) is done and reviewed.
Sections 1-4 and 6 are the original analysis (written at `8829851`); the
blocker `game_process_changed` of section 3 is now `game_identity_unconfirmed`.
Written 2026-12-13 from a live result and the code at
`8829851`. Confirmed = read from code or the live heartbeat; [unverified] =
needs the game.

## 1. Live result (build 8829851, profile_1, 1280x720, tutorial popup up before the advisor started)

Heartbeats: `screen=popup`, `popup_button` = Close (1007,115, verified true),
`popup_streak` rising, but `popup_badge_ms=null`, `panel_visible=false`,
`popup_anchor_ms`, `popup_game_pid`, `popup_game_start_ms` all null,
`popup_dismiss_ok=false`, `popup_blockers = [no_anchor_chain,
episode_not_after_play, game_process_changed, badge_not_shown]`.

## 2. The badge defect (fixed in this PR, confirmed by a reproducing test)

`Session::advise` (run for every new save snapshot, including the first one
the advisor reads at start) ended with `self.visible = status.shows_panel() &&
screen_says_combat; self.model = model;`. With a popup on screen and no battle
in the save, that sets `visible=false` and replaces the popup model by the
not-in-battle model. The popup branch of `on_screen` had already run (popup
read arrives first because the screen is read every poll and the save later),
and the next identical popup reading returns early (`screen_key == Some(key)`),
so nothing ever set the overlay visible again: no frame, no presented badge, so
`PopupDisplay::on_presented` was never called with the anchor and
`badge_since` stayed `None` (`panel_visible=false` in the heartbeat is the same
flag). The overlay window itself was fine (the same path draws the combat HUD).
Fix: while a fresh screen reading says Popup, `advise` still logs its record
but does not touch `visible` or `model`. Test:
`tests::a_popup_badge_is_presented_and_its_clock_runs_with_no_battle` (both
arrival orders, empty game data, a not-in-battle save; fails before the fix at
the `visible && popup_view` assert, passes after).

Same class, not fixed here: the dungeon-walk panel (`Context::DungeonExplore`)
is also replaced/hidden by `advise` when a save arrives while the walk frame is
`Unchanged`. It draws no badge today (every walk anchor is unverified), so it
has no click consequence, but the same guard would apply.

## 3. What the three remaining blockers require (confirmed, `popup.rs`, `main.rs::heartbeat`)

- `no_anchor_chain`: `PopupChain::anchor_ms` is `Some` only after a heartbeat
  with ALL of: screen reading `combat`, `slot_live` (the save says a battle is
  running and profile_1's raid file was written at/after the moment the screen
  first showed this battle), `agree_fresh` (screen-vs-save party check passed
  <= 10 s ago) and a game process identity read <= 3 s ago. Only a proven battle
  can anchor (a dungeon or popup reading cannot; test
  `a_popup_without_play_right_before_it_is_not_ok`). The anchor then lives
  <= 10 min and breaks on any `none`/`unknown` reading, a heartbeat gap > 3 s or
  another process. With the popup up from the start there has been no battle, so
  `anchor_ms=None`.
- `episode_not_after_play`: `episode_ok()` is `anchor.is_some() &&` "the popup
  began right after a combat/dungeon_explore reading in the chain". No anchor,
  so false; and an episode that is already running when the chain starts has no
  predecessor reading in any case.
- `game_process_changed`: a misleading name. The gate computes
  `identity_ok = live_identity.is_some() && live_identity ==
  chain.identity()`, where `chain.identity()` is the identity recorded AT THE
  ANCHOR. With no anchor it is `None`, so the check fails although the process
  is identified fine live (the heartbeat's `popup_game_pid` /
  `popup_game_start_ms` print the chain's recorded value, hence null). Suggest
  renaming to `no_recorded_game_identity` / `game_process_differs_from_anchor`
  in a later change (confirmed: no helper script matches blocker names, only `popup.rs` and its test).
- `badge_not_shown` was the defect of section 2; after it the badge clock
  starts one frame after the first popup read.

Can a popup that is already showing at advisor start ever pass today? No, by
design: the chain needs a battle played with the advisor running and a popup
that begins afterwards. The popup in the live run can only be closed by the
user (or ended by the user playing on), after which the next popup after a
proven battle can pass. Nothing was relaxed in this PR.

## 4. Why the gates exist (what a first-start popup must still prove)

The chain's job (H1) is to attribute the popup to profile_1 rather than to
profile_0 (the user's real campaign; the AI may never click there). A popup
carries no profile information, and at start there is no battle to prove which
profile the single Darkest process has loaded.

## 5. Minimal proposal: a "process + save" anchor for the first popup

New anchor kind `process_save` that the chain may take on a popup (or
dungeon_explore) reading when no battle anchor exists. All of these, none
relaxed:

1. Exactly one verified Darkest process; its identity (PID, creation time) read
   <= 3 s ago and recorded as the anchor identity, compared with act2.ps1's
   process check exactly as today (and again at the re-check before the click).
2. profile_1's raid file exists and its modification time is AFTER the game
   process's creation time and BEFORE now (profile_1 was written during this
   process's life: the process had profile_1 loaded at that moment; the file
   cannot be written by anything else while Darkest holds the slot [unverified:
   Steam cloud or a user tool could]).
3. The other slots are quiet since the GAME PROCESS START, not only since the
   advisor start: today's `other_slots_quiet(root, "profile_1", started_ms)`
   with `since = game process start`. `slot_quiet` (confirmed) already fails
   when another slot's folder or any entry changed since `since`, and also when
   another slot has ANY `persist.raid.json` (an expedition in progress); names
   and mtimes only, same D-064 exception, no contents. Meaning: in this process
   lifetime the game wrote only profile_1, and no other slot has an expedition,
   so a dungeon popup cannot belong to another slot's expedition. This does not
   cover a popup shown in a town (no raid needed): see R1.
4. The popup reading is stable: >= N consecutive heartbeats (N = 15, 30 s, much
   longer than the 5 of the chain path) with the same button, no `none` /
   `unknown` between them, and an unchanged screen state signature.
5. Everything else of the D-073 gate unchanged: profile_1, uptime >= 30 s, the
   verified single button, badge presented >= 1 s (D-070: the badge is drawn
   first), STOP file, user away, 1280x720, game in front, 5 s pacing, never
   profile_0, expiry 2026-12-26.
6. Extra limits for this path only: at most ONE click per advisor run (then the
   normal battle-anchor rule applies again for every later popup), logged as
   `POPUP_INTENT anchor=process_save`, and the heartbeat reports
   `popup_anchor_kind` (`battle` | `process_save` | null) so QA can count them.
   A `none`/`unknown` reading, a process change or a write to another slot
   breaks the anchor exactly as today.

The two proofs together say: this Darkest process has been writing profile_1
and has not written any other slot since it started, and the popup has been
stable for 30 s.

### Risks (to be weighed by the security review and the user)

- R1 (main): a profile switch inside one process. If the user plays profile_1,
  returns to the title screen and loads profile_0 without profile_0 being written
  before the popup (and without a raid file there), the gate is open for
  profile_0's popup. Today's battle chain needs a `none`/`unknown` reading break
  and a new proven battle after any switch, which this path does not have.
  Whether DD1 writes the loaded slot at load time (which would close this hole
  through item 3) is [unverified]; it needs a user-run experiment on the user's
  own PC with a spare slot only (never opening profile_0's contents: only the
  names/mtimes the advisor already lists). Without that result I would NOT
  recommend enabling the path.
- R2: an old profile_1 raid write (long before) proves little about the present;
  mitigation 2 only needs "during this process's life", so a bound such as
  "written within the last 30 min" could be added, at the cost of closing it for
  a long idle popup.
- R3: a modal other than a tutorial that looks like the measured popup: unchanged
  from today (reader probes, single measured button, tutorial kind only).
- R4: the first click is the first live test of the click itself (result still
  pending per the D-073 procedure); no new click position is introduced.

### Cheaper alternatives

- A (zero risk, no code): start the advisor first, close the first popup by hand
  or play one battle; every later popup in the run can then pass the normal
  chain. Costs one manual action per advisor start.
- B: a user attestation (the user sets a flag or file saying "this process has
  profile_1 loaded") instead of items 2-3: simple but depends on the user not
  switching profile afterwards (same R1, stronger exposure).

### Decision needed from the head and the user

Whether to build the `process_save` anchor at all (A is available without it),
the value of N, and whether the user runs the profile-switch experiment first
(R1). If accepted: record the approval with a date, security review of
`popup.rs`/`popup.ps1`/`act2.ps1`, tests for each condition (mutation table as in
`the_gate_needs_every_condition`) and for the profile-switch scenario.

## 7. As built (D-076)

- Rust: `popup.rs` `FirstStartAnchor` (one `update` per heartbeat; the anchor
  and its blockers are pure functions of the inputs, tested with mutation
  tables) and `PopupGate.anchor_kind`; `main.rs` wires `--popup-first-start`,
  the game identity (PID + creation time, read <= 3 s ago) and the one extra
  `slot_quiet::other_slots_quiet(root, "profile_1", <game process creation
  time>)` listing, which runs only with the flag on, a popup on screen and no
  battle anchor. Names and times only; no new directory listing site.
- Not relaxed: every D-073 condition. Differences on this path only: 15
  heartbeats instead of 5; the raid file must be newer than the game process
  and at most 30 min old (R2 bound); others quiet since the GAME process
  start (not the advisor start); no battle-chain episode needed (there was no
  battle).
- Review amendments (security review of PR #52, F2-F6): the click budget is
  per GAME process, not per advisor run (see below); the path is spent as soon
  as a battle anchor has been seen in the run and `popup.ps1` refuses after
  any `POPUP_DONE` since the start, so it serves only a popup that was up
  before any play; a compiled-in latch `POPUP_FIRST_START_LATCH` (false) makes
  the flag inert until E7 is reviewed; the extra other-slot listing runs only
  before the trial expiry (2026-12-26 00:00 KST; the existing listing sites
  of D-064 need the same follow-up or a renewal).
- One click per advisor run in the tracker (it SPENDS the anchor when it is lost for
  any reason (popup gone, `none`/`unknown`, button or state change, identity
  or file change) and never re-anchors in the run); `popup.ps1` additionally
  refuses when the actions log holds a `POPUP_INTENT popup_since=<n>
  anchor=process_save` line at or after the EARLIER of the OS start times of
  the game process and the advisor process (aborted tries count; read from
  the fixed prefix, so a free-text reason cannot forge or hide it), so
  restarting the advisor inside one game process never grants another click.
- Heartbeat fields: `popup_anchor_kind` (`battle` | `process_save` | null),
  `popup_first_start_enabled`, `popup_first_start_stable` (heartbeats in a
  row), `popup_first_start_quiet_since_ms` (the game process creation time
  when others were verified quiet since then, else null),
  `popup_first_start_blockers`. `popup_anchor_ms`, `popup_game_pid` and
  `popup_game_start_ms` now follow the active anchor kind.
- Not mirrored in `popup.ps1`, by design: "the other slots are quiet" (this
  helper must not list save folders; it requires the advisor's field to equal
  the real process start time, within 2 s) and "the state signature is
  unchanged" (the advisor's `popup_first_start_stable` carries it).
- Residual risk, unchanged and now the reason for the flag: R1 (a profile
  switch inside one game process that writes nothing before the popup).
  Experiment E7 in `docs/phase0-recon.md` decides whether the path may be
  enabled.

## 8. Candidate: slot string in game memory (UNVERIFIED, relayed 2026-12-13)

- Source: the test engineer, read-only look at the running game, relayed through the head; not reproduced by the docs team. Exe hash prefix F9D914CA1D7D9AD3.
- Observation: the exe's `.data` holds a 15-byte slot string containing `profile_1` at module+0x2A6CF71, and the campaign-name buffer (the spare campaign name) at module+0x2A6E038. Both were stable over about 8 minutes.
- Limits: the offsets are specific to this build. It is NOT shown that these locations change when another slot is loaded, so they are not proof of which slot is active. Heap copies of other profile names exist and prove nothing.
- Use: this could in principle address residual risk R1 (a profile switch inside one game process that writes nothing) by giving a slot-identity signal, but only after an E7-style run shows the string follows the loaded slot after every load (first load, load after another slot, repeats). Candidate listed in E7 in `docs/phase0-recon.md`. Until then it is not used by any gate, and `POPUP_FIRST_START_LATCH` stays false.
