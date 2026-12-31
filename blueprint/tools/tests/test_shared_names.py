import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path[:0] = [str(Path(__file__).parents[1]), str(Path(__file__).parent)]
import fragments  # noqa: E402
import sample  # noqa: E402
from fragments import Checker  # noqa: E402
from shared_names import binding_names, is_built, names_built, shared_names, wrong_names  # noqa: E402


class Names(unittest.TestCase):
    def test_every_wrong_name_is_found(self):
        for text in ("app/src/wiring/venue.rs", "call testkit::smoke::spawn()", "outbox::enqueue(tx, ..)", "audit::write(tx)",
                     "idempotent(pool, scope, handler)"):
            self.assertEqual(len(wrong_names(text)), 1, text)
        for text in ("app/src/modules/venue.rs", "testkit::binary::start()", "create_outbox(producer, venue_id).enqueue(tx, type, data)",
                     "create_audit(outbox).write(tx, entry)", "idempotent(pool, scope, key, body, work)"):
            self.assertEqual(wrong_names(text), [], text)

    def test_reads_names_and_groups(self):
        self.assertEqual(shared_names("use kernel::http::{refuse, csrf}; testkit::binary::start() and kernel::{Clock}"),
                         {"kernel::http::refuse", "kernel::http::csrf", "testkit::binary::start", "kernel::Clock"})

    def test_what_counts_as_built(self):
        built = names_built(["kernel::clock::Clock", "crates/kernel/src/http/csrf.rs", "crates/testkit/src/lib.rs"])
        for name in ("kernel::clock::Clock", "kernel::clock", "kernel::Clock", "kernel::Clock::now", "kernel::http::csrf"):
            self.assertTrue(is_built(name, built), name)
        for name in ("kernel::time::Clock", "kernel::http::csrf::check", "testkit::db"):
            self.assertFalse(is_built(name, built), name)

    def test_reads_the_brief(self):
        path = Path(self.enterContext(tempfile.TemporaryDirectory())) / "BRIEF.md"
        self.assertEqual(binding_names(path), set(), "a public copy has no brief")
        path.write_text("## 2\n### Binding names of shared code\n- `kernel::error::AppError`\n\n## 3\n`kernel::other::Name`\n")
        self.assertEqual(binding_names(path), {"kernel::error::AppError"})
        path.write_text("## 2\n")
        self.assertRaises(ValueError, binding_names, path)


class InFragments(unittest.TestCase):
    def check(self, change):
        fragment = sample.fragment()
        change(fragment, {task["key"]: task for task in fragment["tasks"]})
        checker = Checker({"demo": fragment}, sample.BASE, sample.CASES)
        checker.run()
        return checker

    def setUp(self):
        names = {"kernel::clock::Clock", "kernel::flags::Flags"}
        self.enterContext(mock.patch.object(fragments, "binding_names", lambda: names))

    def test_a_wrong_name_is_an_error_with_its_place(self):
        def change(fragment, tasks):
            tasks["demo.rules"]["atoms"][2]["do"] = ["Call outbox::enqueue(tx)."]
            fragment["facts"]["F-DEMO"]["text"] = "Wiring is in app/src/wiring/demo.rs."
        errors = "\n".join(self.check(change).errors)
        self.assertIn("demo | demo.rules | a3: 'outbox::enqueue(' is a wrong name", errors)
        self.assertIn("demo | facts | F-DEMO: 'app/src/wiring/' is a wrong name", errors)

    def test_a_name_nobody_builds_is_a_warning(self):
        def change(fragment, tasks):
            fragment["facts"]["F-DEMO"]["text"] = "kernel::Clock gives the time."  # a P00 atom lists this fact
            tasks["foundation.gate"]["atoms"][1]["do"] = ["Write kernel::error::AppError."]
            tasks["demo.rules"]["atoms"][2]["do"] = ["Use kernel::AppError, kernel::Clock and kernel::money::Cents."]
        checker = self.check(change)
        self.assertEqual(checker.errors, [])
        self.assertIn("P00: no atom or fact mentions these names of BRIEF.md: kernel::flags::Flags", checker.warnings)
        self.assertEqual([w for w in checker.warnings if "uses" in w],
                         ["demo | demo.rules | a3: uses kernel::money::Cents, which neither BRIEF.md nor P00 has"])


if __name__ == "__main__":
    unittest.main()
