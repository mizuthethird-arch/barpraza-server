import contextlib
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path[:0] = [str(Path(__file__).parents[1]), str(Path(__file__).parent)]
import common  # noqa: E402
import sync  # noqa: E402
from fake_gh import FakeGh, issue  # noqa: E402
from github import GitHub, GitHubError, WAITS  # noqa: E402

PLAN = {"tasks": {"T001": {"deps": [], "atoms": [{"id": "T001.A01"}, {"id": "T001.A02"}]},
                  "T002": {"deps": ["T001"], "atoms": [{"id": "T002.A01"}]},
                  "T003": {"deps": [], "atoms": [{"id": "T003.A01"}]}}}


class Sync(unittest.TestCase):
    def setUp(self):
        folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.state = folder / "progress/state.json"
        common.write_json(folder / "map.json", {"T001": 1, "T002": 2, "T003": 3})
        common.write_json(folder / "plan.json", PLAN)
        for name, path in (("STATE", self.state), ("ISSUE_MAP", folder / "map.json"), ("PLAN", folder / "plan.json")):
            self.enterContext(mock.patch.object(common, name, path))
        self.gh = FakeGh([issue(1, "T001", ["T001.A01"], ["T001.A02"]), issue(2, "T002", ["T002.A01"]),
                          issue(3, "T003", [], ["T003.A01"], "closed", "not_planned"),
                          issue(4, "T001", ["T001.A02"], state="closed", reason="completed"),  # opened by a stranger
                          {"number": 5, "pull_request": {}, "title": "x", "body": None, "state": "open"}])

    def run_main(self, *arguments):
        with contextlib.redirect_stdout(io.StringIO()) as output:
            code = sync.main(list(arguments), GitHub(run=self.gh, sleep=lambda seconds: None))
        return code, output.getvalue()

    def saved(self):
        return json.loads(self.state.read_text())["tasks"]

    def test_reads_all_issues(self):
        self.assertEqual(self.run_main()[0], 0)
        self.assertEqual(self.saved(), {
            "T001": {"issue": 1, "state": "open", "closedAt": None, "atoms": ["T001.A01"]},
            "T002": {"issue": 2, "state": "open", "closedAt": None, "atoms": ["T002.A01"]},
            "T003": {"issue": 3, "state": "open", "closedAt": None, "atoms": []}})
        self.assertEqual(self.gh.writes, [])
        self.assertRegex(json.loads(self.state.read_text())["updatedAt"], r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$")

    def test_tick_then_complete(self):
        code, output = self.run_main("complete", "T001")
        self.assertEqual(code, 1)
        self.assertIn("open atoms: T001.A02", output)
        self.assertEqual(self.gh.writes, [])
        self.assertFalse(self.state.exists())

        self.assertEqual(self.run_main("tick", "T001.A02")[0], 0)
        self.assertEqual(self.saved()["T001"]["atoms"], ["T001.A01", "T001.A02"])
        self.assertEqual(self.run_main("tick", "T001.A02")[0], 0)
        self.assertEqual(len(self.gh.writes), 1, "a ticked atom is not written again")

        self.assertEqual(self.run_main("complete", "T001")[0], 0)
        self.assertEqual(self.gh.writes[-1], ("PATCH", "issues/1", {"state": "closed", "state_reason": "completed"}))
        self.assertEqual(self.saved()["T001"]["state"], "closed")
        self.assertEqual(self.saved()["T001"]["closedAt"], "2027-01-01T10:00:00Z")

    def test_complete_needs_closed_dependencies(self):
        code, output = self.run_main("complete", "T002")
        self.assertEqual(code, 1)
        self.assertIn("still open: T001", output)
        self.assertEqual(self.gh.writes, [])

    def test_complete_an_issue_that_is_closed_already(self):
        self.gh.lists["issues"][0].update(issue(1, "T001", ["T001.A01", "T001.A02"], state="closed", reason="completed"))
        self.assertEqual(self.run_main("complete", "T001")[0], 0)
        self.assertEqual(self.gh.writes, [])
        self.assertEqual(self.saved()["T001"]["state"], "closed")

    def test_the_read_back_decides(self):
        self.gh.lists["issues"][0]["body"] = issue(1, "T001", ["T001.A01", "T001.A02"])["body"]
        self.gh.after_write = lambda changed: changed.update(state="open")
        code, output = self.run_main("complete", "T001")
        self.assertEqual((code, self.state.exists()), (1, False))
        self.assertIn("still reads as open", output)

    def test_a_tick_that_was_overwritten(self):
        self.gh.after_write = lambda changed: changed.update(body="- [x] **T001.A02** done")
        code, output = self.run_main("tick", "T001.A02")
        self.assertEqual((code, self.state.exists()), (1, False))
        self.assertIn("without a tick for T001.A01", output)

    def test_unknown_names(self):
        for arguments in (("tick", "T001.A09"), ("tick", "T009.A01"), ("complete", "T009")):
            self.assertEqual(self.run_main(*arguments)[0], 1)
        self.assertEqual(self.run_main("close", "T001")[0], 2)
        self.gh.lists["issues"][0]["body"] = "no list"
        self.assertIn("0 open boxes", self.run_main("tick", "T001.A02")[1])
        self.assertEqual(self.gh.writes, [])

    def test_a_missing_issue_or_map(self):
        del self.gh.lists["issues"][1]
        self.assertIn("does not show the issues of T002", self.run_main()[1])
        common.write_json(common.ISSUE_MAP, {"T001": 1})
        self.assertIn("T003 has no issue", self.run_main("complete", "T003")[1])
        self.assertIn("T003 has no issue", self.run_main("tick", "T003.A01")[1])
        common.write_json(common.ISSUE_MAP, {})
        self.assertIn("create the issues first", self.run_main()[1])


class Limits(unittest.TestCase):
    def setUp(self):
        self.gh, self.slept = FakeGh(), []
        self.github = GitHub(run=self.gh, sleep=self.slept.append)

    def call(self, *arguments):
        with contextlib.redirect_stdout(io.StringIO()):
            return self.github.call(*arguments)

    def test_waits_when_the_rate_is_limited(self):
        self.gh.refusals = ["gh: You have exceeded a secondary rate limit (HTTP 403)", "gh: Too many requests (HTTP 429)"]
        self.call("POST", "labels", {"name": "a"})
        self.assertEqual(self.slept, [60, 120, 1.5])

    def test_gives_up(self):
        self.gh.refusals = ["HTTP 429"] * (len(WAITS) + 1)
        self.assertRaises(GitHubError, self.call, "GET", "labels")

    def test_another_refusal_is_not_repeated(self):
        self.gh.refusals = ["gh: Resource not accessible (HTTP 403)"]
        self.assertRaises(GitHubError, self.call, "GET", "labels")
        self.assertEqual(self.slept, [])

    def test_reads_every_page(self):
        self.gh.lists["labels"] = [{"name": str(n)} for n in range(250)]
        self.assertEqual(len(self.github.all("labels")), 250)


if __name__ == "__main__":
    unittest.main()
