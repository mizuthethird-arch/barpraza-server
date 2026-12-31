#!/usr/bin/env python3
"""Merge the fragments into plan.json and ledger.csv.

  assemble.py                     check all fragments and write the plan
  assemble.py --fragment money    check one fragment alone, write nothing
  assemble.py --draft <folder>    write the plan there, even when there are errors

plan.json has the template's shape. Atom ids are unique over the plan: T001.A01.
"""

import argparse
import csv
import heapq
import json
import re
import sys
import unicodedata
from pathlib import Path

from common import BLUEPRINT, BRIEF, FRAGMENTS, INVENTORY, load_inventory, missing_files, read_json, write_json
from fragments import (LAYERS, LOCAL_LAYERS, MODULE_PHASES, Checker, as_list, expand_all, fragment_names,
                       group_by_file, is_test_file, journey_modules, layer_of_case, load_fragments)
from schedule import timing

MAX_NAME = 110
FIRST_TASK = "foundation.workspace"  # it writes .gitignore, so target/ is not ignored before it
NEUTRAL_FILES = {"test/contract/claude.contract.test.ts": "contract_text_provider.rs"}  # no vendor name in our own files
RUST_WORDS = {"as", "async", "await", "break", "const", "continue", "crate", "else", "enum", "false", "fn", "for", "if",
              "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "static",
              "struct", "super", "trait", "true", "type", "unsafe", "use", "where", "while"}
LEDGER_COLUMNS = ["id", "title", "state", "task", "atom", "rust_file", "rust_test", "layer", "note"]


# ---------------------------------------------------------------- numbers that never change

def order_tasks(tasks):
    """Tasks by phase, and inside a phase after the tasks they depend on, else as written."""
    place = {task["key"]: i for i, task in enumerate(tasks)}
    phase = {task["key"]: task["phase"] for task in tasks}
    waiting = {t["key"]: {d for d in t["deps"] if d in place and phase[d] == t["phase"]} for t in tasks}
    ready = [(phase[key], place[key]) for key, deps in waiting.items() if not deps]
    heapq.heapify(ready)
    ordered = []
    while ready:
        _, i = heapq.heappop(ready)
        key = tasks[i]["key"]
        ordered.append(tasks[i])
        for other, deps in waiting.items():
            if key in deps:
                deps.remove(key)
                if not deps:
                    heapq.heappush(ready, (phase[other], place[other]))
    return ordered


def order_atoms(atoms):
    """Atoms after the atoms they wait for, else as written."""
    ordered, done = [], set()
    while len(ordered) < len(atoms):
        atom = next(a for a in atoms if a["id"] not in done and set(a["after"]) <= done)
        ordered.append(atom)
        done.add(atom["id"])
    return ordered


def give_numbers(tasks, saved):
    """Add numbers for new tasks and atoms to `saved`; a number once given stays."""
    for task in tasks:
        if task["key"] not in saved:
            used = [int(item["id"][1:]) for item in saved.values()]
            saved[task["key"]] = {"id": f"T{max(used, default=0) + 1:03}", "atoms": {}}
        atoms = saved[task["key"]]["atoms"]
        for name in ["entry", *(a["id"] for a in order_atoms(task["atoms"])), "audit", "close"]:
            if name not in atoms:
                atoms[name] = f"A{max((int(n[1:]) for n in atoms.values()), default=0) + 1:02}"
    return saved


# ---------------------------------------------------------------- Rust names

def slug(text):
    """A Rust function name made of the words of a title."""
    plain = unicodedata.normalize("NFKD", text).encode("ascii", "ignore").decode().lower()
    name = re.sub(r"[^a-z0-9]+", "_", re.sub(r"%[a-z]\b|\$\{[^}]*\}", " ", plain)).strip("_")
    if len(name) > MAX_NAME:
        name = name[:MAX_NAME].rsplit("_", 1)[0]
    if not name or name[0].isdigit() or name in RUST_WORDS:
        name = f"case_{name}".strip("_")
    return name


