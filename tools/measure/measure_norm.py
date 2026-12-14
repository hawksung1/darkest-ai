#!/usr/bin/env python3
"""Turn pixel positions read from a screenshot into normalized client coordinates.

Standard library only; it reads the PNG header (width and height) and nothing
else of the image, so no game pixel data is decoded, copied or stored. The
output JSON holds numbers and free-text labels only: no image hash, no image
content, no save data. Run with `python3 -I measure_norm.py ...` (isolated).

Sub-commands:
  norm     points file + screenshot geometry -> one capture JSON
  compare  two capture JSONs -> per-point deltas, accepted when each axis agrees within --tol px
  fill     accepted comparison + template JSON -> filled copy of the template

Conventions (see docs/playtest/button-measurement.md):
  * A point is read in screenshot pixels, (0,0) = top-left pixel of the screenshot.
  * --scale is screenshot pixels per screen pixel (1.0 when the screenshot is not resized).
  * --origin is the screen position of the client area's top-left pixel (in screen pixels).
  * client_px = shot_px / scale - origin; norm = client_px / client size (1280 x 720).
  * Positions are pixel coordinates as read (the pixel you point at); no half-pixel shift.
"""
import argparse
import json
import struct
import sys

SCHEMA_CAPTURE = "dd-button-capture/1"
SCHEMA_COMPARE = "dd-button-compare/1"
SCHEMA_TEMPLATE = "dd-button-coordinates/1"
CLIENT_W, CLIENT_H = 1280, 720
PNG_MAGIC = b"\x89PNG\r\n\x1a\n"


class MeasureError(Exception):
    pass


def png_size(path):
    """Width and height from the IHDR chunk (the only part of the file read)."""
    with open(path, "rb") as f:
        head = f.read(24)
    if len(head) < 24 or head[:8] != PNG_MAGIC or head[12:16] != b"IHDR":
        raise MeasureError(f"{path}: not a PNG file")
    return struct.unpack(">II", head[16:24])


def parse_points(text):
    """Lines: `id[@index] cx cy [w h]`; `;` starts a comment; blank lines ignored."""
    out = []
    for n, raw in enumerate(text.splitlines(), 1):
        line = raw.split(";", 1)[0].strip()
        if not line:
            continue
        f = line.split()
        if len(f) not in (3, 5):
            raise MeasureError(f"line {n}: expected `id[@index] cx cy [w h]`, got {raw!r}")
        name, _, idx = f[0].partition("@")
        try:
            index = int(idx) if idx else None
            nums = [float(x) for x in f[1:]]
        except ValueError:
            raise MeasureError(f"line {n}: bad number in {raw!r}") from None
        if index is not None and index < 1:
            raise MeasureError(f"line {n}: index starts at 1")
        if len(nums) == 4 and (nums[2] <= 0 or nums[3] <= 0):
            raise MeasureError(f"line {n}: width and height must be positive")
        out.append({"id": name, "index": index, "shot": nums})
    return out


def build_capture(points, shot_size, origin, scale, client, capture_id, label, screen=None):
    if scale <= 0:
        raise MeasureError("--scale must be positive")
    if screen is not None:
        want = (round(screen[0] * scale), round(screen[1] * scale))
        if tuple(shot_size) != want:
            raise MeasureError(
                f"screenshot is {shot_size[0]}x{shot_size[1]} but screen {screen[0]}x{screen[1]} "
                f"at scale {scale} should give {want[0]}x{want[1]}: wrong --scale or wrong file"
            )
    cw, ch = client
    res = []
    for p in points:
        s = p["shot"]
        cx = s[0] / scale - origin[0]
        cy = s[1] / scale - origin[1]
        # The click point must lie inside the client area: not the title bar, not the desktop.
        if not (0 <= cx < cw and 0 <= cy < ch):
            raise MeasureError(
                f"{p['id']}@{p['index']}: client point ({cx:.1f},{cy:.1f}) is outside "
                f"{cw}x{ch}: wrong origin, scale or reading"
            )
        entry = {
            "id": p["id"],
            "index": p["index"],
            "center_px": [round(cx, 2), round(cy, 2)],
            "center_norm": [round(cx / cw, 5), round(cy / ch, 5)],
            "size_px": None,
            "size_norm": None,
        }
        if len(s) == 4:
            w, h = s[2] / scale, s[3] / scale
            entry["size_px"] = [round(w, 2), round(h, 2)]
            entry["size_norm"] = [round(w / cw, 5), round(h / ch, 5)]
        res.append(entry)
    return {
        "schema": SCHEMA_CAPTURE,
        "capture_id": capture_id,
        "label": label,
        "client": {"w": cw, "h": ch},
        "origin_screen_px": list(origin),
        "scale": scale,
        "screenshot_px": list(shot_size),
        "points": res,
    }


def _key(p):
    return (p["id"], p["index"])


