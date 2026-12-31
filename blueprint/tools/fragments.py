"""Load the fragments and check every rule of the brief for the authors, sections 3 and 4.

The brief and the fragments are working files, see "Change the plan" in blueprint/README.md.

An error is one line: `<fragment> | <task> | <atom>: <what is wrong>`.
"""

import re

from common import FRAGMENTS, read_json, sources_folder
from port_names import compare, named_methods, port_methods, words, writes_port_file
from schedule import shared_paths
from shared_names import binding_names, is_built, names_built, shared_names, wrong_names

TASK_KEY = re.compile(r"[a-z][a-z0-9_-]*\.[a-z0-9][a-z0-9_-]*")
TEST_NAME = re.compile(r"[a-z][a-z0-9_]*")
TASK_TEXTS = ["key", "phase", "r", "p", "t", "d", "goal", "dw", "demo"]
TASK_LISTS = ["files", "reads", "deps", "tables", "surf", "atoms"]
ATOM_TEXTS = ["id", "role", "t", "goal", "why"]
ATOM_LISTS = ["after", "read", "facts", "skills", "do", "write", "instead"]
EFFORTS = {0.5, 1, 1.5, 2, 2.5, 3}
ROLES = {"researcher", "critic", "judge", "writer", "tester", "builder", "auditor", "librarian", "script"}
RISKS = {"none", "low", "high"}
RESEARCH = {"R0", "R1", "R3", "R5"}
NEEDS = {"small", "large", "person"}
LAYERS = ["unit", "integration", "smoke", "e2e", "security", "speed", "lean", "proof"]
LOCAL_LAYERS = {"lean", "proof"}  # checks on our machines only, never committed
LOCAL_FOLDER = "temp-data/lean/"
REQUIRED_LAYERS = ["unit", "integration", "smoke"]  # the end to end journey may live in another task
MODULE_PHASES = {"P01", "P02", "P03", "P04", "P05", "P06"}
JOURNEY_PHASE = "P07"
GATE = "foundation.gate"
SHARED_PHASE = "P00"  # it builds the crates every module uses
MAX_CASES = 25
VAGUE = re.compile(r"\b(properly|correctly|appropriate(?:ly)?|handl(?:e|es|ed|ing)|similar(?:ly)?|etc|as needed|"
                   r"and so on|see above|as before|like the other|if necessary|where possible)\b", re.IGNORECASE)
OPEN_HOLE = re.compile(r"\{\{[^}]*\}\}|\b(TODO|TBD)\b")
LEAK = re.compile(r"\b(claude|anthropic|openai|chatgpt|copilot|gemini|co-authored-by|generated with)\b|"
                  r"-----BEGIN [A-Z ]*PRIVATE KEY|\b(sk|ghp|gho|xox[bp])[-_][A-Za-z0-9]{16,}", re.IGNORECASE)

ORIGINAL_FILE = re.compile(r"[\w./-]+\.tsx?\b")  # an original file keeps its name, also when it is a product name


# ---------------------------------------------------------------- loading

def fragment_names(folder=FRAGMENTS):
    return sorted(path.stem for path in folder.glob("*.json") if path.stem != "base")


def load_fragments(names, folder=FRAGMENTS):
    return {name: read_json(folder / f"{name}.json") for name in names}


# ---------------------------------------------------------------- case references

def parse_reference(reference):
    """'svc/test/a.test.ts#1-3,7' -> ('svc/test/a.test.ts', [1, 2, 3, 7]); no # gives None."""
    file, _, numbers = reference.partition("#")
    if not numbers:
        return file, None
    wanted = []
    for part in numbers.split(","):
        if not re.fullmatch(r"\s*\d+\s*(-\s*\d+\s*)?", part):
            raise ValueError(f"'{reference}' is not a case reference such as service/test/a.test.ts#1-3,7")
        first, _, last = part.partition("-")
        wanted += range(int(first), int(last or first) + 1)
    return file, wanted