def rust_name(case, used):
    """Slug of the describe path and the title, unique in its file."""
    base = slug(" ".join([*case["describe"], case["title"]]))
    name, n = base, 2
    while name in used:
        name, n = f"{base}_{n}", n + 1
    used.add(name)
    return name


def test_file_name(file):
    """'test/unit/x.test.ts' -> 'unit_x.rs': the path below the test folder, joined with _."""
    if file in NEUTRAL_FILES:
        return NEUTRAL_FILES[file]
    path = re.sub(r"(\.contract)?\.(test|spec)\.\w+$", "", file)
    path = re.split(r"(?:^|/)(?:tests?|e2e|scripts)/", path, maxsplit=1)[-1]
    return re.sub(r"[^A-Za-z0-9]+", "_", path).lower() + ".rs"


def rust_file_of(file, writes):
    """The Rust file that holds the cases of an original file, chosen from what the atom writes."""
    wanted = test_file_name(file)
    rust = [w for w in writes if w.endswith(".rs") and is_test_file(w)]  # a stub under src/ holds no test
    exact = [w for w in rust if w.endswith("/" + wanted)]
    folders = [w for w in writes if w.endswith("/")]
    if rust:
        return (exact or rust)[0]
    return folders[0] + wanted if folders else writes[0]


def test_path(file):
    """'modules/payments/tests/refunds.rs' -> 'payments::refunds', the prefix that makes a name unique."""
    parts = re.sub(r"\.\w+$", "", file).split("/")
    return "::".join(p for p in parts if p not in ("modules", "crates", "tests", "src"))


# ---------------------------------------------------------------- standard atoms

def standard_atom(atom_id, block, role, title, goal, why, after, do, write, cmd, success, **more):
    return {"id": atom_id, "block": block, "role": role, "t": title, "goal": goal, "why": why, "after": after,
            "read": [], "facts": [], "skills": [], "do": do, "write": [write], "instead": [], "turnsGreen": [],
            "proof": {"cmd": cmd, "success": success}, "risk": "none", "research": "R0", "needs": "small", **more}


def entry_atom(atom_id, task, folder):
    deps = task["deps"]
    count = f"all {len(deps)} tasks before" if len(deps) > 3 else ", ".join(deps)
    do = [f"Check that the issues of {count} are closed. If one is open, answer FAIL with its id."] if deps else []
    do += ["Run: git status --porcelain. It must print nothing.",
           f"Create the branch {task['branch']} from the newest main.",
           f"Write the commit id you start from to {folder}entry.txt."]
    status = "git status --porcelain" + (" -- . ':!target' ':!.gitignore'" if task["key"] == FIRST_TASK else "")
    return standard_atom(atom_id, 0, "script", "Check that the start is clean",
                         "The task starts from a clean tree with every earlier task closed.",
                         "A fault that is already there must not be blamed on this task.", list(deps), do,
                         f"{folder}entry.txt", f"cat {folder}entry.txt && {status}", "A commit id and nothing else.")


def audit_atom(atom_id, after, task, folder):
    compare = ("Open each original case and its Rust test side by side. Title, input, status, body and rows must be equal."
               if task["cases"] else "For each line under Done when, run one command that would show it broken.")
    do = [compare,
          "Change one rule in the code by hand and run the tests. One must fail. Undo the change.",
          "Compare the test files with the commit that wrote them. The build commits must not touch them.",
          "Search the changed files for ignored tests, unwrap() on input, SQL built from text and secrets in logs.",
          f"Write one line for each check to {folder}audit.txt: what, command, result."]
    return standard_atom(atom_id, 10, "auditor", "Try to disprove that it is done",
                         "Either one command proves that the task is not finished, or it is done.",
                         "Whoever wrote the tests or the code does not judge them.", after, do, f"{folder}audit.txt",
                         task["demo"], "Every test passes and audit.txt names no open fault.", needs="large",
                         about=f"Done means: {task['dw']}")


