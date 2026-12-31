"""Paths and small helpers that every blueprint tool shares."""

import csv
import json
import os
from pathlib import Path

BLUEPRINT = Path(__file__).resolve().parents[1]
FRAGMENTS = BLUEPRINT / "fragments"
INVENTORY = BLUEPRINT / "inventory"
BRIEF = BLUEPRINT / "BRIEF.md"  # the rules for the authors
PINS = BLUEPRINT / "sources.txt"  # the commit of every original repository
PLAN = BLUEPRINT / "plan.json"
LEDGER = BLUEPRINT / "ledger.csv"
ISSUE_MAP = BLUEPRINT / "issue-map.json"  # {"T001": 1}: the GitHub issue of every task
STATE = BLUEPRINT / "progress" / "state.json"
LEAN_LABEL = "Local lean checks, not committed"
OUT_OF_SCOPE = {"public-pwa"}  # frontends stay as they are
REPOSITORY = "mizuthethird-arch/barpraza-server"


def missing_files(*paths):
    """One plain line about the working files that a public copy does not have, or an empty text."""
    missing = [path.name for path in paths if not path.exists()]
    return f"The working files of the plan are not in this repository: {', '.join(missing)}. See blueprint/README.md." if missing else ""


def sources_folder():
    """The folder that holds the read-only bp-* repositories: BP_SOURCES, or the link blueprint/sources."""
    return Path(os.environ.get("BP_SOURCES", BLUEPRINT / "sources"))


def read_json(path, default=None):
    path = Path(path)
    if default is not None and not path.exists():
        return default
    return json.loads(path.read_text(encoding="utf-8"))


def write_json(path, data, indent=1):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    separators = None if indent else (",", ":")
    text = json.dumps(data, ensure_ascii=False, indent=indent, separators=separators)
    path.write_text(text + "\n", encoding="utf-8")


def load_inventory(folder=INVENTORY):
    """Every original case the monolith must prove, by id, in service and file order."""
    cases = {}
    for path in sorted(Path(folder).glob("*.json")):
        if path.stem not in OUT_OF_SCOPE | {"summary"}:
            for case in read_json(path):
                cases[case["id"]] = case
    return cases


def read_ledger(path=LEDGER):
    """One dictionary for every original test case."""
    with open(path, encoding="utf-8", newline="") as file:
        return list(csv.DictReader(file))
