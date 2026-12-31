import contextlib
import io
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path[:0] = [str(Path(__file__).parents[1]), str(Path(__file__).parent)]
import assemble  # noqa: E402
import common  # noqa: E402
import issues  # noqa: E402
import sample  # noqa: E402
from fake_gh import FakeGh, issue  # noqa: E402
from github import GitHub, ticked_atoms  # noqa: E402


def plan_and_ledger(change=None):
    fragment = sample.fragment()
    if change:
        change({task["key"]: task for task in fragment["tasks"]})
    assembler = assemble.Assembler({"demo": fragment}, sample.BASE, sample.CASES, {})
    return assembler.build(), assembler.ledger()


class Markdown(unittest.TestCase):
    def test_prose_never_calls_a_person_or_an_issue(self):
        self.assertEqual(issues.prose("ask @someone about #12 in <b>"), "ask `@someone` about `#12` in &lt;b>")
        self.assertEqual(issues.prose("uses @barpraza/testing."), "uses `@barpraza/testing`.")
        self.assertEqual(issues.prose("run `a @b #1 <c>` now"), "run `a @b #1 <c>` now")

    def test_code(self):
        self.assertEqual(issues.code("a\n b"), "`a b`")
        self.assertEqual(issues.code("a `b`"), "`` a `b` ``")


class Bodies(unittest.TestCase):
    def setUp(self):
        self.issues = {i["task"]: i for i in issues.make_issues(*plan_and_ledger())}

    def test_an_issue(self):
        issue = self.issues["T003"]
        self.assertEqual(issue["title"], "T003 · Task demo.rules")
        self.assertEqual(issue["labels"], ["module: demo", "phase: P01", "role: BE"])
        self.assertEqual(issue["milestone"], "P01 P01")
        body = issue["body"]
        self.assertIn("- (issue of T002) T002 Task demo.schema", body)
        self.assertIn("1. `rules > keeps rule 1` is `rules_keeps_rule_1`", body)
        self.assertIn("adapted: On the relay.", body)
        self.assertLess(body.index("### Tests first"), body.index("### Atoms"))
        self.assertLess(body.index("### Atoms"), body.index("### Complete it"))
        self.assertIn("sync.py complete T003", body)
        self.assertEqual(ticked_atoms(body.replace("- [ ]", "- [x]")), [f"T003.A0{n}" for n in range(1, 7)])

    def test_lean_atoms_are_marked(self):
        def add_lean(tasks):
            folder = "temp-data/lean/demo/"
            tasks["demo.rules"]["atoms"] += [
                sample.atom("a4", "tester", ["a3"], folder + "a.lean", layer="lean", newTests=[["sum_holds", "it holds"]]),
                sample.atom("a5", "builder", ["a4"], folder + "b.lean", greensNew=["sum_holds"])]
        body = {i["task"]: i for i in issues.make_issues(*plan_and_ledger(add_lean))}["T003"]["body"]
        self.assertIn("(tester · Local lean checks, not committed)", body)
        self.assertIn("**Test layers.** unit, integration, Local lean checks, not committed", body)

    def test_a_long_list_of_cases_is_shortened(self):
        with mock.patch.object(issues, "MAX_BODY", len(self.issues["T003"]["body"])):
            body = {i["task"]: i for i in issues.make_issues(*plan_and_ledger())}["T003"]["body"]
        self.assertIn("2 cases, listed in `blueprint/ledger.csv`", body)
        with mock.patch.object(issues, "MAX_BODY", 100), self.assertRaises(ValueError):
            issues.make_issues(*plan_and_ledger())


