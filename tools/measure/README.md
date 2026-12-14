# tools/measure

Offline helpers for `docs/playtest/button-measurement.md`. Standard-library Python 3 only; they read a PNG's
header (width, height) and nothing else of the image. No game asset is stored here; the JSON they write holds
numbers and free-text labels only (no image hash, no pixel data, no save data) and still goes to the gitignored
`logs/` folder, not into git.

- `measure_norm.py` `norm | compare | fill`: pixel positions in a screenshot -> client pixels and normalized (x, y)
  in [0,1) of the 1280x720 client; two independent captures -> accepted when every axis agrees within `--tol`
  (default 4 px); accepted values -> a copy of the template.
- `gen_template.py`: regenerates `docs/playtest/button-coordinates.template.json` from the design doc table.
- `test_measure.py`: `python3 test_measure.py` (synthetic PNG header, no game image).

Run the tools isolated: `python3 -I measure_norm.py ...` (`-I` ignores the current directory and environment).

## Points file (input of `norm`)
One point per line, `;` starts a comment: `id[@index] cx cy [w h]`, numbers in screenshot pixels
(`cx cy` = centre of the clickable area, `w h` = its width and height, optional but wanted).
Example: `town.abbey 512 300 90 60` or `town.roster_hero@3 840 220 160 40`.

## Capture JSON (`dd-button-capture/1`, output of `norm`)
```
{ "schema": "dd-button-capture/1", "capture_id": "A-run1", "label": "free text",
  "client": {"w":1280,"h":720}, "origin_screen_px": [ox,oy], "scale": 1.0, "screenshot_px": [w,h],
  "points": [ {"id": "...", "index": null|n, "center_px": [x,y], "center_norm": [nx,ny],
               "size_px": [w,h]|null, "size_norm": [nw,nh]|null } ] }
```
`client_px = shot_px / scale - origin`; `norm = client_px / (1280, 720)`.

## Compare JSON (`dd-button-compare/1`)
Per point: `status` (`accepted` | `disagree` | `missing_in_a` | `missing_in_b`), `max_delta_px` (largest
axis difference of centre and, when both have it, size), the mean `center_px`, `center_norm`, `size_px`.
Exit code 1 when any point is not accepted. Two captures must carry different `capture_id`s.

## Template (`dd-button-coordinates/1`)
`docs/playtest/button-coordinates.template.json`: one entry per button (58 `own` buttons of
`dd_act::target::Own::ALL` plus 10 unverified `registry` targets), every coordinate `null`,
`status: "unmeasured"`. `fill` sets `status` to `measured` (single button) or `partial` (indexed buttons, one
entry per index in `points`). A filled file is a log artefact (`logs/`), reviewed by hand before anything is
copied into `Own::placement` or the registry in a separate change.