def group_by_file(cases):
    """{'<service>/<file>': {n: case id}} for quick look-ups."""
    files = {}
    for case_id in cases:
        file, _, n = case_id.rpartition("#")
        files.setdefault(file, {})[int(n)] = case_id
    return files


def expand(reference, files):
    """The case ids a reference names. Raises ValueError when one does not exist."""
    file, wanted = parse_reference(reference)
    known = files.get(file)
    if known is None:
        raise ValueError(f"'{file}' is not in the inventory")
    if wanted is None:
        return list(known.values())
    missing = [str(n) for n in wanted if n not in known]
    if missing:
        raise ValueError(f"'{file}' has {len(known)} cases, so there is no case {', '.join(missing)}")
    return [known[n] for n in wanted]


def expand_all(references, files, say=lambda _message: None):
    """The case ids of a list of references; a bad reference is reported and left out."""
    ids = []
    for reference in references if isinstance(references, list) else [references]:
        try:
            ids += expand(str(reference), files)
        except ValueError as error:
            say(str(error))
    return ids


def ranges(numbers):
    """[1, 2, 3, 7] -> '1-3,7'"""
    parts = []
    for n in sorted(numbers):
        if parts and n == parts[-1][1] + 1:
            parts[-1][1] = n
        else:
            parts.append([n, n])
    return ",".join(str(a) if a == b else f"{a}-{b}" for a, b in parts)


# ---------------------------------------------------------------- small helpers

def as_list(value):
    return value if isinstance(value, list) else []


def inside(path, allowed):
    return any(path == a or (a.endswith("/") and path.startswith(a)) for a in allowed)


def overlap(a, b):
    return inside(a, [b]) or inside(b, [a])


def is_test_file(path):
    return "/tests/" in "/" + path


def is_local(atom):
    """True for an atom of the lean layer, whose files are never committed."""
    return atom.get("layer") in LOCAL_LAYERS or any(w.startswith(LOCAL_FOLDER) for w in atom["write"])


def layer_of_case(case_id, atom=None):
    """The layer of an original case, read from its folder.

    Some pure files lie outside test/unit. An atom with "layer": "unit" makes its cases unit tests,
    but never those of a contract folder, because they talk to a server.
    """
    if "/unit/" in case_id:
        return "unit"
    if "/e2e/" in case_id:
        return "e2e"
    marked = atom is not None and atom.get("layer") == "unit" and "/contract/" not in case_id
    return "unit" if marked else "integration"


def ancestors(graph):
    """{node: every node it waits for, directly or not}. Raises ValueError on a cycle."""
    done, active = {}, []

    def visit(node):
        if node in done:
            return done[node]
        if node in active:
            raise ValueError("cycle: " + " > ".join([*active[active.index(node):], node]))
        active.append(node)
        found = set()
        for before in graph.get(node, []):
            found |= {before} | visit(before)
        active.pop()
        done[node] = found
        return found

    for node in graph:
        visit(node)
    return done


def check_fields(item, texts, lists, say):
    """True when all named fields exist with the expected type."""
    good = True
    for field in texts:
        if not isinstance(item.get(field), str) or not item[field].strip():
            say(f"'{field}' must be a text that is not empty")
            good = False
    for field in lists:
        if not isinstance(item.get(field), list):
            say(f"'{field}' must be a list")
            good = False
    return good


def all_texts(value):
    """Every text inside a JSON value."""
    if isinstance(value, str):
        yield value
    elif isinstance(value, list):
        for item in value:
            yield from all_texts(item)
    elif isinstance(value, dict):
        for key, item in value.items():
            yield key
            yield from all_texts(item)


def places_in(fragment):
    """(place, item, phase) for every fact, skill, task and atom; phase is None outside a task."""
    for block in ("facts", "skills"):
        for item_id, item in (fragment.get(block) or {}).items():
            yield (block, item_id), item, None
    for task in as_list(fragment.get("tasks")):
        yield (str(task.get("key")),), {**task, "atoms": None}, task.get("phase")
        for atom in as_list(task.get("atoms")):
            yield (str(task.get("key")), str(atom.get("id"))), atom, task.get("phase")


