# English source catalog for the HUD. Every user-visible string of dd-ui is a
# key here; other locales may translate any subset (missing keys fall back to
# this file). Keys are Fluent identifiers: letters, digits, '-' and '_'.

hud-title = DD-Advisor
hud-section-headline = Clear chance
headline-expedition = This dungeon
headline-campaign = Whole game
hud-section-actions = Recommended actions
hud-actions-hint = policy %
hud-actions-hint-rule = rule score
hud-actions-hint-rank = rank order only
hud-actions-hint-best = chance this is the best press
hud-actions-empty = No legal actions
hud-pct = { $value }%
hud-pct-above = >{ $value }%
hud-pct-below = <{ $value }%
hud-pct-other = other: { $value }%
hud-score = { $value }

scope-expedition = Expedition
scope-campaign = Campaign

win-na = n/a
headline-na-expedition = n/a: no expedition simulation yet
headline-na-campaign = n/a: no campaign simulation yet
badge-uncalibrated = uncalibrated
source-value-head = value head
source-sim-rollout = { $n } sim rollouts, { $policy } policy
source-sim-rollout-invalid = { $invalid } of { $n } sim rollouts invalid (stalled or failed), { $policy } policy
source-ci = 95% CI { $low }–{ $high }%
source-sample = sample data
source-combat-value = combat-level value, { $n } rollouts

action-skill = { $skill }
action-skill-target = { $skill } → rank { $rank }
action-skill-enemy = { $skill } → enemy { $rank }
action-skill-ally = { $skill } → ally { $rank }
action-move = Move to rank { $rank }
action-pass = Pass turn
action-retreat = Retreat
action-use-item = Use { $item } (inventory slot { $slot })
action-use-item-on = Use { $item } (inventory slot { $slot }) on hero { $rank }
action-other = { $kind }

brain-rule = rule Brain
brain-model = model Brain

status-value = value { $value }
status-heuristic = heuristic { $value }
status-latency = { $ms } ms
status-na = n/a

mode-advice = Advice
mode-single-step = Single step
mode-auto = Auto-play
mode-stopped = Stopped

note-save-only = Advice from saves only (no screen recognition)
note-demo = Demo: synthetic battle, rule Brain
note-demo-anchors = Demo highlight positions (not calibrated)
live-actor = Turn: { $class } (rank { $rank })
live-not-in-battle = Not in battle: waiting for combat
live-waiting = Monster turn: waiting for the next save
live-hero-stunned = Acting hero is stunned: no choice this turn
live-unreadable = Save state not readable for advice (see log)
live-plan-two = Plan: { $first } → { $second }
live-plan-one = Plan: { $first }
live-plan-two-pct = Plan: { $first } → { $second } ({ $pct }%)
live-plan-one-pct = Plan: { $first } ({ $pct }%)
live-near-tie = Choices are nearly equal
live-estimate-invalid = Some actions could not be simulated; they show n/a
live-switch-sums = Other skills show their total chance
live-badge-unconfirmed = Best click ({ $clickable }) not shown: position not confirmed
live-items-excluded = Some inventory items are not simulated (rules unverified)
live-items-state-unread = Some healing and buff items are not advised: the hero state they depend on (bleed, blight, buffs) is not fully read from the save
live-inventory-unreadable = Inventory not readable: no item advice
live-item-turn-unverified = Item advice is provisional: turn cost and inventory slot number are not measured yet
live-simplified-short = Simplified sim: monster buffs, cooldowns, DoTs not read
note-emergency-stop = Emergency stop: all automation halted
walk-to = Walk to { $area }
walk-note-rule = Walking rule v0: nearest unexplored area, not simulated
walk-note-unmodeled = Quest type not modeled: exploring instead
walk-reason-nearest = Nearest unexplored area, { $cost } tiles to go
walk-reason-final-room = Quest target is the final room, { $cost } tiles to go
walk-reason-longer = Longer way round, { $cost } tiles to go
walk-na-in-battle = No walking choice: a battle is running
walk-na-position-unknown = No walking choice: party position not readable
walk-na-map-unreadable = No walking choice: map not readable
walk-na-nothing-to-do = Nothing left to explore here
walk-na-unreachable = No walking choice: no visible path to the target
walk-na-no-save = No walking choice: save files not readable yet
screen-na-unrecognised = Screen not recognised: no click is ranked here
popup-dismiss-close = Close the popup
popup-dismiss-continue = Continue
popup-reason-only = Only button on this popup
popup-na-no-button = Popup on screen: its button is not identified, no click is ranked
row-confirm = confirm first

