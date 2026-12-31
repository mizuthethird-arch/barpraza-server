import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path[:0] = [str(Path(__file__).parents[1]), str(Path(__file__).parent)]
import fragments  # noqa: E402
import sample  # noqa: E402


def errors_of(fragment, whole=True, base=sample.BASE):
    return fragments.Checker({"demo": fragment}, base, sample.CASES, whole=whole).run()


class References(unittest.TestCase):
    def test_reads_numbers_and_ranges(self):
        self.assertEqual(fragments.parse_reference("a/b.test.ts#1-3,7"), ("a/b.test.ts", [1, 2, 3, 7]))
        self.assertEqual(fragments.parse_reference("a/b.test.ts"), ("a/b.test.ts", None))

    def test_refuses_what_does_not_exist(self):
        files = fragments.group_by_file(sample.CASES)
        for reference in ("demo/test/rules.test.ts#9", "demo/test/none.test.ts", "demo/test/rules.test.ts#x"):
            with self.subTest(reference), self.assertRaises(ValueError):
                fragments.expand(reference, files)

    def test_writes_ranges(self):
        self.assertEqual(fragments.ranges([3, 1, 2, 7]), "1-3,7")


class Rules(unittest.TestCase):
    def setUp(self):
        self.fragment = sample.fragment()
        self.tasks = {task["key"]: task for task in self.fragment["tasks"]}
        self.rules = self.tasks["demo.rules"]

    def assert_error(self, words, **options):
        found = errors_of(self.fragment, **options)
        self.assertTrue(any(words in error for error in found), f"'{words}' not in {found}")

    def test_a_valid_fragment_has_no_error(self):
        self.assertEqual(errors_of(self.fragment), [])

    def test_the_layer_of_a_case(self):
        for case_id, layer, wanted in (("ops/test/unit/a.test.ts#1", None, "unit"), ("ops/test/csv.test.ts#1", None, "integration"),
                                       ("ops/test/csv.test.ts#1", "unit", "unit"), ("ops/test/csv.test.ts#1", "security", "integration"),
                                       ("ops/test/contract/sms.contract.test.ts#1", "unit", "integration"),
                                       ("ops/test/e2e/a.test.ts#1", "unit", "e2e")):
            self.assertEqual(fragments.layer_of_case(case_id, {"layer": layer}), wanted, case_id)

    def test_builders_without_a_green_test_are_one_line(self):
        for n in ("a4", "a5"):
            self.rules["atoms"].append(sample.atom(n, "builder", ["a3"], f"modules/demo/src/{n}.rs"))
            self.rules["files"].append(f"modules/demo/src/{n}.rs")
        checker = fragments.Checker({"demo": self.fragment}, sample.BASE, sample.CASES)
        self.assertEqual(checker.run(), [])
        self.assertEqual([w for w in checker.warnings if "green" in w], ["demo | demo.rules: these builder atoms turn no test green: a4, a5"])

    def test_a_vendor_name_in_a_test_name(self):
        self.rules["atoms"][2]["proof"]["cmd"] = "cargo test --test contract_claude"
        self.assert_error("'contract_claude' is a wrong name, use contract_text_provider")

    def test_product_names_only_in_original_file_names(self):
        self.rules["atoms"][2]["do"] = ["Read test/contract/claude.contract.test.ts."]
        self.assertEqual(errors_of(self.fragment), [])
        self.rules["atoms"][2]["do"] = ["Written with Copilot."]
        self.assert_error("'Copilot' may not appear in a public file")

    def test_the_files_to_read(self):
        self.rules["reads"] = ["bp-demo/src/none.ts"]
        with tempfile.TemporaryDirectory() as folder, mock.patch.dict(os.environ, BP_SOURCES=folder):
            self.assert_error("reads 'bp-demo/src/none.ts', which does not exist")
        with mock.patch.dict(os.environ, BP_SOURCES="/none"):
            self.assertEqual(errors_of(self.fragment), [])

    def test_a_case_that_nobody_ports(self):
        self.rules["atoms"][0]["ports"] = self.rules["atoms"][2]["greens"] = ["demo/test/rules.test.ts#1"]
        self.fragment["adapted"] = []
        self.assert_error("demo/test/rules.test.ts#2 is in no atom and not retired")

    def test_a_case_that_is_ported_twice(self):
        self.rules["atoms"][1]["ports"].append("demo/test/rules.test.ts#1")
        self.assert_error("which a1 writes too")

    def test_a_case_that_is_ported_and_retired(self):
        self.fragment["retired"][0]["cases"] = "demo/test/rules.test.ts"
        self.assert_error("is also in an atom")

    def test_a_test_that_no_builder_turns_green(self):
        self.rules["atoms"][2]["greens"].pop()
        self.assert_error("no builder atom of this task turns demo/test/unit/sum.test.ts#1 green")

    def test_a_builder_before_its_tester(self):
        self.rules["atoms"][2]["after"] = ["a1"]
        self.assert_error("must come after a2")

    def test_a_builder_that_writes_a_test_file(self):
        self.rules["atoms"][2]["write"] = ["modules/demo/tests/rules.rs"]
        self.assert_error("only a tester atom may write it")

    def test_new_tests_need_a_layer_and_one_builder(self):
        atoms = self.tasks["demo.parity"]["atoms"]
        del atoms[0]["layer"]
        atoms[1]["greensNew"] = []
        self.assert_error("newTests need a 'layer'")
        self.assert_error("turns smoke_reads green")
        self.assert_error("has no smoke test")

    def test_a_module_without_unit_tests(self):
        self.rules["atoms"][1]["ports"] = []
        self.assert_error("has no unit test")

    def proofs(self):
        """A valid proofs task: statements, proof, graph entries, all in the ignored folder."""
        folder = "temp-data/lean/demo/"
        task = sample.task("demo.proofs", "P01", ["demo.schema"], [
            sample.atom("a1", "tester", [], folder + "Sum.lean", layer="proof", newTests=[["sum_is_kept", "parts add up"]]),
            sample.atom("a2", "builder", ["a1"], folder + "SumProof.lean", greensNew=["sum_is_kept"]),
            sample.atom("a3", "librarian", ["a2"], folder + "graph.md")])
        self.fragment["tasks"].append(task)
        self.tasks["demo.parity"]["deps"].append("demo.proofs")
        return task

    def test_local_lean_checks(self):
        task = self.proofs()
        self.assertEqual(errors_of(self.fragment), [])
        task["atoms"][2]["role"] = "writer"
        self.assert_error("must end with one librarian atom")
        task["atoms"][0]["write"].append("proofs/Sum.lean")
        self.assert_error("may write only under temp-data/lean/")
        self.rules["atoms"][0]["read"] = [["temp-data/lean/demo/Sum.lean", "all"]]
        self.assert_error("which is never committed")

    def test_a_lean_check_never_counts_as_a_committed_layer(self):
        self.proofs()
        self.tasks["demo.schema"]["atoms"][0].update(layer="lean", write=["temp-data/lean/demo/x.rs"])
        self.assert_error("only one of the two atoms is a lean atom")
        self.rules["atoms"][1]["ports"] = []
        self.assert_error("has no unit test")

    def test_every_module_needs_a_journey(self):
        self.tasks["whole.journeys"]["atoms"][0]["modules"] = ["other"]
        self.assert_error("has no end to end journey")
        self.assertEqual(errors_of(self.fragment, whole=False), [])

    def test_module_order(self):
        self.tasks["demo.schema"]["deps"] = []
        self.rules["deps"] = ["foundation.gate"]
        self.tasks["demo.parity"]["deps"] = ["demo.schema"]
        for words in ("must depend only on foundation.gate", "does not wait for demo.schema", "missing demo.rules"):
            self.assert_error(words)

    def test_a_module_without_first_and_last_task(self):
        self.fragment["tasks"] = [self.rules]
        self.assert_error("demo.schema: is missing", whole=False)

    def test_a_task_of_another_module(self):
        self.rules["deps"].append("other.schema")
        self.assert_error("of another module")
        self.assert_error("which does not exist")

    def test_cycles(self):
        self.tasks["demo.schema"]["deps"] = ["demo.parity"]
        self.assert_error("cycle:")
        self.rules["atoms"][0]["after"] = ["a3"]
        self.assert_error("cycle: a1 > a3 > a1")

    def test_limits_of_an_atom(self):
        atom = self.rules["atoms"][2]
        atom.update(t="x" * 61, do=[], instead=[["only one"]], role="chef", block=1, write=["other/file.rs"], proof={})
        for words in ("61 characters", "'do' has 0 entries", "must be a pair", "role must be one of", "block must be"):
            self.assert_error(words)
        self.rules["files"] = ["modules/"]
        atom["instead"] = []
        self.assert_error("not in the files of the task")
        self.assert_error("proof needs")

    def test_unknown_names(self):
        self.rules.update(tables=["demo.none"], surf=["NONE"], e=7, risk="big", phase="P99", r="XX")
        self.rules["atoms"][0].update(facts=["F-NONE"], skills=["SK-NONE"], after=["zz"])
        for words in ("unknown table", "unknown interface", "e must be", "risk must be", "unknown phase", "r 'XX'",
                      "unknown fact", "unknown skill", "comes after 'zz'"):
            self.assert_error(words)

    def test_vague_words_and_leaks(self):
        self.rules["atoms"][0]["do"] = ["Handle errors properly."]
        self.rules["goal"] = "Generated with love."
        self.fragment["facts"]["F-DEMO"]["text"] = "The limit is TBD."
        for words in ("vague words 'Handle'", "may not appear in a public file", "open placeholder 'TBD'"):
            self.assert_error(words)

    def test_missing_fields(self):
        del self.rules["goal"]
        del self.tasks["demo.schema"]["atoms"][0]["read"]
        self.assert_error("'goal' must be a text")
        self.assert_error("'read' must be a list")

    def test_parallel_atoms_with_one_file(self):
        self.rules["atoms"][1].update(after=[], write=["modules/demo/tests/rules.rs"])
        self.assert_error("may run together with a2")

    def test_ids_defined_twice(self):
        both = {"one": self.fragment, "two": {"facts": self.fragment["facts"]}}
        found = fragments.Checker(both, sample.BASE, sample.CASES).run()
        self.assertTrue(any("'F-DEMO' is already defined in one" in error for error in found))

    def test_more_than_25_cases(self):
        cases = {f"demo/test/big.test.ts#{n}": {} for n in range(1, 30)}
        self.rules["atoms"][0]["ports"] = ["demo/test/big.test.ts"]
        found = fragments.Checker({"demo": self.fragment}, sample.BASE, cases).run()
        self.assertTrue(any("has 29 cases, 25 at most" in error for error in found))


if __name__ == "__main__":
    unittest.main()
