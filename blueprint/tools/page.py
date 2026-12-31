"""Build the blueprint page: python3 blueprint/tools/page.py [output folder]

Reads plan.json, ledger.csv, issue-map.json and progress/state.json. Writes site/index.html with
everything the overview needs, and the large lists beside it in site/data/, one record per line.
"""

import json
import sys
from collections import Counter, defaultdict
from pathlib import Path

import common
from fragments import LOCAL_LAYERS, MODULE_PHASES

PAGE = Path(__file__).parent / "page"
SCRIPTS = ["model", "prompts", "live", "core", "roadmap", "overview", "parity", "pipeline", "views-work",
           "views-build", "views-rules", "views-design", "boot"]
SEARCH = ("Live plan of the move from the Bar Praza microservices to one Rust program with a MySQL database. "
          "It shows the tasks and their atoms, what is done, what can start now and what is blocked. "
          "It lists every original test case with its Rust test, and the test layers of every module.")
# Long texts of an atom. The page loads them when somebody opens an atom.
ATOM_TEXTS = ["goal", "why", "read", "facts", "skills", "do", "write", "instead", "proof", "ports", "newTests",
              "greensNew"]


def count_parity(ledger):
    """{service: {same, adapted, retired}} for the numbers that must work before any file is loaded."""
    parity = {}
    for row in ledger:
        service = parity.setdefault(row["id"].split("/")[0], {"same": 0, "adapted": 0, "retired": 0})
        if row["state"] in service:
            service[row["state"]] += 1
    return parity


def green_cases(ledger):
    """{atom id: {service: [same, adapted]}}: the original cases an atom turns green."""
    greens = defaultdict(dict)
    for (atom, service, state), count in Counter((r["atom"], r["id"].split("/")[0], r["state"]) for r in ledger).items():
        if atom and state in ("same", "adapted"):
            greens[atom].setdefault(service, [0, 0])[0 if state == "same" else 1] = count
    return greens


def small_atom(atom, greens):
    """What the lists of the page show. The rest of the atom is in data/atoms.json."""
    small = {key: atom[key] for key in ("id", "t", "role", "block", "after", "facts", "needs", "risk")}
    if atom.get("layer"):
        small["layer"] = "lean" if atom["layer"] in LOCAL_LAYERS else atom["layer"]
    if atom["id"] in greens:
        small["greens"] = greens[atom["id"]]
    return small


def small_plan(plan, ledger, issues, state):
    greens = green_cases(ledger)
    left_out = {"facts", "skills", "testSets", "tasks", "adapters", "builder", "stepKinds"}
    page = {key: value for key, value in plan.items() if key not in left_out}
    page["tasks"] = {}
    for task_id, task in plan["tasks"].items():
        small = {key: value for key, value in task.items() if key not in ("about", "cases", "level", "phase", "lane")}
        small["atoms"] = [small_atom(atom, greens) for atom in task["atoms"]]
        page["tasks"][task_id] = small
    page["moduleNames"] = sorted({t["module"] for t in plan["tasks"].values() if t["phase"] in MODULE_PHASES})
    page["parity"] = count_parity(ledger)
    page["issues"], page["savedState"], page["repository"] = issues, state, common.REPOSITORY
    return page


def atom_texts(plan):
    records = []
    for task in plan["tasks"].values():
        for atom in task["atoms"]:
            texts = {key: atom[key] for key in ATOM_TEXTS if atom.get(key) is not None}
            if atom.get("greens"):
                texts["greenRefs"] = atom["greens"]
            records.append({"id": atom["id"], **texts})
    return records


def case_rows(ledger):
    return [[r["id"], r["title"], r["state"], r["atom"], r["rust_file"], r["rust_test"], r["layer"], r["note"]]
            for r in ledger]


def write_records(path, records):
    """A JSON list with one record per line, so a change shows as one changed line."""
    lines = ",\n".join(json.dumps(record, ensure_ascii=False, separators=(",", ":")) for record in records)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(f"[\n{lines}\n]\n", encoding="utf-8")


def html(page_data):
    # "<" is written as \u003c, so no text of the plan can close the script element.
    plan = json.dumps(page_data, ensure_ascii=False, separators=(",", ":")).replace("<", "\\u003c")
    parts = {
        "@@SEARCH@@": SEARCH,
        "@@STYLE@@": (PAGE / "style.css").read_text(encoding="utf-8").strip(),
        "@@SCRIPT@@": "\n".join((PAGE / f"{name}.js").read_text(encoding="utf-8").strip() for name in SCRIPTS),
        "@@PLAN@@": plan,
    }
    text = (PAGE / "page.html").read_text(encoding="utf-8")
    for mark, value in parts.items():
        text = text.replace(mark, value)
    return text


def build(source, output):
    """Build the page from the plan and ledger in `source`."""
    plan, ledger = common.read_json(source / "plan.json"), common.read_ledger(source / "ledger.csv")
    issues = common.read_json(source / "issue-map.json", {})
    state = common.read_json(source / "progress/state.json", {"updatedAt": "", "tasks": {}})
    page = small_plan(plan, ledger, issues, state)
    write_records(output / "data/atoms.json", atom_texts(plan))
    write_records(output / "data/cases.json", case_rows(ledger))
    common.write_json(output / "data/facts.json", {"facts": plan["facts"], "skills": plan["skills"]})
    (output / "index.html").write_text(html(page), encoding="utf-8")
    return page


def main(arguments):
    source = Path(arguments[0]) if arguments else common.BLUEPRINT
    if not (source / "plan.json").exists():
        print(f"error: {source / 'plan.json'} does not exist. Run assemble.py first.")
        return 1
    page = build(source, source / "site")
    atoms = sum(len(task["atoms"]) for task in page["tasks"].values())
    print(f"{source / 'site'}: {len(page['tasks'])} tasks, {atoms} atoms, {len(page['parity'])} services")
    for path in sorted((source / "site").rglob("*.*")):
        print(f"  {path.relative_to(source / 'site')}  {path.stat().st_size // 1024} KB")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
