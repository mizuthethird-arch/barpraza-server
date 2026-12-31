import contextlib
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path[:0] = [str(Path(__file__).parents[1]), str(Path(__file__).parent)]
import assemble  # noqa: E402
import sample  # noqa: E402


class CaseLayers(unittest.TestCase):
    def test_a_unit_atom_makes_its_cases_unit_in_the_ledger(self):
        fragment = sample.fragment()
        fragment["tasks"][2]["atoms"][0]["layer"] = "unit"
        assembler = assemble.Assembler({"demo": fragment}, sample.BASE, sample.CASES, {})
        plan = assembler.build()
        self.assertEqual({row["layer"] for row in assembler.ledger() if row["state"] != "retired"}, {"unit"})
        self.assertEqual(plan["tasks"]["T003"]["layers"], ["unit"])


class PublicTexts(unittest.TestCase):
    def test_a_fact_from_the_brief_is_a_decision_of_the_plan(self):
        for source, wanted in (("blueprint/BRIEF.md", "Decision of the plan"), ("bp-demo/src/a.ts", "bp-demo/src/a.ts"),
                               ("blueprint/BRIEF.md, section Events; the consumers of each service", "Decision of the plan; the consumers of each service"),
                               ("the port, as blueprint/BRIEF.md says; crates/contracts/openapi", "Decision of the plan; crates/contracts/openapi")):
            fragment = sample.fragment()
            fragment["facts"]["F-DEMO"]["source"] = source
            plan = assemble.Assembler({"demo": fragment}, sample.BASE, sample.CASES, {}).build()
            self.assertEqual(plan["facts"]["F-DEMO"]["source"], wanted)
            self.assertEqual(fragment["facts"]["F-DEMO"]["source"], source, "the fragment itself does not change")

    def test_only_the_first_task_starts_without_a_gitignore(self):
        def proof(key):
            fragment = sample.fragment()
            fragment["tasks"][0]["key"] = key
            for task in fragment["tasks"]:
                task["deps"] = [key if dep == "foundation.gate" else dep for dep in task["deps"]]
            plan = assemble.Assembler({"demo": fragment}, sample.BASE, sample.CASES, {}).build()
            return [plan["tasks"][i]["atoms"][0]["proof"]["cmd"] for i in ("T001", "T002")]
        plain = "cat target/blueprint/{0}/entry.txt && git status --porcelain"
        self.assertEqual(proof("foundation.gate"), [plain.format("T001"), plain.format("T002")])
        self.assertEqual(proof("foundation.workspace"), [plain.format("T001") + " -- . ':!target' ':!.gitignore'", plain.format("T002")])


class Links(unittest.TestCase):
    """What the assembler adds from base.json: owners and mocks."""

    def plan(self, change, **more):
        fragment = sample.fragment()
        change({task["key"]: task for task in fragment["tasks"]})
        return assemble.Assembler({"demo": fragment}, {**sample.BASE, **more}, sample.CASES, {}).build()

    def test_every_task_has_one_owner(self):
        agents = [{"id": "platform", "role": "BE"}, {"id": "module-builder", "role": "BE"}, {"id": "parity-auditor", "role": "QA"}]
        plan = self.plan(lambda tasks: None, agents=agents)
        self.assertEqual({agent["id"]: agent["owns"] for agent in plan["agents"]},
                         {"platform": ["T001", "T005"], "module-builder": ["T002", "T003"], "parity-auditor": ["T004"]})

    def test_mocks_come_from_the_list_or_from_the_switch(self):
        def change(tasks):
            tasks["demo.rules"]["mocks"] = ["M01"]
            tasks["demo.schema"]["atoms"][1]["do"] = ["Read PROVIDER_MAIL."]
        mocks = [["M01", "Pay", "", "", "PROVIDER_PAY=fake"], ["M02", "Mail", "", "", "PROVIDER_MAIL=fake"]]
        tasks = self.plan(change, mocks=mocks)["tasks"]
        self.assertEqual([tasks[i]["mocks"] for i in ("T001", "T002", "T003")], [[], ["M02"], ["M01"]])


