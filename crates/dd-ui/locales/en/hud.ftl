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
walk-none-done = Nothing left to explore here
walk-none-other = No walking choice now (see log)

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