class Create(unittest.TestCase):
    def setUp(self):
        self.folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.map = self.folder / "issue-map.json"
        self.gh = FakeGh()
        self.issues = issues.make_issues(*plan_and_ledger())

    def create(self, only=None, fresh=False):
        with contextlib.redirect_stdout(io.StringIO()):
            return issues.create(GitHub(run=self.gh, sleep=lambda seconds: None), self.issues, self.map, only, fresh)

    def body(self, number):
        return self.gh.lists["issues"][number - 1]["body"]

    def test_creates_everything_once(self):
        self.assertEqual(self.create(), {f"T00{n}": n for n in range(1, 6)})
        self.assertEqual(len(self.gh.lists["milestones"]), 3)
        self.assertEqual({len(l["color"]) for l in self.gh.lists["labels"]}, {6})
        self.assertIn("- #2 T002 Task demo.schema", self.body(3))
        writes = len(self.gh.writes)
        self.create()
        self.assertEqual(len(self.gh.writes), writes, "a second run writes nothing")

    def test_a_lost_map_finds_the_issues_by_title(self):
        self.create()
        self.map.unlink()
        self.assertEqual(self.create(), {f"T00{n}": n for n in range(1, 6)})
        self.assertEqual(len(self.gh.lists["issues"]), 5)

    def test_an_issue_of_a_stranger_is_not_taken(self):
        self.gh.lists["issues"].append({"number": 1, "title": self.issues[0]["title"], "body": "", "state": "open", "author_association": "NONE"})
        self.assertEqual(self.create()["T001"], 2)

    def older(self, **more):
        """An issue somebody of ours wrote by hand, with another title and text."""
        old = {**issue(1, "T001", ["T001.A01"], ["T001.A02"]), "title": "T001: Another title", "labels": [{"name": "keep me"}, {"name": "role: QA"}],
               "milestone": None, **more}
        self.gh.lists["issues"].append(old)
        return old

    def test_one_task_alone(self):
        self.assertEqual(self.create("T003"), {"T003": 1})
        self.assertEqual(len(self.gh.lists["issues"]), 1)
        self.assertEqual(len(self.gh.lists["milestones"]), 1)
        self.assertEqual({label["name"] for label in self.gh.lists["labels"]}, set(self.issues[2]["labels"]))
        self.assertIn("(issue of T002)", self.body(1))
        self.gh.lists["issues"][0]["body"] = self.body(1).replace("- [ ] **T003.A01**", "- [x] **T003.A01**")
        numbers = self.create()
        self.assertEqual(numbers["T003"], 1)
        self.assertIn(f"- #{numbers['T002']} T002", self.body(1), "the number is written when it is known")
        self.assertEqual(ticked_atoms(self.body(1)), ["T003.A01"])
        self.assertRaises(ValueError, self.create, "T099")

    def test_takes_over_an_issue_with_the_same_task_id(self):
        old = self.older()
        self.assertEqual(self.create()["T001"], 1)
        self.assertEqual(len(self.gh.lists["issues"]), 5)
        self.assertEqual(old["title"], self.issues[0]["title"])
        self.assertEqual(ticked_atoms(old["body"]), ["T001.A01"])
        self.assertEqual(old["body"].replace("- [x]", "- [ ]"), self.issues[0]["body"])
        self.assertEqual([label["name"] for label in old["labels"]], [*self.issues[0]["labels"], "keep me"])
        self.assertEqual(old["milestone"], {"number": 1})
        writes = len(self.gh.writes)
        self.create()
        self.assertEqual(len(self.gh.writes), writes, "a second run writes nothing")

    def test_a_tick_made_during_the_run_stays(self):
        old = self.older()
        first = self.gh.answer

        def tick_during_the_run(method, path, query, body):
            if (method, path) == ("POST", "issues"):
                old["body"] = old["body"].replace("- [ ] **T001.A02**", "- [x] **T001.A02**")
            return first(method, path, query, body)
        self.gh.answer = tick_during_the_run
        self.create()
        self.assertEqual(ticked_atoms(old["body"]), ["T001.A01", "T001.A02"])

    def test_fresh_opens_every_box(self):
        old = self.older()
        self.create("T001", fresh=True)
        self.assertEqual(ticked_atoms(old["body"]), [])
        self.assertEqual(old["body"], self.issues[0]["body"])

    def test_a_tick_without_an_atom_stops_it(self):
        self.older(body="- [x] **T001.A77** gone")
        self.assertRaisesRegex(ValueError, "T001.A77", self.create)
        self.create("T001", fresh=True)

    def test_two_issues_for_one_task_stop_it(self):
        self.older()
        self.older(number=2)
        self.assertRaisesRegex(ValueError, "T001 has the issues 1, 2", self.create)
        self.assertEqual(self.gh.writes, [])
        self.gh.lists["issues"][0].update(state="closed", state_reason="not_planned")
        self.assertEqual(self.create("T001"), {"T001": 2})

    def test_the_map_names_an_issue_that_is_gone(self):
        common.write_json(self.map, {"T001": 9})
        self.assertRaisesRegex(ValueError, "issue 9 of T001", self.create)

    def test_the_end_of_lines_is_no_change(self):
        self.create()
        self.gh.lists["issues"][0]["body"] = self.body(1).replace("\n", "\r\n")
        writes = len(self.gh.writes)
        self.create()
        self.assertEqual(len(self.gh.writes), writes)


class Command(unittest.TestCase):
    def test_writes_files_and_creates_only_when_asked(self):
        folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        plan, ledger = plan_and_ledger()
        common.write_json(folder / "plan.json", plan)
        assemble.write_ledger(folder / "ledger.csv", ledger)
        rows = common.read_ledger(folder / "ledger.csv")
        for name, value in (("PLAN", folder / "plan.json"), ("ISSUE_MAP", folder / "map.json"), ("read_ledger", lambda: rows)):
            self.enterContext(mock.patch.object(common, name, value))
        self.enterContext(mock.patch.object(issues, "FOLDER", folder / "issues"))
        gh = FakeGh()
        github = GitHub(run=gh, sleep=lambda seconds: None)
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(issues.main([], github), 0)
            self.assertEqual(len(list((folder / "issues").glob("T*.md"))), 5)
            self.assertEqual(gh.writes, [])
            self.assertEqual(issues.main(["create", "T002"], github), 0)
            self.assertEqual([item["title"][:4] for item in gh.lists["issues"]], ["T002"])
            self.assertEqual(issues.main(["create", "T002", "--fresh"], github), 0)
            self.assertEqual(issues.main(["create"], github), 0)
            self.assertEqual(len(gh.lists["issues"]), 5)
            writes = len(gh.writes)
            for wrong in (["delete"], ["create", "--fresh"], ["create", "T01"], ["create", "T001", "T002"], ["--fresh"]):
                self.assertEqual(issues.main(wrong, github), 2, wrong)
            self.assertEqual(issues.main(["create", "T099"], github), 1)
            self.assertEqual(len(gh.writes), writes)
            gh.refusals = ["HTTP 500"]
            self.assertEqual(issues.main(["create"], github), 1)


if __name__ == "__main__":
    unittest.main()
