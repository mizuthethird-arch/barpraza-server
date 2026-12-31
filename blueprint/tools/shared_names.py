"""Check the names of shared code against the list "Binding names of shared code" in the brief for the authors.

P00 builds the crates `kernel` and `testkit`. A module may use only names from the brief or from P00.
"""

import re

from common import BRIEF

# wrong name -> the name to use
WRONG_NAMES = {
    r"app/src/wiring/": "app/src/modules/<module>.rs",
    r"testkit::smoke::spawn": "testkit::binary::start()",
    r"outbox::enqueue\(": "create_outbox(producer, venue_id).enqueue(tx, type, data)",
    r"audit::write\(": "create_audit(outbox).write(tx, entry)",
    r"\bcontract_claude(?:_contract)?\b": "contract_text_provider",
    r"idempotent\(\s*pool,\s*scope,\s*handler\s*\)": "idempotent(pool, scope, key, body, work)",
}
NAME = re.compile(r"\b((?:kernel|testkit)(?:::[A-Za-z_]\w*)+)(?:::\{([^{}]*)\})?|\b(kernel|testkit)::\{([^{}]*)\}")
FILE = re.compile(r"\bcrates/(kernel|testkit)/src/([\w/]+)\.rs")


def wrong_names(text):
    """[(what is written, what it must be)]"""
    return [(found[0], right) for wrong, right in WRONG_NAMES.items() for found in [re.search(wrong, text)] if found]


def shared_names(text):
    """Every kernel:: and testkit:: name in a text; `kernel::http::{refuse, csrf}` counts as two."""
    names = set()
    for path, group, crate, crate_group in NAME.findall(text):
        items = [item.strip() for item in (group or crate_group).split(",") if item.strip()]
        names |= {f"{path or crate}::{item}" for item in items} if items else {path}
    return names


def binding_names(path=BRIEF):
    """The names in the part "Binding names of shared code" of the brief. A public copy has no brief."""
    if not path.exists():
        return set()
    part = re.search(r"^### Binding names of shared code$(.*?)(?=^##)", path.read_text(encoding="utf-8"), re.MULTILINE | re.DOTALL)
    if not part:
        raise ValueError(f"{path.name} has no part 'Binding names of shared code'")
    return shared_names(part[1])


def names_built(texts):
    """The names P00 mentions, with the files it writes: crates/kernel/src/http/csrf.rs is kernel::http::csrf."""
    built = set()
    for text in texts:
        built |= shared_names(text)
        for crate, path in FILE.findall(text):
            parts = [part for part in path.split("/") if part not in ("mod", "lib")]
            built.add("::".join([crate, *parts]))
    return built


def is_built(name, built):
    """True for a built name, a folder of one, its short form, or a part of a built type."""
    parts = name.split("::")
    if any(known == name or known.startswith(name + "::") for known in built):
        return True
    for known in (known.split("::") for known in built):  # kernel::Clock is the short form of kernel::clock::Clock
        if 2 in (len(parts), len(known)) and (known[0], known[-1]) == (parts[0], parts[-1]):
            return True
    return parts[-2][:1].isupper() and is_built("::".join(parts[:-1]), built)  # Clock::now belongs to Clock