def close_atom(atom_id, after, task_id, task, folder):
    do = [f"Run the demo command of the task: {task['demo']}. Nothing may be red, ignored or skipped.",
          f"Commit on {task['branch']} with a message that starts with {task_id}. Nothing under temp-data/ is committed.",
          f"Open a pull request to main that names {task_id} without a closing word, and merge it when its gates are green.",
          f"Tick this atom, then run: python3 blueprint/tools/sync.py complete {task_id}. It closes the issue and syncs the page."]
    if task["phase"] in MODULE_PHASES:
        do.insert(1, f"Run every unit, integration and smoke test of {task['module']}. All must be green.")
    return standard_atom(atom_id, 12, "script", "Commit, merge, close the issue, sync",
                         "The work is on main and the issue is closed, so the page ticks itself.",
                         "The next task starts from this commit.", after, do, f"{folder}close.txt",
                         f"git log -1 --format=%s | tee {folder}close.txt", task_id)


# ---------------------------------------------------------------- building the plan

def public_source(source):
    """The brief is not in the public repository, so a fact taken from it names the decision instead."""
    parts = ["Decision of the plan" if "BRIEF.md" in part else part.strip() for part in source.split(";")]
    return "; ".join(dict.fromkeys(parts))


class Assembler:
    """Turns checked fragments into the plan and the ledger."""

    def __init__(self, fragments, base, cases, saved):
        self.fragments, self.base, self.cases = fragments, base, cases
        self.files = group_by_file(cases)
        self.tasks = order_tasks([t for f in fragments.values() for t in f.get("tasks", [])])
        self.numbers = give_numbers(self.tasks, saved)
        self.test_sets = {}
        self.names = {}     # test file -> names used in it
        self.place_of = {}  # case id -> its task, atom, file, test and layer
        self.owners = {}    # full test name -> (layer, modules it counts for)
        self.layers = {t["key"].split(".")[0]: {} for t in self.tasks if t["phase"] in MODULE_PHASES}

    def number(self, key):
        return self.numbers[key]["id"]

    def build(self):
        merged = self.merge_blocks()
        tasks = {self.number(task["key"]): self.build_task(task) for task in self.tasks}
        phases = [{**phase, "tasks": self.task_lines(phase["id"])} for phase in self.base.get("phases", [])]
        agents = [{**agent, "owns": agent.get("owns") or self.owned_by(agent)} for agent in self.base.get("agents", [])]
        written = sum(len(task["atoms"]) for task in self.tasks)
        counts = {"written": written, "standard": sum(len(task["atoms"]) for task in tasks.values()) - written}
        return {**self.base, **merged, "agents": agents, "counts": counts, "timing": timing(self.timed_tasks(tasks)), "phases": phases, "testSets": self.test_sets, "tasks": tasks,
                "layers": {module: {layer: found[layer] for layer in LAYERS if layer in found}
                           for module, found in self.layers.items()}}

    def timed_tasks(self, tasks):
        return {self.number(task["key"]): {**tasks[self.number(task["key"])], "e": task["e"]} for task in self.tasks}

    def merge_blocks(self):
        """facts, skills, api, schema, modules and risks of base.json and all fragments together."""
        merged = {"facts": {}, "skills": {}, "schema": {}, "api": [], "modules": [], "risks": []}
        for source in [self.base, *self.fragments.values()]:
            merged["facts"].update(source.get("facts") or {})
            merged["skills"].update(source.get("skills") or {})
            merged["api"] += source.get("api") or []
            merged["modules"] += (source.get("modules") or []) + (source.get("module") or [])
            merged["risks"] += [self.number_risk(risk) for risk in source.get("risks") or []]
            for schema, item in (source.get("schema") or {}).items():
                target = merged["schema"].setdefault(schema, {"d": item.get("d", ""), "t": {}})
                target["t"].update(item.get("t", {}))
        merged["facts"] = {fact_id: {**fact, "source": public_source(fact["source"])} for fact_id, fact in merged["facts"].items()}
        return merged

    def owned_by(self, agent):
        """The tasks of an agent, when base.json lists none."""
        roles = {}
        for other in self.base["agents"]:
            roles.setdefault(other["role"], other["id"])

        def owner(task):
            special = {"proofs": "proof-writer", "parity": "parity-auditor"}.get(task["key"].split(".")[-1])
            if task["phase"] in MODULE_PHASES:
                return special or "module-builder"
            return roles.get(task["r"])
        return [self.number(task["key"]) for task in self.tasks if owner(task) == agent["id"]]

    def mocks_of(self, task):
        """The mocks a task names, and those whose switch (PROVIDER_X) its text mentions."""
        text = json.dumps(task)
        return [mock[0] for mock in self.base.get("mocks", [])
                if mock[0] in task.get("mocks", []) or mock[4].split("=")[0] in text]

    def number_risk(self, risk):
        """The last field of a risk lists task keys; the page shows task numbers."""
        keys = risk[6] if len(risk) > 6 else []
        return [*risk[:6], [self.number(key) if key in self.numbers else key for key in keys]]

    def task_lines(self, phase):
        return [{"k": self.number(t["key"]), "r": t["r"], "p": t["p"], "e": t["e"], "t": t["t"], "d": t["d"]}
                for t in self.tasks if t["phase"] == phase]

    def build_task(self, task):
        task_id, atom_ids = self.number(task["key"]), self.numbers[task["key"]]["atoms"]
        full = {name: f"{task_id}.{number}" for name, number in atom_ids.items()}
        folder = f"target/blueprint/{task_id}/"  # ignored by git, like everything in target/
        built = {
            "key": task["key"], "module": task["key"].split(".")[0], "phase": task["phase"], "goal": task["goal"],
            "about": task["d"], "files": [*task["files"], folder], "reads": task["reads"],
            "deps": [self.number(dep) for dep in task["deps"] if dep in self.numbers], "tables": task["tables"],
            "surf": task["surf"], "screens": [], "comp": [], "mocks": self.mocks_of(task), "risk": task["risk"],
            "level": "R0", "lane": task["r"], "branch": f"feature/{task_id}-{task['key'].replace('.', '-')}",
            "demo": task["demo"], "dw": task["dw"], "cases": [], "layers": [], "atoms": []}
        atoms = order_atoms(task["atoms"])
        tests = self.write_tests(task, atoms, built)
        own = [self.build_atom(atom, full, tests) for atom in atoms]
        waited_for = {ref for atom in own for ref in atom["after"]}
        last = [atom["id"] for atom in own if atom["id"] not in waited_for]
        built["atoms"] = [entry_atom(full["entry"], built, folder), *own, audit_atom(full["audit"], last, built, folder),
                          close_atom(full["close"], [full["audit"]], task_id, built, folder)]
        return built

    def write_tests(self, task, atoms, built):
        """Name every test of the task. Returns {case id or new test name: full test name}."""
        tests = {}
        for atom in atoms:
            for case_id in expand_all(atom.get("ports") or [], self.files):
                case, layer = self.cases[case_id], layer_of_case(case_id, atom)
                file = rust_file_of(case["file"], atom["write"])
                name = rust_name(case, self.names.setdefault(file, set()))
                title = " > ".join([*case["describe"], case["title"]])
                tests[case_id] = self.add_test(task, atom, file, layer, name, title, case_id)
                self.place_of[case_id] = {"task": self.number(task["key"]), "rust_file": file, "rust_test": name, "layer": layer}
                built["cases"].append(case_id)
            for name, title in atom.get("newTests") or []:
                layer = "lean" if atom["layer"] in LOCAL_LAYERS else atom["layer"]
                file = rust_file_of(f"tests/{name}.rs", atom["write"])
                self.names.setdefault(file, set()).add(name)
                tests[name] = self.add_test(task, atom, file, layer, name, title, None)
        found = {test_set["kind"] for test_set in self.test_sets.values() if test_set["task"] == self.number(task["key"])}
        built["layers"] = [layer for layer in LAYERS if layer in found]
        return tests

    def add_test(self, task, atom, file, layer, name, title, case_id):
        """Put one test in the set of its task, file and layer; returns the full name of the test."""
        task_id, full_name = self.number(task["key"]), f"{test_path(file)}::{name}"
        stem = re.sub(r"[^A-Z0-9]+", "-", test_path(file).upper())
        test_set = self.test_sets.setdefault(f"TS-{task_id[1:]}-{layer.upper()}-{stem}", {
            "task": task_id, "kind": layer, "file": file, "command": atom["proof"]["cmd"],
            "tests": [], "cases": [], "covers": task["surf"], "hidden": False})
        test_set["tests"].append([full_name, title])
        test_set["cases"].append(case_id)
        module = task["key"].split(".")[0]
        named = [m for m in self.layers if m in journey_modules(task, atom)] if layer == "e2e" else []
        self.owners[full_name] = (layer, [module] if task["phase"] in MODULE_PHASES else named or [module])
        return full_name

    def build_atom(self, atom, full, tests):
        built = dict(atom)
        built["id"] = full[atom["id"]]
        built["after"] = [full[ref] for ref in atom["after"]] or [full["entry"]]
        written = expand_all(atom.get("ports") or [], self.files) + [pair[0] for pair in atom.get("newTests") or []]
        green = expand_all(atom.get("greens") or [], self.files) + (atom.get("greensNew") or [])
        built["writesTests"] = [tests[test] for test in written]
        built["turnsGreen"] = [tests[test] for test in green if test in tests]
        for test in green:
            if test in self.place_of:
                self.place_of[test]["atom"] = built["id"]
        for test in built["turnsGreen"]:
            layer, modules = self.owners[test]
            for module in modules:
                counts = self.layers.setdefault(module, {}).setdefault(layer, {})
                counts[built["id"]] = counts.get(built["id"], 0) + 1
        return built

    def ledger(self):
        """One row for every original case. Call it after `build`."""
        notes = {}
        for fragment in self.fragments.values():
            for state, text in (("adapted", "how"), ("retired", "reason")):
                for item in as_list(fragment.get(state)):
                    for case_id in expand_all(item.get("cases"), self.files):
                        notes[case_id] = (state, item.get(text, ""))
        rows = []
        for case_id, case in self.cases.items():
            state, note = notes.get(case_id, ("same", ""))
            if case_id not in self.place_of and state != "retired":
                state = "missing"
            row = dict.fromkeys(LEDGER_COLUMNS, "")
            row.update(id=case_id, title=" > ".join([*case["describe"], case["title"]]), state=state, note=note,
                       layer=layer_of_case(case_id))
            row.update(self.place_of.get(case_id, {}))
            rows.append(row)
        return rows