def ids_in(source, block):
    """The ids that a fragment (or base.json) defines in one block."""
    value = source.get(block) or {}
    if block == "schema":
        return [f"{schema}.{table}" for schema, item in value.items() for table in item.get("t", {})]
    if isinstance(value, dict):
        return list(value)
    return [item.get("key" if block == "tasks" else "id") for item in value]


# ---------------------------------------------------------------- the checks

class Checker:
    """Checks fragments against the brief. Call `run`, then read `errors` and `warnings`."""

    def __init__(self, fragments, base, cases, whole=True, known=None):
        self.fragments = fragments
        self.base = base
        self.cases = cases
        self.whole = whole  # False when one fragment is checked alone
        self.known = known or fragments  # where facts, skills and interfaces may be defined
        self.files = group_by_file(cases)
        self.errors, self.warnings = [], []
        self.ports, self.greens, self.retired = {}, {}, {}
        self.layers = {}  # module -> set of layers
        self.sources = sources_folder()
        if not self.sources.is_dir():
            self.warnings.append(f"{self.sources} does not exist, so the files to read are not checked")

    def say(self, *place, to=None):
        """A function that records one message with its place."""
        prefix = " | ".join(str(part) for part in place)
        return lambda message: (self.errors if to is None else to).append(f"{prefix}: {message}")

    def run(self):
        sources = [self.base, *self.known.values()]
        for block in ("facts", "skills", "api", "schema"):
            setattr(self, f"{block}_ids", {item for source in sources for item in ids_in(source, block)})
        self.tasks = {t.get("key"): t for f in self.known.values() for t in as_list(f.get("tasks"))}
        self.check_duplicates()
        for name, fragment in self.fragments.items():
            self.check_leaks(name, fragment)
            self.check_knowledge(name, fragment)
            for task in as_list(fragment.get("tasks")):
                self.check_task(name, task)
        self.check_shared_names()
        self.check_port_names()
        self.check_task_order()
        self.check_shared_files()
        self.check_modules()
        self.check_cases()
        self.errors.sort(key=lambda error: not error.startswith("modules |"))  # a lost module is the first line
        return self.errors

    def check_duplicates(self):
        """One id is defined once, over all fragments."""
        for block in ("facts", "skills", "api", "module", "tasks", "schema"):
            seen = {}
            for name, fragment in self.fragments.items():
                for item in ids_in(fragment, block):
                    if item in seen:
                        self.say(name, block)(f"'{item}' is already defined in {seen[item]}")
                    seen[item] = name

    def check_leaks(self, name, fragment):
        for text in all_texts(fragment):
            found = LEAK.search(ORIGINAL_FILE.sub("", text))
            if found:
                self.say(name)(f"'{found[0]}' may not appear in a public file: {text[:80]}")

    def check_knowledge(self, name, fragment):
        for fact_id, fact in (fragment.get("facts") or {}).items():
            say = self.say(name, fact_id)
            if check_fields(fact, ["text", "source", "checked", "state"], [], say):
                if fact["state"] not in ("confirmed", "assumed"):
                    say("state must be confirmed or assumed")
                self.check_words([fact["text"]], say)
        for skill_id, skill in (fragment.get("skills") or {}).items():
            say = self.say(name, skill_id)
            texts = ["useWhen", "right", "wrong", "proof"]
            if check_fields(skill, texts, ["steps"], say):
                self.check_words([skill[field] for field in texts] + skill["steps"], say)
        for item in as_list(fragment.get("api")):
            check_fields(item, ["id", "group", "kind", "path", "summary", "phase"], ["errors"],
                         self.say(name, item.get("id")))

    def check_words(self, texts, say):
        for text in texts:
            for pattern, label in ((VAGUE, "vague words"), (OPEN_HOLE, "open placeholder")):
                found = pattern.search(text)
                if found:
                    say(f"{label} '{found[0]}' in: {text[:80]}")

    def check_shared_names(self):
        """Wrong names are errors. A shared name that neither the brief nor P00 has is a warning."""
        brief = binding_names()
        built = names_built(self.texts_of(lambda task: task.get("phase") == SHARED_PHASE))
        forgotten = sorted(name for name in brief if not is_built(name, built))
        if forgotten and self.whole:
            self.say(SHARED_PHASE, to=self.warnings)(f"no atom or fact mentions these names of BRIEF.md: {', '.join(forgotten)}")
        known = built | brief
        for name, fragment in self.fragments.items():
            for place, item, phase in places_in(fragment):
                texts = list(all_texts(item))
                in_module = len(place) == 2 and phase not in (None, SHARED_PHASE)  # an atom of a module
                for wrong, right in dict.fromkeys(pair for text in texts for pair in wrong_names(text)):
                    self.say(name, *place)(f"'{wrong}' is a wrong name, use {right}")
                used = {shared_name for text in texts for shared_name in shared_names(text)} if in_module else set()
                for shared_name in sorted(used):
                    if not is_built(shared_name, known):
                        self.say(name, *place, to=self.warnings)(f"uses {shared_name}, which neither BRIEF.md nor {SHARED_PHASE} has")

    def texts_of(self, wanted):
        """Every text of the tasks that `wanted` accepts, with the facts their atoms list."""
        facts = {i: fact for f in self.known.values() for i, fact in (f.get("facts") or {}).items()}
        tasks = [task for task in self.tasks.values() if wanted(task)]
        listed = {i for task in tasks for atom in as_list(task.get("atoms")) for i in as_list(atom.get("facts"))}
        return all_texts([tasks, [facts.get(i) for i in sorted(listed)]])

    def check_port_names(self):
        """A caller uses the method names of the module that offers the port. An error only in the full run."""
        def methods(texts):
            return {found for text in texts for found in port_methods(text)}

        def module_of(task):
            return str(task.get("key")).split(".")[0]

        offered, mentioned = {}, {}
        for module in {module_of(task) for task in self.tasks.values() if task.get("phase") in MODULE_PHASES}:
            trait = module.capitalize() + "Port"
            own = self.texts_of(lambda task, module=module: module_of(task) == module)
            offered[module] = {method for text in own for method in named_methods(text, trait)}
            port_atoms = [atom for task in self.tasks.values() if module_of(task) == module
                          for atom in as_list(task.get("atoms")) if writes_port_file(atom)]
            mentioned[module] = {name for text in all_texts(port_atoms) for name in words(text)}
        mine = {module_of(task) for fragment in self.fragments.values() for task in as_list(fragment.get("tasks"))}
        used = {}
        for name, fragment in self.known.items():
            for place, item, _phase in places_in(fragment):
                for trait, method in sorted(methods(all_texts(item))):
                    if name in self.fragments or trait.removesuffix("Port").lower() in mine:
                        used.setdefault((trait, method), []).append(" ".join(place))
        shared = methods(self.texts_of(lambda task: task.get("phase") == SHARED_PHASE)) if self.whole else None
        modules = {case_id.split("/")[0] for case_id in self.cases} | set(offered)
        mismatches, notes = compare(used, offered, mentioned, shared, modules)
        for port, message in mismatches:
            self.say("ports", port, to=None if self.whole else self.warnings)(message)
        for port, message in notes:
            self.say("ports", port, to=self.warnings)(message)

    # ------------------------------------------------------------ tasks and atoms

    def check_task(self, name, task):
        key = task.get("key")
        say = self.say(name, key)
        if not check_fields(task, TASK_TEXTS, TASK_LISTS, say):
            return
        if not TASK_KEY.fullmatch(key):
            say("the key must look like <module>.<slice>")
        if task["phase"] not in ({p["id"] for p in self.base.get("phases", [])} or {f"P{n:02}" for n in range(10)}):
            say(f"unknown phase {task['phase']}")
        for field, block in (("r", "roles"), ("p", "tiers")):
            if self.base.get(block) and task[field] not in self.base[block]:
                say(f"{field} '{task[field]}' is not one of {', '.join(self.base[block])}")
        if task.get("e") not in EFFORTS:
            say("e must be 0.5, 1, 1.5, 2, 2.5 or 3")
        if task.get("risk") not in RISKS:
            say("risk must be none, low or high")
        if len(task["t"]) > 60:
            say(f"the title has {len(task['t'])} characters, 60 at most")
        self.check_words([task["t"], task["d"], task["goal"], task["dw"]], say)
        self.check_sources(task["reads"], say)
        for label, wanted, known in (("table", task["tables"], self.schema_ids), ("interface", task["surf"], self.api_ids)):
            for item in wanted:
                if item not in known:
                    say(f"unknown {label} '{item}'")
        for path in task["files"]:
            if path.startswith(("/", "bp-")) or ".." in path:
                say(f"'{path}' is not a path inside barpraza-server")
        self.check_atoms(name, task)

    def check_sources(self, paths, say):
        """Files of the original services must exist, so nobody searches for them."""
        if not self.sources.is_dir():
            return
        for path in paths:
            if str(path).startswith("bp-") and not (self.sources / path).exists():
                say(f"reads '{path}', which does not exist")

    def check_atoms(self, name, task):
        atoms, graph = task["atoms"], {}
        ids = [atom.get("id") for atom in atoms]
        if not atoms:
            self.say(name, task["key"])("has no atoms")
        for atom in atoms:
            say = self.say(name, task["key"], atom.get("id"))
            if ids.count(atom.get("id")) > 1:
                say("this atom id is used twice")
            if not check_fields(atom, ATOM_TEXTS, ATOM_LISTS, say):
                return
            self.check_atom(task, atom, ids, say)
            graph[atom["id"]] = atom["after"]
        try:
            before = ancestors(graph)
        except ValueError as error:
            self.say(name, task["key"])(str(error))
            return
        self.check_tests_first(name, task, before)
        self.check_parallel_writes(name, task, before)

    def check_atom(self, task, atom, ids, say):
        if atom.get("block") not in (6, 7, 8, 9):
            say("block must be 6 (tests), 7 (build), 8 (harden) or 9 (integrate)")
        for field, allowed in (("role", ROLES), ("risk", RISKS), ("research", RESEARCH), ("needs", NEEDS)):
            if atom.get(field) not in allowed:
                say(f"{field} must be one of {', '.join(sorted(allowed))}")
        if len(atom["t"]) > 60:
            say(f"the title has {len(atom['t'])} characters, 60 at most")
        for field, least, most in (("do", 1, 5), ("write", 1, 2), ("read", 0, 3), ("skills", 0, 2), ("instead", 0, 3)):
            if not least <= len(atom[field]) <= most:
                say(f"'{field}' has {len(atom[field])} entries, {least} to {most} allowed")
        for field in ("read", "instead"):
            if any(not isinstance(p, list) or len(p) != 2 or not all(isinstance(x, str) and x for x in p)
                   for p in atom[field]):
                say(f"every entry of '{field}' must be a pair of two texts")
                return
        for ref in atom["after"]:
            if ref not in ids:
                say(f"comes after '{ref}', which is not an atom of this task")
        for label, wanted, known in (("fact", atom["facts"], self.facts_ids), ("skill", atom["skills"], self.skills_ids)):
            for item in wanted:
                if item not in known:
                    say(f"unknown {label} '{item}'")
        for path in atom["write"]:
            if not inside(path, task["files"]):
                say(f"writes '{path}', which is not in the files of the task")
            if atom["role"] == "builder" and is_test_file(path):
                say(f"writes the test file '{path}'; only a tester atom may write it")
        self.check_local(atom, say)
        proof = atom.get("proof")
        if not isinstance(proof, dict) or not proof.get("cmd") or not proof.get("success"):
            say("proof needs 'cmd' and 'success'")
        self.check_sources([path for path, _ in atom["read"]], say)
        self.check_words([atom["t"], atom["goal"], atom["why"], *atom["do"], *all_texts(atom["instead"])], say)

    def check_local(self, atom, say):
        """Lean checks stay in their ignored folder, and nothing committed depends on them."""
        if is_local(atom):
            if atom.get("ports") or atom.get("greens"):
                say("a lean atom may not hold original cases")
            for path in atom["write"]:
                if not path.startswith(LOCAL_FOLDER):
                    say(f"a lean atom may write only under {LOCAL_FOLDER}, not '{path}'")
        elif any(LOCAL_FOLDER in str(text) for text in all_texts([atom["read"], atom.get("proof")])):
            say(f"reads or runs something under {LOCAL_FOLDER}, which is never committed")

    def check_parallel_writes(self, name, task, before):
        """Two atoms without an order between them must not write the same path."""
        atoms = task["atoms"]
        for i, a in enumerate(atoms):
            for b in atoms[i + 1:]:
                if a["id"] in before[b["id"]] or b["id"] in before[a["id"]]:
                    continue
                shared = [w for w in a["write"] for v in b["write"] if overlap(w, v)]
                if shared:
                    self.say(name, task["key"], a["id"])(
                        f"may run together with {b['id']} and both write '{shared[0]}'; add one to 'after'")

    # ------------------------------------------------------------ tests first

    def check_tests_first(self, name, task, before):
        """Tester atoms write tests, builder atoms of the same task turn each one green once."""
        module, slice_name = task["key"].split(".")[0], task["key"].split(".")[-1]
        written, green, local = {}, {}, {}  # test (case id or new test name) -> atom id
        for atom in task["atoms"]:
            say = self.say(name, task["key"], atom["id"])
            for field, role in (("ports", "tester"), ("newTests", "tester"), ("greens", "builder"), ("greensNew", "builder")):
                if atom.get(field) and atom["role"] != role:
                    say(f"only a {role} atom may have '{field}'")
            self.check_layer(atom, module, say)
            for case_id in self.claim("ports", task, atom, self.ports, say) + self.new_tests(atom, say):
                if case_id in written:
                    say(f"writes {case_id}, which {written[case_id]} writes too")
                written[case_id], local[case_id] = atom["id"], is_local(atom)
            for test in self.claim("greens", task, atom, self.greens, say) + as_list(atom.get("greensNew")):
                if test in green:
                    say(f"turns {test} green, which {green[test]} does too")
                green[test] = atom["id"]
                if test in local and local[test] != is_local(atom):
                    say(f"turns {test} green, but only one of the two atoms is a lean atom")
        idle = [atom["id"] for atom in task["atoms"]
                if atom["role"] == "builder" and not atom.get("greens") and not atom.get("greensNew")]
        if idle:
            self.say(name, task["key"], to=self.warnings)(f"these builder atoms turn no test green: {', '.join(idle)}")
        for test, atom_id in green.items():
            say = self.say(name, task["key"], atom_id)
            if test not in written:
                say(f"turns {test} green, but no tester atom of this task writes it")
            elif written[test] not in before[atom_id]:
                say(f"must come after {written[test]}, which writes {test}")
        if slice_name == "proofs" and task["phase"] in MODULE_PHASES:
            waited_for = {ref for atom in task["atoms"] for ref in atom["after"]}
            last = [atom for atom in task["atoms"] if atom["id"] not in waited_for]
            if len(last) != 1 or last[0]["role"] != "librarian":
                self.say(name, task["key"])("must end with one librarian atom that proposes the graph entries")
        for test, atom_id in written.items():
            if test not in green:
                self.say(name, task["key"], atom_id)(f"no builder atom of this task turns {test} green")

    def check_layer(self, atom, module, say):
        layer = atom.get("layer")
        if layer is not None and layer not in LAYERS:
            say(f"layer must be one of {', '.join(LAYERS)}")
        if atom.get("newTests") and layer is None:
            say("newTests need a 'layer'")
        if atom.get("ports") or atom.get("newTests"):
            planned = self.layers.setdefault(module, set())
            planned.update(layer_of_case(c, atom) for c in expand_all(atom.get("ports") or [], self.files))
            if layer and atom.get("newTests"):
                planned.add(layer)  # lean layers are not in REQUIRED_LAYERS, so they never count

    def new_tests(self, atom, say):
        names = []
        for test in as_list(atom.get("newTests")):
            if not isinstance(test, list) or len(test) != 2 or not all(isinstance(x, str) and x for x in test):
                say("every new test must be a pair: name and what it proves")
            elif not TEST_NAME.fullmatch(test[0]):
                say(f"the test name '{test[0]}' must be lower_snake_case")
            else:
                names.append(test[0])
        return names

    def claim(self, field, task, atom, store, say):
        """The original cases of one atom; each may be claimed once in the whole plan."""
        ids = expand_all(atom.get(field) or [], self.files, say)
        if len(ids) > MAX_CASES:
            say(f"'{field}' has {len(ids)} cases, {MAX_CASES} at most")
        for case_id in ids:
            if case_id in store and store[case_id][0] != task["key"]:
                say(f"{case_id} is already in '{field}' of {store[case_id][0]} {store[case_id][1]}")
            store[case_id] = (task["key"], atom["id"])
        return ids

    # ------------------------------------------------------------ order and modules

    def check_task_order(self):
        for name, fragment in self.fragments.items():
            for task in as_list(fragment.get("tasks")):
                for dep in as_list(task.get("deps")):
                    if dep not in self.tasks and (self.whole or dep != GATE):
                        self.say(name, task.get("key"))(f"depends on '{dep}', which does not exist")
        try:
            ancestors({key: as_list(task.get("deps")) for key, task in self.tasks.items()})
        except ValueError as error:
            self.say("tasks")(str(error))

    def check_shared_files(self):
        """Two tasks that may run at the same time must not write the same file."""
        say_file = self.errors if self.whole else self.warnings
        tasks = {key: {"files": as_list(task.get("files"))} for key, task in self.tasks.items()}
        mine = {task.get("key") for fragment in self.fragments.values() for task in as_list(fragment.get("tasks"))}
        try:
            before = ancestors({key: as_list(task.get("deps")) for key, task in self.tasks.items()})
        except ValueError:
            return  # check_task_order reports the cycle
        writers = {}
        names = list(tasks)
        for i, a in enumerate(names):
            for b in names[i + 1:]:
                if a not in before[b] and b not in before[a] and (a in mine or b in mine):
                    for path in shared_paths(tasks[a], tasks[b]):
                        writers.setdefault(path, {}).update({a: 1, b: 1})
        for path, found in sorted(writers.items()):
            folder = path.endswith("/")
            self.say("files", path, to=self.warnings if folder else say_file)(
                f"{'this folder is ' if folder else ''}written by tasks that do not wait for each other: "
                f"{', '.join(key for key in names if key in found)}")

    def check_modules(self):
        for name, fragment in self.fragments.items():
            modules = {}
            for task in as_list(fragment.get("tasks")):
                if task.get("phase") in MODULE_PHASES:
                    modules.setdefault(str(task.get("key")).split(".")[0], []).append(task)
            for module, tasks in modules.items():
                self.check_module(name, module, {t["key"]: as_list(t.get("deps")) for t in tasks})
                self.check_module_layers(name, module)

    def check_module(self, name, module, deps):
        first, last = f"{module}.schema", f"{module}.parity"
        for key in (first, last):
            if key not in deps:
                self.say(name, key)("is missing: every module starts with .schema and ends with .parity")
        for key, before in deps.items():
            for dep in before:
                if dep != GATE and dep.split(".")[0] != module:
                    self.say(name, key)(f"depends on '{dep}' of another module; use a fake of the port")
        if first in deps:
            if deps[first] != [GATE]:
                self.say(name, first)(f"must depend only on {GATE}")
            try:
                reached = ancestors(deps)
            except ValueError:
                return  # check_task_order reports the cycle
            for key in deps:
                if key != first and first not in reached[key]:
                    self.say(name, key)(f"does not wait for {first}")
        missing = sorted(set(deps) - {last} - set(deps.get(last, deps)))
        if missing:
            self.say(name, last)(f"must depend on every task of the module; missing {', '.join(missing)}")

    def check_module_layers(self, name, module):
        planned = self.layers.get(module, set())
        say = self.say(name, module)
        for layer in REQUIRED_LAYERS:
            if layer not in planned:
                say(f"has no {layer} test")
        if self.whole and "e2e" not in planned and module not in self.journeys():
            say(f"has no end to end journey; name the module in an e2e atom of {JOURNEY_PHASE}")

    def journeys(self):
        """Modules named by an e2e tester atom of the journey phase."""
        named = set()
        for task in self.tasks.values():
            for atom in as_list(task.get("atoms")):
                if task.get("phase") == JOURNEY_PHASE and atom.get("layer") == "e2e" and atom.get("newTests"):
                    named |= set(journey_modules(task, atom))
        return named

    # ------------------------------------------------------------ every case once

    def check_cases(self):
        for name, fragment in self.fragments.items():
            for item in as_list(fragment.get("retired")):
                say = self.say(name, "retired")
                if not str(item.get("reason") or "").strip():
                    say(f"{item.get('cases')} has no reason")
                for case_id in expand_all(item.get("cases"), self.files, say):
                    if case_id in self.retired:
                        say(f"{case_id} is retired twice")
                    if case_id in self.ports or case_id in self.greens:
                        say(f"{case_id} is also in an atom")
                    self.retired[case_id] = name
        for name, fragment in self.fragments.items():
            for item in as_list(fragment.get("adapted")):
                say = self.say(name, "adapted")
                if not str(item.get("how") or "").strip():
                    say(f"{item.get('cases')} does not say how")
                for case_id in expand_all(item.get("cases"), self.files, say):
                    if case_id in self.retired:
                        say(f"{case_id} is adapted and retired")
        self.check_every_case_is_used()
        if self.whole:
            for service, row in self.counts().items():
                if row["cases"] and not row["ported"]:
                    self.say("modules", service)(f"has {row['cases']} original cases, but no task covers them")

    def counts(self):
        """{service or module: its tasks, atoms and cases}, so a module that got lost is visible.

        A task that ports cases of several suites counts in the row of each; `shared_tasks` lists them.
        """
        def of(service, ids):
            return [case_id for case_id in ids if case_id.startswith(service + "/")]

        rows, self.shared_tasks = {}, []
        seen = set()
        for service in sorted({i.split("/")[0] for i in self.cases} | {str(key).split(".")[0] for key in self.tasks}):
            tasks = {self.ports[case_id][0] for case_id in of(service, self.ports)}
            tasks |= {key for key in self.tasks if str(key).split(".")[0] == service}
            self.shared_tasks += [key for key in tasks & seen if key not in self.shared_tasks]
            seen |= tasks
            rows[service] = {"tasks": len(tasks), "atoms": sum(len(as_list(self.tasks[key].get("atoms"))) for key in tasks),
                             "cases": len(of(service, self.cases)), "ported": len(of(service, self.ports)),
                             "retired": len(of(service, self.retired))}
        return rows

    def check_every_case_is_used(self):
        """One line per file with the numbers that nobody ports."""
        used = set(self.ports) | set(self.greens) | set(self.retired)
        services = {case_id.split("/")[0] for case_id in (self.cases if self.whole else used)}
        for file, numbers in self.files.items():
            missing = [n for n, case_id in numbers.items() if case_id not in used]
            if missing and file.split("/")[0] in services:
                self.say("cases")(f"{file}#{ranges(missing)} is in no atom and not retired")


def journey_modules(task, atom):
    """Modules an e2e atom covers: its `modules` list, else the words of its texts."""
    if atom.get("modules"):
        return atom["modules"]
    text = " ".join(all_texts([task["key"], task.get("t", ""), task.get("d", ""), atom.get("t", ""), atom.get("goal", ""),
                               atom.get("do", []), atom.get("newTests", []), atom.get("read", [])]))
    return set(re.findall(r"[a-z][a-z0-9]*", text.lower()))
