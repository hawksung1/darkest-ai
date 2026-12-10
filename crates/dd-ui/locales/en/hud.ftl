# English source catalog for the HUD. Every user-visible string of dd-ui is a
# key here; other locales may translate any subset (missing keys fall back to
# this file). Keys are Fluent identifiers: letters, digits, '-' and '_'.

hud-title = DD-Advisor
hud-section-win = Win probability
hud-section-actions = Recommended actions
hud-actions-hint = policy %
hud-actions-hint-rank = rank order only
hud-actions-empty = No legal actions
hud-pct = { $value }%

scope-fight = Fight
scope-expedition = Expedition
scope-campaign = Campaign

win-na = n/a
badge-uncalibrated = uncalibrated
source-value-head = value head
source-sim-rollout = { $n } sim rollouts
source-sample = sample data

action-skill = { $skill }
action-skill-target = { $skill } → rank { $rank }
action-skill-enemy = { $skill } → enemy { $rank }
action-skill-ally = { $skill } → ally { $rank }
action-move = Move to rank { $rank }
action-pass = Pass turn
action-retreat = Retreat
action-other = { $kind }

brain-rule = rule Brain
brain-model = model Brain

status-value = value { $value }
status-latency = { $ms } ms
status-na = n/a

mode-advice = Advice
mode-single-step = Single step
mode-auto = Auto-play
mode-stopped = Stopped

note-save-only = Advice from saves only: no screen recognition, highlights off
note-demo = Demo: synthetic fight, rule Brain
note-demo-anchors = Demo highlight positions (not calibrated)
note-emergency-stop = Emergency stop: all automation halted

gate-needs-confirm = Confirm before running: { $action }
gate-denied-mode = Input is off in this mode
gate-denied-unknown = Unknown action kind: { $kind }
gate-denied-stopped = Emergency stop is active

hotkey-toggle-hud = Show or hide the HUD
hotkey-settings = Settings
hotkey-assist-mode = Cycle assist mode
hotkey-move-overlay = Move the HUD panel
hotkey-confirm = Confirm the suggested action
hotkey-emergency-stop = Emergency stop
