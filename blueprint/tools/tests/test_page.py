import contextlib
import io
import json
import re
import sys
import tempfile
import unittest
from pathlib import Path

sys.path[:0] = [str(Path(__file__).parents[1]), str(Path(__file__).parent)]
import assemble  # noqa: E402
import common  # noqa: E402
import page  # noqa: E402
import sample  # noqa: E402


class Page(unittest.TestCase):
    def setUp(self):
        self.folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        fragment = sample.fragment()
        fragment["tasks"][2]["t"] = "Close </script><b> safely"
        assembler = assemble.Assembler({"demo": fragment}, sample.BASE, sample.CASES, {})
        common.write_json(self.folder / "plan.json", assembler.build())
        assemble.write_ledger(self.folder / "ledger.csv", assembler.ledger())
        common.write_json(self.folder / "issue-map.json", {"T001": 7})
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(page.main([str(self.folder)]), 0)
        self.html = (self.folder / "site/index.html").read_text()
        self.plan = json.loads(re.search(r'id="plan-data">(.*?)</script>', self.html, re.DOTALL)[1])

    def read(self, name):
        return json.loads((self.folder / f"site/data/{name}.json").read_text())

    def test_the_head(self):
        self.assertTrue(self.html.lower().startswith("<!doctype html>"))
        self.assertIn("<title>Bar Praza Server blueprint</title>", self.html)
        search = re.search(r'<meta name="claude:search" content="([^"]*)">', self.html)[1]
        self.assertLess(len(search), 600)
        self.assertTrue(2 <= search.count(". ") + 1 <= 4)
        self.assertNotIn("@@", self.html)

    def test_the_plan_in_the_page(self):
        self.assertEqual(self.plan["tasks"]["T003"]["atoms"][3]["greens"], {"demo": [2, 1]})
        self.assertEqual(self.plan["parity"], {"demo": {"same": 2, "adapted": 1, "retired": 1}})
        self.assertEqual(self.plan["issues"], {"T001": 7})
        self.assertEqual(self.plan["moduleNames"], ["demo"])
        self.assertEqual(self.plan["phases"][1]["tasks"][1]["t"], "Close </script><b> safely")

    def test_the_counts_and_run_times_are_in_the_page(self):
        self.assertEqual(self.plan["counts"], {"written": 11, "standard": 15})
        self.assertEqual([goal["until"] for goal in self.plan["timing"]], ["P07", "P09"])
        self.assertIn("estimated run time of one worker, not measured", self.html)

    def test_the_files_beside_it(self):
        self.assertEqual(len(self.read("cases")), 4)
        atom = next(a for a in self.read("atoms") if a["id"] == "T003.A04")
        self.assertEqual(atom["greenRefs"], ["demo/test/rules.test.ts#1-2", "demo/test/unit/sum.test.ts"])
        self.assertIn("F-DEMO", self.read("facts")["facts"])

    def test_an_empty_and_a_saved_progress(self):
        self.assertEqual(self.plan["savedState"], {"updatedAt": "", "tasks": {}})
        state = {"updatedAt": "2027-01-01T10:00:00Z", "tasks": {"T001": {"issue": 1, "state": "open", "closedAt": None, "atoms": ["T001.A01"]}}}
        common.write_json(self.folder / "progress/state.json", state)
        with contextlib.redirect_stdout(io.StringIO()):
            page.main([str(self.folder)])
        html = (self.folder / "site/index.html").read_text()
        self.assertEqual(json.loads(re.search(r'id="plan-data">(.*?)</script>', html, re.DOTALL)[1])["savedState"], state)

    def test_what_the_frame_forbids(self):
        script = self.html[self.html.index("'use strict'"):]
        for word in (r"\b(alert|confirm|prompt)\(", r"\bprint\(", r"\.download\b", r"\bparent\.", r"fetch\((?!'data/|\\')", r"\beval\("):
            self.assertIsNone(re.search(word, script), word)
        self.assertNotIn("temp-data/lean", self.html)

    def test_without_a_plan(self):
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(page.main([str(self.folder / "none")]), 1)


if __name__ == "__main__":
    unittest.main()