def compare(a, b, tol):
    for c in (a, b):
        if c.get("schema") != SCHEMA_CAPTURE:
            raise MeasureError("input is not a capture JSON")
    if a["client"] != b["client"]:
        raise MeasureError("the two captures use different client sizes")
    if a["capture_id"] == b["capture_id"]:
        raise MeasureError("the two captures have the same capture_id: they must be independent")
    pa = {_key(p): p for p in a["points"]}
    pb = {_key(p): p for p in b["points"]}
    rows = []
    for k in sorted(set(pa) | set(pb), key=lambda k: (k[0], k[1] or 0)):
        if k not in pa or k not in pb:
            rows.append({"id": k[0], "index": k[1], "status": "missing_in_" + ("b" if k in pa else "a")})
            continue
        x, y = pa[k], pb[k]
        d = [abs(x["center_px"][i] - y["center_px"][i]) for i in (0, 1)]
        sd = None
        if x["size_px"] and y["size_px"]:
            sd = [abs(x["size_px"][i] - y["size_px"][i]) for i in (0, 1)]
        worst = max(d + (sd or []))
        mean_c = [(x["center_px"][i] + y["center_px"][i]) / 2 for i in (0, 1)]
        cw, ch = a["client"]["w"], a["client"]["h"]
        row = {
            "id": k[0],
            "index": k[1],
            "status": "accepted" if worst <= tol else "disagree",
            "max_delta_px": round(worst, 2),
            "center_px": [round(v, 2) for v in mean_c],
            "center_norm": [round(mean_c[0] / cw, 5), round(mean_c[1] / ch, 5)],
            "size_px": None,
            "captures": 2,
        }
        if sd is not None:
            mean_s = [(x["size_px"][i] + y["size_px"][i]) / 2 for i in (0, 1)]
            row["size_px"] = [round(v, 2) for v in mean_s]
        rows.append(row)
    return {
        "schema": SCHEMA_COMPARE,
        "tolerance_px": tol,
        "client": a["client"],
        "captures": [a["capture_id"], b["capture_id"]],
        "points": rows,
    }


def fill(template, cmp_):
    if template.get("schema") != SCHEMA_TEMPLATE or cmp_.get("schema") != SCHEMA_COMPARE:
        raise MeasureError("wrong input schema")
    if template["client"] != cmp_["client"]:
        raise MeasureError("template and comparison use different client sizes")
    by_id = {b["id"]: b for b in template["buttons"]}
    unknown = []
    for p in cmp_["points"]:
        if p["status"] != "accepted":
            continue
        b = by_id.get(p["id"])
        if b is None:
            unknown.append(p["id"])
            continue
        if p["index"] is None:
            if b.get("max_index"):
                raise MeasureError(f"{p['id']} is indexed: give @index")
            b["center_px"], b["center_norm"] = p["center_px"], p["center_norm"]
            b["size_px"] = p["size_px"]
            b["status"] = "measured"
        else:
            if not b.get("max_index") or p["index"] > b["max_index"]:
                raise MeasureError(f"{p['id']}@{p['index']} is outside the index range")
            b["points"] = [q for q in b["points"] if q["index"] != p["index"]]
            b["points"].append(
                {"index": p["index"], "center_px": p["center_px"],
                 "center_norm": p["center_norm"], "size_px": p["size_px"]}
            )
            b["points"].sort(key=lambda q: q["index"])
            b["status"] = "partial"
    if unknown:
        raise MeasureError("ids not in the template: " + ", ".join(sorted(set(unknown))))
    return template


def _load(path):
    with open(path, encoding="utf-8") as f:
        return json.load(f)


def _dump(obj, path):
    text = json.dumps(obj, indent=2, sort_keys=False) + "\n"
    if path in (None, "-"):
        sys.stdout.write(text)
    else:
        with open(path, "w", encoding="utf-8") as f:
            f.write(text)


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    n = sub.add_parser("norm")
    n.add_argument("--shot", help="screenshot PNG (only its size is read)")
    n.add_argument("--shot-size", type=int, nargs=2, metavar=("W", "H"),
                   help="screenshot size in px, when the image is not available as a file (instead of --shot)")
    n.add_argument("--points", required=True, help="text file: id[@index] cx cy [w h]")
    n.add_argument("--origin", required=True, type=float, nargs=2, metavar=("X", "Y"),
                   help="screen position of the client area's top-left pixel")
    n.add_argument("--scale", type=float, default=1.0, help="screenshot px per screen px (default 1.0)")
    n.add_argument("--screen", type=float, nargs=2, metavar=("W", "H"),
                   help="screen size in px; checked against the screenshot size and --scale")
    n.add_argument("--client", type=int, nargs=2, default=[CLIENT_W, CLIENT_H], metavar=("W", "H"))
    n.add_argument("--capture-id", required=True, help="free label, e.g. A-run1 (no hash, no user data)")
    n.add_argument("--label", default="", help="free text: which screen/state this shows")
    n.add_argument("--out", default="-")
    c = sub.add_parser("compare")
    c.add_argument("--a", required=True)
    c.add_argument("--b", required=True)
    c.add_argument("--tol", type=float, default=4.0)
    c.add_argument("--out", default="-")
    f = sub.add_parser("fill")
    f.add_argument("--template", required=True)
    f.add_argument("--compare", required=True)
    f.add_argument("--out", required=True)
    a = ap.parse_args(argv)
    try:
        if a.cmd == "norm":
            with open(a.points, encoding="utf-8") as fh:
                pts = parse_points(fh.read())
            if (a.shot is None) == (a.shot_size is None):
                raise MeasureError("give exactly one of --shot and --shot-size")
            size = png_size(a.shot) if a.shot else tuple(a.shot_size)
            cap = build_capture(pts, size, tuple(a.origin), a.scale, tuple(a.client),
                                a.capture_id, a.label, tuple(a.screen) if a.screen else None)
            _dump(cap, a.out)
        elif a.cmd == "compare":
            res = compare(_load(a.a), _load(a.b), a.tol)
            _dump(res, a.out)
            bad = [p for p in res["points"] if p["status"] != "accepted"]
            for p in bad:
                print(f"NOT ACCEPTED: {p['id']}@{p['index']}: {p['status']} "
                      f"{p.get('max_delta_px', '')}", file=sys.stderr)
            return 1 if bad else 0
        else:
            _dump(fill(_load(a.template), _load(a.compare)), a.out)
    except (MeasureError, OSError, json.JSONDecodeError, KeyError) as e:
        print(f"error: {e}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