class Names(unittest.TestCase):
    def test_slug(self):
        self.assertEqual(assemble.slug("Order #%s: señal ${x} → OK"), "order_senal_ok")
        self.assertEqual(assemble.slug("404 on nothing"), "case_404_on_nothing")
        self.assertEqual(assemble.slug("%s"), "case")
        self.assertLessEqual(len(assemble.slug("word " * 80)), assemble.MAX_NAME)

    def test_names_are_unique_in_a_file(self):
        case, used = {"describe": ["a"], "title": "b"}, set()
        self.assertEqual([assemble.rust_name(case, used) for _ in range(3)], ["a_b", "a_b_2", "a_b_3"])

    def test_rust_files(self):
        self.assertEqual(assemble.test_file_name("test/unit/x.test.ts"), "unit_x.rs")
        self.assertEqual(assemble.test_file_name("packages/service-kit/test/auth/guards.test.ts"), "auth_guards.rs")
        self.assertEqual(assemble.rust_file_of("test/a.test.ts", ["m/tests/"]), "m/tests/a.rs")
        self.assertEqual(assemble.rust_file_of("test/a.test.ts", ["m/tests/b.rs", "m/tests/a.rs"]), "m/tests/a.rs")
        self.assertEqual(assemble.rust_file_of("test/a.test.ts", ["Makefile"]), "Makefile")

    def test_contract_files(self):
        self.assertEqual(assemble.test_file_name("test/contract/sms.contract.test.ts"), "contract_sms.rs")
        self.assertEqual(assemble.test_file_name("test/mail-contract.test.ts"), "mail_contract.rs")
        self.assertEqual(assemble.test_file_name("test/contract/claude.contract.test.ts"), "contract_text_provider.rs")

    def test_a_stub_in_src_is_never_the_test_file(self):
        self.assertEqual(assemble.rust_file_of("test/a.test.ts", ["m/tests/", "m/src/a.rs"]), "m/tests/a.rs")
        self.assertEqual(assemble.rust_file_of("test/a.test.ts", ["m/tests/other.rs", "m/src/a.rs"]), "m/tests/other.rs")


class Numbers(unittest.TestCase):
    def test_a_number_never_changes(self):
        tasks = assemble.order_tasks(sample.fragment()["tasks"])
        saved = assemble.give_numbers(tasks, {})
        before = json.dumps(saved["demo.rules"])
        new = sample.task("demo.early", "P01", ["demo.schema"], sample.pair("early", "unit", "modules/demo/tests/e.rs"))
        saved = assemble.give_numbers([new, *tasks], saved)
        self.assertEqual(json.dumps(saved["demo.rules"]), before)
        self.assertEqual(saved["demo.early"]["id"], "T006")

    def test_order(self):
        tasks = sample.fragment()["tasks"]
        keys = [task["key"] for task in assemble.order_tasks(tasks[::-1])]
        self.assertEqual(keys, ["foundation.gate", "demo.schema", "demo.rules", "demo.parity", "whole.journeys"])


class Plan(unittest.TestCase):
    def setUp(self):
        self.assembler = assemble.Assembler({"demo": sample.fragment()}, sample.BASE, sample.CASES, {})
        self.plan = self.assembler.build()
        self.rules = self.plan["tasks"]["T003"]

    def test_atoms_get_numbers_and_standard_atoms(self):
        self.assertEqual([a["id"] for a in self.rules["atoms"]], [f"T003.A0{n}" for n in range(1, 7)])
        self.assertEqual([a["block"] for a in self.rules["atoms"]], [0, 6, 6, 7, 10, 12])
        self.assertEqual(self.rules["atoms"][0]["after"], ["T002"])
        self.assertEqual(self.rules["atoms"][1]["after"], ["T003.A01"])
        self.assertEqual(self.rules["atoms"][4]["after"], ["T003.A04"])

    def test_every_test_is_turned_green_once(self):
        names = [test[0] for test_set in self.plan["testSets"].values() for test in test_set["tests"]]
        green = [name for task in self.plan["tasks"].values() for atom in task["atoms"] for name in atom["turnsGreen"]]
        self.assertEqual(sorted(names), sorted(green))
        self.assertIn("demo::rules::rules_keeps_rule_1", names)

    def test_layers_count_the_journey_for_its_module(self):
        layers = self.plan["layers"]["demo"]
        self.assertEqual(list(layers), ["unit", "integration", "smoke", "e2e"])
        self.assertEqual(layers["integration"], {"T002.A03": 1, "T003.A04": 2})
        self.assertEqual(layers["e2e"], {"T005.A03": 1})

    def test_risks_name_task_numbers(self):
        self.assertEqual(self.plan["risks"][0][6], ["T003"])

    def test_ledger(self):
        rows = {row["id"]: row for row in self.assembler.ledger()}
        self.assertEqual([rows[f"demo/test/rules.test.ts#{n}"]["state"] for n in (1, 2, 3)], ["same", "adapted", "retired"])
        first = rows["demo/test/rules.test.ts#1"]
        self.assertEqual((first["task"], first["atom"], first["rust_file"], first["rust_test"]),
                         ("T003", "T003.A04", "modules/demo/tests/rules.rs", "rules_keeps_rule_1"))


