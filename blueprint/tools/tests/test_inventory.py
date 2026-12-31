import contextlib
import io
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path[:0] = [str(Path(__file__).parents[1])]
import inventory  # noqa: E402

TRICKY = r"""
// it('commented out', () => {})
describe('refunds', () => {
  const pattern = /it\('no'/;
  it('refuses a "late" refund', () => { expect(`${it2('x')}`).toBe("describe('no')") })
  describe(`of ${kind}`, () => {
    test.skip('waits', () => {})
    it.each([[1, 2], [3, 4], [5, 6]])('adds %i and %i', (a, b) => {})
  })
})
for (const role of roles) { it(`allows ${role}`, () => {}) }
beforeEach(() => {})
"""


class Cases(unittest.TestCase):
    def test_reads_titles_groups_and_tables(self):
        cases = inventory.cases_in(TRICKY)
        self.assertEqual([(c["title"], c["describe"], c["table"], c["rows"]) for c in cases], [
            ('refuses a "late" refund', ["refunds"], False, None),
            ("waits", ["refunds", "of ${kind}"], False, None),
            ("adds %i and %i", ["refunds", "of ${kind}"], True, 3),
            ("allows ${role}", [], True, None)])

    def test_masking_keeps_every_position(self):
        masked = inventory.mask(TRICKY)
        self.assertEqual(len(masked), len(TRICKY))
        self.assertNotIn("commented out", masked)

    def test_table_as_template(self):
        cases = inventory.cases_in("it.each`\n a | b\n ${1} | ${2}\n ${3} | ${4}\n`('row $a', () => {})")
        self.assertEqual([(c["title"], c["rows"]) for c in cases], [("row $a", 2)])


class Repositories(unittest.TestCase):
    def setUp(self):
        self.folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        repository = self.folder / "sources/bp-demo"
        (repository / "test").mkdir(parents=True)
        (repository / "test/a.test.ts").write_text("it('one', () => {})\nit('two', () => {})\n")
        (repository / "test/empty.test.ts").write_text("export {}\n")
        (repository / "test/contract.ts").write_text(
            "export function storageContract(name: string) {\n  describe(`${name} store`, () => { it('keeps a file', () => {}) })\n}\n")
        (repository / "test/store.test.ts").write_text(
            "import { storageContract } from './contract'\nstorageContract('memory')\nstorageContract('disk')\n")
        git = ["git", "-C", str(repository), "-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"]
        subprocess.run([*git, "init", "-q"], check=True)
        subprocess.run([*git, "add", "."], check=True)
        subprocess.run([*git, "commit", "-qm", "x"], check=True)
        self.commit = inventory.current_commit(repository)

    def run_main(self, pins):
        with contextlib.redirect_stdout(io.StringIO()) as output, \
                mock.patch.object(inventory, "read_pins", lambda: pins), \
                mock.patch.object(inventory, "PINS", self.folder), \
                mock.patch.object(inventory, "INVENTORY", self.folder / "out"), \
                mock.patch.object(inventory, "sources_folder", lambda: self.folder / "sources"):
            return inventory.main(), output.getvalue()

    def test_writes_the_inventory(self):
        code, output = self.run_main({"bp-demo": self.commit})
        self.assertEqual(code, 0)
        self.assertIn("warning: no case found in demo/test/empty.test.ts", output)
        cases = json.loads((self.folder / "out/demo.json").read_text())
        self.assertEqual([c["id"] for c in cases], ["demo/test/a.test.ts#1", "demo/test/a.test.ts#2",
                                                   "demo/test/store.test.ts#1", "demo/test/store.test.ts#2"])
        self.assertEqual([c["describe"] for c in cases[2:]], [["memory store"], ["disk store"]])
        self.assertEqual(cases[2]["helper"], "test/contract.ts")
        self.assertEqual(json.loads((self.folder / "out/summary.json").read_text())["total"], 4)

    def test_refuses_another_commit(self):
        code, output = self.run_main({"bp-demo": "0" * 40, "bp-gone": "1" * 40})
        self.assertEqual(code, 1)
        self.assertIn("bp-demo is not at its pinned commit", output)
        self.assertIn("bp-gone is missing", output)
        self.assertFalse((self.folder / "out").exists())

    def test_without_the_working_files(self):
        with contextlib.redirect_stdout(io.StringIO()) as output, mock.patch.object(inventory, "PINS", self.folder / "sources.txt"):
            self.assertEqual(inventory.main(), 1)
        self.assertEqual(output.getvalue(), "The working files of the plan are not in this repository: sources.txt. See blueprint/README.md.\n")

    def test_reads_the_pins(self):
        path = self.folder / "sources.txt"
        path.write_text("bp-demo dev abc\n\n")
        self.assertEqual(inventory.read_pins(path), {"bp-demo": "abc"})


if __name__ == "__main__":
    unittest.main()
