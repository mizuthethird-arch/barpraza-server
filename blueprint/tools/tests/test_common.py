import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path[:0] = [str(Path(__file__).parents[1])]
import common  # noqa: E402


class Sources(unittest.TestCase):
    def test_the_variable_wins_over_the_link(self):
        with mock.patch.dict(os.environ, BP_SOURCES="/somewhere"):
            self.assertEqual(common.sources_folder(), Path("/somewhere"))

    def test_without_the_variable_it_is_the_link_beside_the_plan(self):
        with mock.patch.dict(os.environ):
            os.environ.pop("BP_SOURCES", None)
            self.assertEqual(common.sources_folder(), common.BLUEPRINT / "sources")


class WorkingFiles(unittest.TestCase):
    def test_says_in_one_line_what_is_missing(self):
        folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        (folder / "here.txt").write_text("")
        self.assertEqual(common.missing_files(folder / "here.txt"), "")
        message = common.missing_files(folder / "here.txt", folder / "fragments", folder / "BRIEF.md")
        self.assertEqual(message, "The working files of the plan are not in this repository: fragments, BRIEF.md. "
                                  "See blueprint/README.md.")


if __name__ == "__main__":
    unittest.main()
