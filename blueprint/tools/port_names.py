"""Check the methods of the port traits.

A module offers one trait, `contracts::ports::venue::VenuePort`. The fragment of that module decides the
names of its methods. Callers and P00, which writes the traits, use exactly these names.
"""

import difflib
import re

ARGUMENTS = r"\([^()]*\)"
PORT = re.compile(r"\b[A-Z]\w*Port\b")
GROUP = re.compile(r"::\{([^{}]*)\}")
ONE = re.compile(rf"::([a-z]\w*)({ARGUMENTS})?")
NEXT = re.compile(rf"(?:,\s*|\s+and\s+)([a-z]\w*){ARGUMENTS}")
DEFINITION = re.compile(rf"\b([a-z]\w*){ARGUMENTS}\s*->")
PORT_FILE = re.compile(r"\bports/\w+\.rs\b")
END_OF_LIST = re.compile(r"\b(?:It calls|Called by)\b")


def by_port(text):
    """(trait, the text from its name to the next trait)."""
    ports = list(PORT.finditer(text))
    for port, following in zip(ports, [*ports[1:], None]):
        yield port[0], text[port.end():following.start() if following else len(text)]


def port_methods(text):
    """{(trait, method)} that a text uses or defines: `VenuePort::rules`, `VenuePort::{rules, find_table}`,
    `VenuePort::cancel(id) and set_status(id, to)`, `VenuePort: rules(), find_table(id)`,
    `VenuePort has two methods. rules() -> Rules. find_table(id) -> Table`."""
    found = set()
    for trait, rest in by_port(text):
        group, one = GROUP.match(rest), ONE.match(rest)
        methods = []
        if group:
            methods = re.findall(r"(?:^|,)\s*([a-z]\w*)", re.sub(ARGUMENTS, "", group[1]))
        elif one:
            methods, position = [one[1]], one.end()
            while one[2] and (more := NEXT.match(rest, position)):
                methods.append(more[1])
                position = more.end()
        elif re.match(r":\s", rest):
            methods = re.findall(r"\b([a-z]\w*)\(", END_OF_LIST.split(rest)[0])
        else:
            methods = DEFINITION.findall(END_OF_LIST.split(rest)[0])
        found |= {(trait, method) for method in methods}
    return found


def named_methods(text, trait):
    """The methods of its own trait that a text of the offering module names. It may be less strict than
    `port_methods`: `ports/venue_port.rs implements find_table` names one too."""
    names = {method for found, method in port_methods(text) if found == trait}
    for found, rest in by_port(text):
        if found == trait:
            names |= set(re.findall(r"\b([a-z]\w*)\(", END_OF_LIST.split(rest)[0]))
    if PORT_FILE.search(text):
        names |= words(PORT_FILE.sub("", PORT.split(text)[0]))
    return names


def words(text):
    """Every name with an underscore."""
    return set(re.findall(r"\b[a-z]+(?:_[a-z]+)+\b", text))


def writes_port_file(atom):
    return any(PORT_FILE.search(path) for path in atom.get("write") or [])


def closest(method, known):
    """The most similar known name, or all of them when none is similar."""
    similar = difflib.get_close_matches(method, sorted(known), n=1)
    return ", ".join(similar or sorted(known)) or "none, it names no method"


def compare(used, offered, mentioned, shared, modules):
    """Returns (mismatches, notes), lists of (name, message).

    used:      {(trait, method): [places]}
    offered:   {module: methods its own tasks and facts name}, only for modules that have tasks
    mentioned: {module: other names in the atoms that write its port file}; they count, but are never proposed
    shared:    {(trait, method)} that P00 names, or None to leave P00 out
    modules:   every module name; another trait is private to one crate and is not checked
    """
    mismatches, unplanned = [], {}
    for (trait, method), places in sorted(used.items()):
        module = trait.removesuffix("Port").lower()
        if module not in modules:
            continue
        if module not in offered:
            unplanned.setdefault((trait, module), []).append(method)
            continue
        in_p00 = {name for known, name in shared or () if known == trait}
        if method not in offered[module] | mentioned[module]:
            who, known = module, offered[module]
        elif shared is not None and method not in in_p00:
            who, known = "P00", in_p00
        else:
            continue
        mismatches.append((f"{trait}::{method}", f"{who} does not name it, closest is {closest(method, known)}; "
                                                f"used by {', '.join(places)}"))
    notes = [(trait, f"{module} has no task yet, so these names are not checked: {', '.join(methods)}")
             for (trait, module), methods in unplanned.items()]
    return mismatches, notes