gate-needs-confirm = Confirm before running: { $action } ({ $details }), state #{ $version }
gate-needs-confirm-auto = Confirm to start auto-play
gate-denied-preconditions = Safety checks not ready: { $reason }
gate-denied-mode = Input is off in this mode
gate-denied-unknown = Unknown action kind: { $kind }
gate-denied-stopped = Emergency stop is active
gate-denied-stale-state = The game state changed; waiting for new advice
gate-denied-foreign-state = Action does not come from this session's observations
gate-denied-already-acted = An action already ran for this game state
gate-denied-already-permitted = An action is already permitted for this game state
safety-stop-actuator-failed = Stopped: sending input failed
safety-stop-actuator-panic = Stopped: the input thread crashed
safety-stop-deadline = Stopped: an action took too long
safety-stop-forbidden-input = Stopped: the action tried a forbidden key
safety-stop-slot = Stopped: a save slot other than the test slot changed ({ $detail })

hotkey-toggle-hud = Show or hide the HUD (F8)
hotkey-settings = Settings (F11)
hotkey-assist-mode = Auto-play on/off (F10; turning it on needs F9)
hotkey-move-overlay = Move the HUD panel (F7)
hotkey-confirm = Single step: confirm and run the suggested action once (F9)
hotkey-emergency-stop = Emergency stop

setting-headline = Headline numbers
setting-headline-both = Both
setting-headline-expedition = Dungeon only
setting-headline-campaign = Whole game only

f10-ready = Press F10 to start ({ $slot })
f10-granted = F10 accepted: the first click may go ahead
f10-refused-expired = F10 refused: the trial rules have expired
f10-refused-stop-file = F10 refused: the STOP file exists
f10-refused-game-not-foreground = F10 refused: the game is not in front
f10-refused-not-profile-1 = F10 refused: the watched slot is not profile_1
f10-refused-save-folder-not-detected = F10 refused: the save folder was not detected
f10-refused-uptime = F10 refused: the advisor has run less than 30 s
f10-refused-no-game-identity = F10 refused: the game process is not identified
f10-refused-not-a-start-screen = F10 refused: this is not a battle screen
f10-refused-state-unknown = F10 refused: the screen state is unknown
f10-refused-screen-unstable = F10 refused: the screen has not been stable for 10 s
f10-refused-other-slots-not-quiet-since-game-start = F10 refused: another save slot changed since the game started
f10-refused-popup-route-latched = F10 refused: the popup route is switched off in this build
f10-refused-battle-anchor-owns-the-popup = F10 refused: a played battle already covers this popup
f10-refused-popup-button-unknown-or-unverified = F10 refused: the popup button is unknown or unverified
f10-refused-raid-file-missing = F10 refused: profile_1 has no expedition file
f10-refused-raid-not-written-after-game-start = F10 refused: profile_1 was not written since the game started
f10-refused-raid-not-within-30-min = F10 refused: profile_1 was not written in the last 30 min
f10-refused-badge-not-shown = F10 refused: the badge has not been shown for 1 s
f10-refused-no-ranked-action = F10 refused: there is no ranked action
f10-refused-first-click-gates-closed = F10 refused: the first-click safety checks are not all open
f10-refused-cancelled-by-stop-chord = F10 refused: a stop key was pressed; restart to use F10
f10-refused-press-stale = F10 refused: the key press was too old
f10-refused-press-in-the-future = F10 refused: the key press time is invalid
f10-refused-grant-already-live = F10 refused: F10 was already accepted
f10-refused-grant-expired = F10 refused: the F10 permission timed out
f10-refused-reading-changed = F10 refused: the screen changed after F10