def write_ledger(path, rows):
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="") as file:
        writer = csv.DictWriter(file, LEDGER_COLUMNS, lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


# ---------------------------------------------------------------- commands

def report(checker, limit=200):
    for warning in checker.warnings:
        print(f"WARN  {warning}")
    for error in checker.errors[:limit]:
        print(f"ERROR {error}")
    if len(checker.errors) > limit:
        print(f"... and {len(checker.errors) - limit} more errors")


def print_counts(checker):
    """What every module has. Compare it with the last run: a number that fell is lost work."""
    print(f"\n{'module':18}{'tasks':>6}{'atoms':>7}{'cases':>7}{'ported':>8}{'retired':>9}{'open':>6}")
    for module, row in checker.counts().items():
        if checker.whole or row["ported"] or row["retired"]:
            rest = row["cases"] - row["ported"] - row["retired"]
            print(f"{module:18}{row['tasks']:6}{row['atoms']:7}{row['cases']:7}{row['ported']:8}{row['retired']:9}{rest:6}")
    if checker.whole and checker.shared_tasks:
        atoms = sum(len(as_list(checker.tasks[key].get("atoms"))) for key in checker.shared_tasks)
        print(f"{len(checker.shared_tasks)} tasks with {atoms} atoms port cases of several suites and are in more than one row.")
    print()


def print_timing(plan):
    keys = {task_id: task["key"] for task_id, task in plan["tasks"].items()}
    print("Run time from estimated hours, not measured:")
    for goal in plan["timing"]:
        times = ", ".join(f"{hours:g} h with {workers}" for workers, hours in goal["workers"].items())
        print(f"until {goal['until']}: {goal['tasks']} tasks, {goal['hours']:g} h of work; {times} workers")
        print(f"  longest chain {goal['chain']['hours']:g} h: {' > '.join(keys[task_id] for task_id in goal['chain']['tasks'])}")


def check_one(name):
    everything = load_fragments(fragment_names())
    if name not in everything:
        print(f"error: {FRAGMENTS / (name + '.json')} does not exist")
        return 1
    base = read_json(FRAGMENTS / "base.json", {})
    checker = Checker({name: everything[name]}, base, load_inventory(), whole=False, known=everything)
    checker.run()
    report(checker)
    print_counts(checker)
    tasks = as_list(everything[name].get("tasks"))
    print(f"{name}: {len(tasks)} tasks, {sum(len(as_list(t.get('atoms'))) for t in tasks)} atoms, "
          f"{len(checker.ports)} cases ported, {len(checker.retired)} retired, "
          f"{len(checker.errors)} errors, {len(checker.warnings)} warnings")
    return 1 if checker.errors else 0


def assemble(output, draft):
    base = read_json(FRAGMENTS / "base.json", {})
    fragments, cases = load_fragments(fragment_names()), load_inventory()
    checker = Checker(fragments, base, cases)
    checker.run()
    report(checker)
    print_counts(checker)
    if checker.errors and not draft:
        print(f"{len(checker.errors)} errors, nothing written")
        return 1
    assembler = Assembler(fragments, base, cases, read_json(BLUEPRINT / "task-ids.json", {}))
    plan = assembler.build()
    rows = assembler.ledger()
    write_json(output / "task-ids.json", assembler.numbers)
    write_json(output / "plan.json", plan)
    write_ledger(output / "ledger.csv", rows)
    states = {state: sum(row["state"] == state for row in rows) for state in ("same", "adapted", "retired", "missing")}
    print_timing(plan)
    counts = plan["counts"]
    print(f"{len(plan['tasks'])} tasks, {sum(counts.values())} atoms ({counts['written']} of the fragments and 3 for each task: "
          f"entry, audit, close), {len(rows)} cases: " + ", ".join(f"{n} {state}" for state, n in states.items())
          + f"; {len(checker.errors)} errors, {len(checker.warnings)} warnings")
    return 1 if checker.errors else 0


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--fragment", help="check only blueprint/fragments/<name>.json")
    parser.add_argument("--draft", type=Path, help="write to this folder, even with errors")
    options = parser.parse_args(argv)
    if missing_files(FRAGMENTS, INVENTORY, BRIEF):
        print(missing_files(FRAGMENTS, INVENTORY, BRIEF))
        return 1
    try:
        if options.fragment:
            return check_one(options.fragment.removesuffix(".json"))
        return assemble(options.draft or BLUEPRINT, draft=options.draft is not None)
    except ValueError as error:  # also a JSON file that does not parse
        print(f"error: {error}")
        return 1


if __name__ == "__main__":
    sys.exit(main())