class Commands(unittest.TestCase):
    def setUp(self):
        self.folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        (self.folder / "fragments").mkdir()
        self.write("demo", sample.fragment())
        self.write("base", sample.BASE)
        for name in ("inventory", "BRIEF.md"):
            (self.folder / name).touch()
        for name, value in (("BLUEPRINT", self.folder), ("FRAGMENTS", self.folder / "fragments"),
                            ("INVENTORY", self.folder / "inventory"), ("BRIEF", self.folder / "BRIEF.md")):
            self.enterContext(mock.patch.object(assemble, name, value))
        self.enterContext(mock.patch.object(assemble, "load_inventory", lambda: sample.CASES))
        self.enterContext(mock.patch.object(assemble, "fragment_names", lambda: ["demo"]))
        self.enterContext(mock.patch.object(
            assemble, "load_fragments", lambda names: {n: json.loads((self.folder / f"fragments/{n}.json").read_text()) for n in names}))

    def write(self, name, value):
        (self.folder / f"fragments/{name}.json").write_text(json.dumps(value))

    def run_main(self, *arguments):
        with contextlib.redirect_stdout(io.StringIO()) as output:
            code = assemble.main(list(arguments))
        return code, output.getvalue()

    def test_writes_the_plan(self):
        code, output = self.run_main()
        self.assertEqual(code, 0, output)
        self.assertIn("4 cases: 2 same, 1 adapted, 1 retired, 0 missing", output)
        for name in ("plan.json", "ledger.csv", "task-ids.json"):
            self.assertTrue((self.folder / name).exists())

    def test_an_error_stops_it_but_a_draft_is_written(self):
        fragment = sample.fragment()
        fragment["retired"] = []
        self.write("demo", fragment)
        code, output = self.run_main()
        self.assertEqual(code, 1)
        self.assertIn("ERROR cases: demo/test/rules.test.ts#3 is in no atom and not retired", output)
        self.assertFalse((self.folder / "plan.json").exists())
        code, output = self.run_main("--draft", str(self.folder / "draft"))
        self.assertIn("1 missing", output)
        self.assertTrue((self.folder / "draft/plan.json").exists())

    def test_a_lost_module_stops_it(self):
        fragment = sample.fragment()
        fragment["tasks"] = [task for task in fragment["tasks"] if not task["key"].startswith("demo.")]
        fragment["retired"] = fragment["adapted"] = []
        self.write("demo", fragment)
        code, output = self.run_main()
        self.assertEqual(code, 1)
        self.assertIn("ERROR modules | demo: has 4 original cases, but no task covers them", output)

    def test_prints_the_numbers_of_every_module(self):
        output = self.run_main()[1]
        self.assertRegex(output, r"module +tasks +atoms +cases +ported +retired +open")
        self.assertRegex(output, r"demo +3 +7 +4 +3 +1 +0")
        self.assertRegex(output, r"foundation +1 +2 +0 +0 +0 +0")

    def test_without_the_working_files(self):
        (self.folder / "BRIEF.md").unlink()
        for arguments in ((), ("--fragment", "demo")):
            self.assertEqual(self.run_main(*arguments), (1, "The working files of the plan are not in this repository: BRIEF.md. "
                                                            "See blueprint/README.md.\n"))

    def test_every_atom_counts_once(self):
        output = self.run_main()[1]
        plan = json.loads((self.folder / "plan.json").read_text())
        ids = [atom["id"] for task in plan["tasks"].values() for atom in task["atoms"]]
        self.assertEqual(len(ids), len(set(ids)))
        self.assertEqual(plan["counts"], {"written": 11, "standard": 15})
        self.assertEqual(len(ids), 26)
        self.assertIn("5 tasks, 26 atoms (11 of the fragments and 3 for each task: entry, audit, close)", output)
        self.assertNotIn("more than one row", output)

    def test_the_table_says_which_atoms_it_shows_twice(self):
        cases = {**sample.CASES, "shop/test/a.test.ts#1": {**sample.CASES["demo/test/rules.test.ts#1"], "id": "shop/test/a.test.ts#1", "file": "test/a.test.ts"}}
        fragment = sample.fragment()
        fragment["tasks"][2]["atoms"][0]["ports"].append("shop/test/a.test.ts")
        fragment["tasks"][2]["atoms"][2]["greens"].append("shop/test/a.test.ts")
        self.write("demo", fragment)
        with mock.patch.object(assemble, "load_inventory", lambda: cases):
            output = self.run_main()[1]
        self.assertRegex(output, r"demo +3 +7 ")
        self.assertRegex(output, r"shop +1 +3 ")
        self.assertIn("1 tasks with 3 atoms port cases of several suites and are in more than one row", output)

    def test_the_plan_holds_the_run_times(self):
        self.run_main()
        goals = json.loads((self.folder / "plan.json").read_text())["timing"]
        self.assertEqual([goal["until"] for goal in goals], ["P07", "P09"])
        self.assertEqual(goals[0]["chain"], {"hours": 5, "tasks": ["T001", "T002", "T003", "T004", "T005"]})

    def test_one_fragment(self):
        self.assertEqual(self.run_main("--fragment", "demo")[0], 0)
        self.assertEqual(self.run_main("--fragment", "none")[0], 1)

    def test_broken_json(self):
        (self.folder / "fragments/demo.json").write_text("{")
        code, output = self.run_main()
        self.assertEqual(code, 1)
        self.assertIn("error:", output)


if __name__ == "__main__":
    unittest.main()
