"""Unit tests with a synthetic PNG header (no game image). Run: python3 test_measure.py."""
import json
import os
import struct
import tempfile
import unittest

import measure_norm as m


def fake_png(path, w, h):
    with open(path, "wb") as f:
        f.write(m.PNG_MAGIC + struct.pack(">I", 13) + b"IHDR" + struct.pack(">II", w, h) + b"\x08\x02\x00\x00\x00")


class T(unittest.TestCase):
    def cap(self, pts, cid, origin=(100, 50), scale=1.0):
        return m.build_capture(m.parse_points(pts), (1920, 1080), origin, scale, (1280, 720), cid, "t")

    def test_png_size_and_bad_file(self):
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, "a.png")
            fake_png(p, 1920, 1080)
            self.assertEqual(m.png_size(p), (1920, 1080))
            q = os.path.join(d, "b.png")
            open(q, "wb").write(b"not a png at all, just text bytes")
            with self.assertRaises(m.MeasureError):
                m.png_size(q)

    def test_norm_basic(self):
        c = self.cap("pass 740 410 60 40", "A")
        p = c["points"][0]
        self.assertEqual(p["center_px"], [640.0, 360.0])
        self.assertEqual(p["center_norm"], [0.5, 0.5])
        self.assertEqual(p["size_px"], [60.0, 40.0])

    def test_scale(self):
        c = m.build_capture(m.parse_points("x 370 205"), (960, 540), (100, 50), 0.5, (1280, 720), "A", "")
        self.assertEqual(c["points"][0]["center_px"], [640.0, 360.0])

    def test_screen_size_check(self):
        with self.assertRaises(m.MeasureError):
            m.build_capture([], (1920, 1080), (0, 0), 0.5, (1280, 720), "A", "", (1920, 1080))

    def test_outside_client_refused(self):
        with self.assertRaises(m.MeasureError):
            self.cap("x 50 60", "A")
        with self.assertRaises(m.MeasureError):
            self.cap("x 1500 400", "A")

    def test_parse_errors(self):
        for bad in ("x 1 2 3", "x@0 1 2", "x a b", "x 1 2 0 5"):
            with self.assertRaises(m.MeasureError):
                m.parse_points(bad)
        self.assertEqual(len(m.parse_points("; c\n\nx@2 1 2 ; tail\n")), 1)

    def test_compare_tolerance(self):
        a = self.cap("p 740 410\nq@1 800 500", "A")
        b = self.cap("p 744 410\nq@1 806 500", "B")
        r = m.compare(a, b, 4)
        st = {(p["id"], p["index"]): p["status"] for p in r["points"]}
        self.assertEqual(st[("p", None)], "accepted")
        self.assertEqual(st[("q", 1)], "disagree")
        self.assertEqual(m.compare(a, b, 6)["points"][1]["status"], "accepted")

    def test_compare_rejects_same_id_and_missing(self):
        a = self.cap("p 740 410", "A")
        with self.assertRaises(m.MeasureError):
            m.compare(a, a, 4)
        b = self.cap("p 740 410\nz 800 500", "B")
        r = m.compare(a, b, 4)
        self.assertEqual([p["status"] for p in r["points"]], ["accepted", "missing_in_a"])

    def test_fill(self):
        tpl = {"schema": m.SCHEMA_TEMPLATE, "client": {"w": 1280, "h": 720}, "buttons": [
            {"id": "p", "max_index": 0, "center_px": None, "center_norm": None, "size_px": None, "status": "unmeasured"},
            {"id": "q", "max_index": 4, "points": [], "status": "unmeasured"}]}
        a = self.cap("p 740 410\nq@2 800 500", "A")
        b = self.cap("p 741 410\nq@2 800 501", "B")
        out = m.fill(tpl, m.compare(a, b, 4))
        self.assertEqual(out["buttons"][0]["status"], "measured")
        self.assertEqual(out["buttons"][1]["points"][0]["index"], 2)
        bad = m.compare(self.cap("zz 740 410", "A"), self.cap("zz 740 410", "B"), 4)
        with self.assertRaises(m.MeasureError):
            m.fill(tpl, bad)

    def test_template_is_current_and_lists_every_own_button(self):
        import subprocess, sys
        root = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
        gen = subprocess.run([sys.executable, "-I", os.path.join(root, "tools/measure/gen_template.py"), root],
                             capture_output=True, text=True, check=True).stdout
        have = open(os.path.join(root, "docs/playtest/button-coordinates.template.json"), encoding="utf-8").read()
        self.assertEqual(gen, have, "regenerate the template with gen_template.py")
        doc = json.loads(have)
        rs = open(os.path.join(root, "crates/dd-act/src/target.rs"), encoding="utf-8").read()
        for b in doc["buttons"]:
            self.assertEqual(b["status"], "unmeasured")
            self.assertIsNone(b["center_norm"])
            if b["group"] == "own":
                self.assertIn(f'"{b["id"]}"', rs)
        self.assertEqual(sum(b["group"] == "own" for b in doc["buttons"]), 58)


if __name__ == "__main__":
    unittest.main()
