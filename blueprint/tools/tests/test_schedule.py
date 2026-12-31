import sys
import unittest
from pathlib import Path

sys.path[:0] = [str(Path(__file__).parents[1]), str(Path(__file__).parent)]
import sample  # noqa: E402
from fragments import Checker  # noqa: E402
from schedule import longest_chain, run_time, timing, up_to  # noqa: E402


def tasks(**rows):
    """name=(hours, needs, files)"""
    return {name: {"e": hours, "deps": needs.split(), "files": files.split(), "phase": "P07"} for name, (hours, needs, files) in rows.items()}


class RunTime(unittest.TestCase):
    def test_workers_limit_the_tasks_at_the_same_time(self):
        plan = tasks(a=(2, "", "a"), b=(2, "", "b"), c=(2, "", "c"))
        self.assertEqual([run_time(plan, workers) for workers in (1, 2, 3, 9)], [6, 4, 2, 2])

    def test_a_task_waits_for_what_it_needs(self):
        self.assertEqual(run_time(tasks(a=(2, "", "a"), b=(1, "a", "b"), c=(1.5, "", "c")), 4), 3)

    def test_two_tasks_that_write_the_same_file_never_run_together(self):
        self.assertEqual(run_time(tasks(a=(2, "", "x.rs"), b=(1, "", "x.rs"), c=(1, "", "c")), 4), 3)

    def test_a_shared_folder_does_not_hold_a_task_back(self):
        self.assertEqual(run_time(tasks(a=(2, "", "tests/"), b=(1, "", "tests/")), 4), 2)

    def test_the_longest_chain_goes_first(self):
        plan = tasks(short=(1, "", "s"), first=(1, "", "f"), last=(3, "first", "l"))
        self.assertEqual(run_time(plan, 1), 5)
        self.assertEqual(run_time(plan, 2), 4)

    def test_nothing_to_do(self):
        self.assertEqual(run_time({}, 4), 0)
        self.assertEqual(longest_chain({}), (0, []))


class Goals(unittest.TestCase):
    def test_the_longest_chain_with_its_tasks(self):
        plan = tasks(a=(1, "", ""), b=(3, "a", ""), c=(1, "a", ""), d=(1, "b c", ""))
        self.assertEqual(longest_chain(plan), (5, ["a", "b", "d"]))

    def test_a_goal_takes_what_its_tasks_need_and_nothing_more(self):
        plan = tasks(code=(1, "tool", ""), tool=(1, "", ""), later=(1, "code", ""), extra=(1, "", ""))
        for name, phase in (("tool", "P08"), ("later", "P09"), ("extra", "P08")):
            plan[name]["phase"] = phase
        self.assertEqual(set(up_to(plan, "P07")), {"code", "tool"})
        self.assertEqual(set(up_to(plan, "P09")), set(plan))

    def test_the_numbers_for_the_page(self):
        plan = tasks(a=(2, "", "a"), b=(2, "", "b"), c=(1, "a", "c"))
        plan["c"]["phase"] = "P09"
        proven, everything = timing(plan)
        self.assertEqual((proven["until"], proven["tasks"], proven["hours"]), ("P07", 2, 4))
        self.assertEqual(everything["workers"], {"4": 3, "8": 3, "12": 3, "16": 3})
        self.assertEqual(everything["chain"], {"hours": 3, "tasks": ["a", "c"]})


class SharedFiles(unittest.TestCase):
    def setUp(self):
        self.fragment = sample.fragment()
        self.tasks = {task["key"]: task for task in self.fragment["tasks"]}

    def add(self, key, path, deps):
        atoms = sample.pair("writes_" + key.split(".")[1], "unit", f"modules/demo/tests/{key}.rs")
        atoms[1]["write"] = [path]
        self.fragment["tasks"].append(sample.task(key, "P01", deps, atoms))
        self.tasks["demo.parity"]["deps"].append(key)

    def found(self, whole=True):
        checker = Checker({"demo": self.fragment}, sample.BASE, sample.CASES, whole=whole)
        checker.run()
        return ([e for e in checker.errors if e.startswith("files |")], [w for w in checker.warnings if w.startswith("files |")])

    def test_two_tasks_side_by_side_on_one_file(self):
        self.add("demo.one", "modules/demo/src/rules.rs", ["demo.schema"])
        message = "files | modules/demo/src/rules.rs: written by tasks that do not wait for each other: demo.rules, demo.one"
        self.assertEqual(self.found(), ([message], []))
        self.assertEqual(self.found(whole=False), ([], [message]))

    def test_tasks_that_wait_for_each_other_may_share_a_file(self):
        self.add("demo.one", "modules/demo/src/one.rs", ["demo.rules"])
        self.add("demo.two", "modules/demo/src/rules.rs", ["demo.one"])  # waits for demo.rules through demo.one
        self.assertEqual(self.found(), ([], []))

    def test_a_shared_folder_is_a_warning(self):
        self.add("demo.one", "modules/demo/src/", ["demo.schema"])
        self.add("demo.two", "modules/demo/src/", ["demo.schema"])
        self.assertEqual(self.found(), ([], ["files | modules/demo/src/: this folder is written by tasks that do not wait for each other: "
                                             "demo.one, demo.two"]))


if __name__ == "__main__":
    unittest.main()
