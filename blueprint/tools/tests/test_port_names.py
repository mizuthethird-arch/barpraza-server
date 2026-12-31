import sys
import unittest
from pathlib import Path

sys.path[:0] = [str(Path(__file__).parents[1]), str(Path(__file__).parent)]
import sample  # noqa: E402
from fragments import Checker  # noqa: E402
from port_names import closest, named_methods, port_methods  # noqa: E402


class Reading(unittest.TestCase):
    def test_every_way_to_write_a_method(self):
        for text, methods in {
            "calls VenuePort::rules within 2 s": {"rules"},
            "contracts::ports::venue::VenuePort::find_table(id) -> Option<Table>": {"find_table"},
            "VenuePort::{rules, find_table(id)} answer": {"rules", "find_table"},
            "VenuePort::cancel(id, reason) and set_status(id, to) for ops": {"cancel", "set_status"},
            "VenuePort: rules() -> Rules, find_table(id) -> Table. Called by ordering.": {"rules", "find_table"},
            "VenuePort::rules(), flattens the list and saves it": {"rules"},
        }.items():
            self.assertEqual(port_methods(text), {("VenuePort", method) for method in methods}, text)

    def test_a_list_ends_at_the_next_port_or_sentence_about_calls(self):
        self.assertEqual(port_methods("venue::VenuePort: rules(). catalog::CatalogPort: menu(locale), product(id)"),
                         {("VenuePort", "rules"), ("CatalogPort", "menu"), ("CatalogPort", "product")})
        self.assertEqual(port_methods("VenuePort: rules(). It calls total(id) of CatalogPort::menu()"),
                         {("VenuePort", "rules"), ("CatalogPort", "menu")})

    def test_a_definition_in_sentences(self):
        text = "VenuePort has two methods. rules() -> Rules, for ordering. find_table(id: &str) -> Table {a, b}. It uses now() twice."
        self.assertEqual(port_methods(text), {("VenuePort", "rules"), ("VenuePort", "find_table")})
        self.assertEqual(port_methods("Read VenuePort::rules, then quote(x) -> Quote."), {("VenuePort", "rules")})

    def test_what_the_offering_module_names(self):
        for text, names in {
            "More of VenuePort. sell(card) -> (), Refused(code). CatalogPort: menu()": {"sell"},
            "ports/venue_port.rs implements find_table for others.": {"find_table"},
            "customer_data in ports/customer_data.rs reads one customer.": {"customer_data"},
            "Stubs: find_table(pool, id).": set(),
            "VenuePort gives the rules.": set(),
        }.items():
            self.assertLessEqual(names, named_methods(text, "VenuePort"), text)
            if not names:
                self.assertEqual(named_methods(text, "VenuePort"), names, text)
        self.assertNotIn("menu", named_methods("More of VenuePort. sell(card). CatalogPort: menu()", "VenuePort"))

    def test_words_are_not_methods(self):
        self.assertEqual(port_methods("Fake VenuePort: a rule, an error. Offer VenuePort to ordering. VenuePort with rules, tables."), set())

    def test_the_closest_name(self):
        self.assertEqual(closest("send_mesage", {"send_message", "customer_data"}), "send_message")
        self.assertEqual(closest("zzz", {"rules", "find_table"}), "find_table, rules")
        self.assertEqual(closest("zzz", set()), "none, it names no method")


class InFragments(unittest.TestCase):
    """demo offers DemoPort; the module other calls it; P00 writes the trait."""

    def setUp(self):
        self.callee, self.p00 = sample.fragment(), "DemoPort: rules(), find_table(id)."
        self.tasks = {task["key"]: task for task in self.callee["tasks"]}
        self.tasks["demo.rules"]["atoms"][2]["do"] = ["Offer DemoPort::rules() and find_table(id)."]
        self.call = "Call DemoPort::rules."

    def checker(self, whole=True, name="caller"):
        self.tasks["foundation.gate"]["atoms"][1]["do"] = [self.p00]
        caller = {"tasks": [sample.task("other.schema", "P01", ["foundation.gate"],
                                        [sample.atom("a1", "builder", [], "modules/other/src/lib.rs", do=[self.call])])]}
        everything = {"demo": self.callee, "caller": caller}
        checker = Checker(everything if whole else {name: everything[name]}, sample.BASE, sample.CASES, whole=whole, known=everything)
        checker.run()
        return checker

    def ports(self, lines):
        return [line for line in lines if line.startswith("ports |")]

    def test_a_name_that_all_three_use(self):
        checker = self.checker()
        self.assertEqual(self.ports(checker.errors + checker.warnings), [])

    def test_a_caller_with_another_name(self):
        self.call = "Call DemoPort::find_tables(id)."
        found = self.ports(self.checker().errors)
        self.assertEqual(found, ["ports | DemoPort::find_tables: demo does not name it, closest is find_table; used by other.schema a1"])

    def test_one_fragment_gives_a_warning_to_caller_and_callee(self):
        self.call = "Call DemoPort::find_tables(id)."
        for name in ("caller", "demo"):
            checker = self.checker(whole=False, name=name)
            self.assertEqual(self.ports(checker.errors), [])
            self.assertEqual(len(self.ports(checker.warnings)), 1, name)

    def test_p00_must_have_the_name_in_the_full_run_only(self):
        self.p00 = "DemoPort: rules()."
        self.assertEqual(self.ports(self.checker().errors),
                         ["ports | DemoPort::find_table: P00 does not name it, closest is rules; used by demo.rules a3"])
        checker = self.checker(whole=False)
        self.assertEqual(self.ports(checker.errors + checker.warnings), [])

    def test_p00_must_not_invent_a_name(self):
        self.p00 = "DemoPort: rules(), find_table(id), forgotten()."
        self.assertEqual(self.ports(self.checker().errors),
                         ["ports | DemoPort::forgotten: demo does not name it, closest is find_table, rules; used by foundation.gate a2"])

    def test_a_fact_counts_for_the_module_that_lists_it(self):
        self.tasks["demo.rules"]["atoms"][2]["do"] = ["Offer the port."]
        self.callee["facts"]["F-DEMO-PORT"] = {**self.callee["facts"]["F-DEMO"], "text": "DemoPort: rules(), find_table(id)."}
        self.assertEqual(len(self.ports(self.checker().errors)), 2)
        self.tasks["demo.rules"]["atoms"][2]["facts"] = ["F-DEMO-PORT"]
        self.assertEqual(self.ports(self.checker().errors), [])

    def test_an_atom_that_writes_the_port_file_names_its_methods(self):
        atom = self.tasks["demo.rules"]["atoms"][2]
        atom.update(do=["rules reads the row.", "find_table runs one select."], write=["modules/demo/src/ports/demo_port.rs"])
        self.assertEqual([line.split(":")[2] for line in self.ports(self.checker().errors)], ["rules"])  # one plain word is no name

    def test_a_module_without_tasks_and_a_private_port(self):
        self.call = "Call ShopPort::buy(id) and LocalPort::go()."
        base = dict(sample.CASES)
        base["shop/test/a.test.ts#1"] = {**sample.CASES["demo/test/rules.test.ts#1"], "id": "shop/test/a.test.ts#1"}
        original, sample.CASES = sample.CASES, base
        self.addCleanup(setattr, sample, "CASES", original)
        checker = self.checker()
        self.assertEqual(self.ports(checker.errors), [])
        self.assertEqual(self.ports(checker.warnings), ["ports | ShopPort: shop has no task yet, so these names are not checked: buy"])


if __name__ == "__main__":
    unittest.main()
