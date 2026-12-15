#!/usr/bin/env python3
"""Regenerate docs/playtest/button-coordinates.template.json from docs/design/dd-act.md section 6.2
(the 58 `Own` buttons; a Rust test keeps that table equal to `target::Own::ALL` of the dd-act crate)
plus the registry targets that are still unverified. Usage:
  python3 -I gen_template.py <repo-root> > docs/playtest/button-coordinates.template.json
"""
import json
import os
import re
import sys

# stage ids follow the order of docs/playtest/button-measurement.md section 5
STAGE = {
    "popup.ok": "S9", "popup.confirm_yes": "S9", "popup.confirm_no": "S9", "popup.choice": "S9",
    "loot.item": "S9",
    "dungeon.": "S10", "camp.": "S11",
    "town.abbey": "S1", "town.tavern": "S1", "town.sanitarium": "S1", "town.blacksmith": "S1",
    "town.guild": "S1", "town.nomad_wagon": "S1", "town.stage_coach": "S1", "town.survivalist": "S1",
    "town.graveyard": "S1", "town.roster_open": "S1",
    "town.building_close": "S2", "town.treat_": "S2", "town.upgrade_": "S2",
    "town.smith_": "S3", "town.building_hero": "S3", "town.guild_skill": "S4",
    "town.stash_item": "S5", "town.sell_confirm": "S5", "town.recruit_": "S6",
    "town.roster_hero": "S7", "town.hero_dismiss": "S7", "prep.": "S8",
}

# (id, screen, effect, max_index, subscreens, measure, stage, note) of registry targets not yet verified
REGISTRY = [
    ("registry.enemy_3", "combat", "play", 0, [], "M-ACT-1", "S12", "registry value is extrapolated"),
    ("registry.enemy_4", "combat", "play", 0, [], "M-ACT-1", "S12", "registry value is extrapolated"),
    ("registry.retreat", "combat", "COMMIT", 0, [], "M-ACT-1", "S12", "combat flee button"),
    ("registry.combat_inventory", "combat", "COMMIT", 16, [], "M-ACT-1", "S12", "slots at dungeon positions?"),
    ("registry.dungeon_inventory", "dungeon_explore", "COMMIT", 16, ["InventoryPanel"], "M-ACT-5", "S10",
     "slots 1-4 verified in the registry (re-check), 5-16 not"),
    ("registry.trinket", "dungeon_explore", "ui", 2, [], "M-ACT-5", "S10", ""),
    ("registry.walk_target", "dungeon_explore", "play", 3, ["MapPanel"], "M-ACT-3", "S10",
     "map icon positions; needs the map-to-screen transform (WALK_MAP_TRANSFORM_CALIBRATED)"),
    ("registry.popup_dismiss_continue", "popup", "ui", 0, ["PopupTutorial"], "M-ACT-2", "S9",
     "shares pixel (640,672) with embark/next: probe needed (BOTTOM_CENTER_PROBE_MEASURED)"),
    ("registry.next_or_return", "popup", "ui", 0, ["PopupResult"], "M-ACT-3", "S9",
     "same shared pixel; probe needed"),
    ("registry.embark_or_prepare", "town", "ui", 0, ["Hamlet"], "M-ACT-3", "S1",
     "same shared pixel; probe needed"),
]


def stage_of(name):
    if name in STAGE:
        return STAGE[name]
    for k, v in STAGE.items():
        if k.endswith(("_", ".")) and name.startswith(k):
            return v
    raise SystemExit(f"no stage for {name}")


def main(root):
    text = open(os.path.join(root, "docs/design/dd-act.md"), encoding="utf-8").read()
    sec = text.split("### 6.2", 1)[1].split("### 6.3", 1)[0]
    buttons = []
    for line in sec.splitlines():
        m = re.match(r"\| `([a-z_.]+)` \| (\w+) \| (ui|play|COMMIT) \| (-|1-\d+) \| (M-ACT-\d+) \| (.*) \|$", line)
        if not m:
            continue
        name, screen, eff, idx, meas, subs = m.groups()
        mx = 0 if idx == "-" else int(idx.split("-")[1])
        buttons.append(entry(name, "own", screen, eff, mx, [s.strip() for s in subs.split(",")], meas,
                             stage_of(name), ""))
    assert len(buttons) == 58, len(buttons)
    for r in REGISTRY:
        buttons.append(entry(r[0], "registry", r[1], r[2], r[3], r[4], r[5], r[6], r[7]))
    doc = {
        "schema": "dd-button-coordinates/1",
        "client": {"w": 1280, "h": 720},
        "game_build": None,
        "window_mode": None,
        "dpi_percent": None,
        "origin_screen_px": None,
        "measured_on": None,
        "capture_ids": [],
        "buttons": buttons,
    }
    json.dump(doc, sys.stdout, indent=2)
    sys.stdout.write("\n")


def entry(name, group, screen, eff, mx, subs, meas, stage, note):
    e = {
        "id": name, "group": group, "screen": screen, "effect": eff, "measure": meas, "stage": stage,
        "capture_mode": "hover" if eff == "COMMIT" else "screenshot",
        "subscreens": subs, "max_index": mx,
        "center_px": None, "center_norm": None, "size_px": None,
    }
    if mx:
        e["points"] = []
        e["layout"] = None
    e["status"] = "unmeasured"
    e["notes"] = note
    return e


if __name__ == "__main__":
    main(sys.argv[1])
