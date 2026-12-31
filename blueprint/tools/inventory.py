#!/usr/bin/env python3
"""List every test case of the original services.

Reads the test files of the read-only bp-* repositories and writes
inventory/<service>.json and inventory/summary.json.

How it works: `mask` blanks comments, strings and regular expressions but keeps
every position, so the calls can be found with simple patterns in the masked text
and the titles can be read at the same position in the real text.
"""

import re
import subprocess
import sys

from common import INVENTORY, OUT_OF_SCOPE, PINS, missing_files, sources_folder, write_json

SKIPPED_FOLDERS = {"node_modules", "dist", ".git"}
CALL = re.compile(r"(?<![\w.$])(it|test|describe)((?:\.\w+)*)\s*(?=[(<`])")
LOOP = re.compile(r"\bfor\s*(?=\()|\.(?:forEach|map|flatMap)\s*(?=\()")
IMPORT = re.compile(r"import\s*(?:type\s*)?\{([^}]*)\}\s*from\s*['\"](\.[^'\"]+)['\"]")
HOOKS = {"beforeAll", "beforeEach", "afterAll", "afterEach", "step", "use", "extend", "setTimeout"}
PAIRS = {"(": ")", "[": "]", "{": "}"}
ESCAPES = {"n": "\n", "t": "\t", "r": "\r", "0": "\0", "b": "\b", "f": "\f", "v": "\v"}


# ---------------------------------------------------------------- reading text

def end_of_string(text, start):
    """Position after the string or template literal that opens at `start`."""
    quote = text[start]
    i = start + 1
    while i < len(text):
        if text[i] == "\\":
            i += 2
        elif quote == "`" and text.startswith("${", i):
            i = end_of_template_code(text, i + 2)
        elif text[i] == quote:
            return i + 1
        elif text[i] == "\n" and quote != "`":
            return start + 1  # an apostrophe in JSX text, not a string
        else:
            i += 1
    return i


def end_of_template_code(text, start):
    """Position after the `}` that closes a `${` whose code starts at `start`."""
    depth = 1
    i = start
    while i < len(text):
        if text[i] in "'\"`":
            i = end_of_string(text, i)
            continue
        depth += {"{": 1, "}": -1}.get(text[i], 0)
        i += 1
        if depth == 0:
            return i
    return i


def starts_regex(before):
    """True when a slash after the text `before` opens a regular expression, not a division."""
    before = before.rstrip()
    if not before or before[-1] in "(,=:[!&|?{};+*%~>":
        return True
    return re.search(r"\b(return|typeof|case|in|of|await)$", before[-12:]) is not None


def end_of_regex(text, start):
    in_class = False
    i = start + 1
    while i < len(text) and text[i] != "\n":
        if text[i] == "\\":
            i += 1
        elif text[i] == "[":
            in_class = True
        elif text[i] == "]":
            in_class = False
        elif text[i] == "/" and not in_class:
            return i + 1
        i += 1
    return i


def mask(text):
    """The same text with comments, strings and regular expressions blanked.

    Quotes stay, so a masked string still looks like a string.
    """
    out = []
    i = 0
    while i < len(text):
        char = text[i]
        if text.startswith("//", i):
            end = text.find("\n", i)
            end = len(text) if end < 0 else end
            out.append(" " * (end - i))
        elif text.startswith("/*", i):
            end = text.find("*/", i + 2)
            end = len(text) if end < 0 else end + 2
            out.append(blank(text[i:end]))
        elif char in "'\"`":
            end = end_of_string(text, i)
            out.append(char + blank(text[i + 1:end - 1]) + char if end > i + 1 else " ")
        elif char == "/" and not text.startswith("/>", i) and starts_regex("".join(out[-40:])):
            end = end_of_regex(text, i)
            out.append("/" + " " * (end - i - 2) + "/")
        else:
            end = i + 1
            out.append(char)
        i = end
    return "".join(out)


def blank(text):
    return re.sub(r"[^\n]", " ", text)


def closing(masked, start):
    """Position of the bracket that closes the one at `start`."""
    stack = []
    for i in range(start, len(masked)):
        if masked[i] in PAIRS:
            stack.append(PAIRS[masked[i]])
        elif stack and masked[i] == stack[-1]:
            stack.pop()
            if not stack:
                return i
    raise ValueError(f"bracket at {start} is never closed")


def split_top_level(masked, start, end):
    """Ranges between the commas that are not inside another bracket."""
    parts = []
    depth = 0
    begin = start
    for i in range(start, end):
        if masked[i] in "([{":
            depth += 1
        elif masked[i] in ")]}":
            depth -= 1
        elif masked[i] == "," and depth == 0:
            parts.append((begin, i))
            begin = i + 1
    parts.append((begin, end))
    return [(a, b) for a, b in parts if masked[a:b].strip()]


# ---------------------------------------------------------------- reading calls

def read_title(source):
    """The value of a title expression: a literal, or literals joined with +."""
    source = source.strip()
    pieces = []
    i = 0
    while i < len(source):
        if source[i] in "'\"`":
            end = end_of_string(source, i)
            pieces.append(unescape(source[i + 1:end - 1]))
            i = end
        elif source[i] in "+ \n\t":
            i += 1
        else:
            return source  # an expression, kept as it is written
    return "".join(pieces)


def unescape(body):
    def value(match):
        code = match.group(1)
        if code[0] in "ux" and len(code) > 1:
            return chr(int(code.strip("ux{}"), 16))
        return ESCAPES.get(code, "" if code == "\n" else code)

    return re.sub(r"\\(u\{[0-9a-fA-F]+\}|u[0-9a-fA-F]{4}|x[0-9a-fA-F]{2}|[\s\S])", value, body)


def count_rows(text, masked, start, end):
    """How many rows a literal table has, or None when code computes it."""
    start += len(masked[start:end]) - len(masked[start:end].lstrip())
    name = re.fullmatch(r"\s*([A-Za-z_$][\w$]*)\s*", masked[start:end])
    if name:
        declared = re.search(rf"\bconst\s+{re.escape(name[1])}\b[^=;]*=\s*(?=\[)", masked)
        if not declared:
            return None
        start, end = declared.end(), len(masked)
    if masked[start] != "[":
        return None
    close = closing(masked, start)
    rest = masked[close + 1:end]
    if name:  # `const X = [...]` may be followed by .map(...) that changes the count
        rest = rest.split(";")[0]
    if re.search(r"\.\s*(filter|flatMap|concat|slice)", rest):
        return None
    parts = split_top_level(masked, start + 1, close)
    if any(masked[a:b].strip().startswith("...") for a, b in parts):
        return None
    return len(parts)


def count_template_rows(body):
    """Rows of an it.each`a | b` table: the lines after the heading."""
    return len([line for line in body.split("\n") if line.strip()]) - 1


def read_call(text, masked, match):
    """One it/test/describe call as a dictionary, or None when it defines nothing."""
    kind, chain = match[1], [part for part in match[2].split(".") if part]
    if any(part in HOOKS for part in chain):
        return None
    if "describe" in chain:
        kind = "describe"
    i = match.end()
    if masked[i] == "<":  # a type argument, up to the bracket or template after it
        i = re.compile(r">\s*(?=[(`])").search(masked, i).end()
    table, rows = False, None
    if chain and chain[-1] in ("each", "for", "skipIf", "runIf"):
        table = chain[-1] in ("each", "for")
        if masked[i] == "`":
            end = end_of_string(text, i)
            rows = count_template_rows(text[i + 1:end - 1])
        else:
            end = closing(masked, i) + 1
            if table:
                rows = count_rows(text, masked, i + 1, end - 1)
        opened = re.compile(r"\s*\(").match(masked, end)
        if not opened:
            return None
        i = opened.end() - 1
    end = closing(masked, i)
    arguments = split_top_level(masked, i + 1, end)
    if len(arguments) < 2 or not masked[arguments[0][0]:].lstrip().startswith(("'", '"', "`")):
        if kind == "it" or table:
            title = text[slice(*arguments[0])] if arguments else ""
        else:
            return None  # test.skip(condition) and similar calls inside a test
    else:
        title = text[slice(*arguments[0])]
    return {"kind": "describe" if kind == "describe" else "case", "start": match.start(), "end": end,
            "title": read_title(title), "table": table, "rows": rows}


def loop_ranges(masked):
    """Ranges of the bodies of for, forEach and map, where one `it` makes many cases."""
    ranges = []
    for match in LOOP.finditer(masked):
        end = closing(masked, match.end())
        if match[0].startswith("for"):
            body = re.compile(r"\s*\{").match(masked, end + 1)
            end = closing(masked, body.end() - 1) if body else masked.find(";", end)
        ranges.append((match.start(), end))
    return ranges


def cases_in(text):
    """The cases of one source text, in order, with their position."""
    masked = mask(text)
    calls = [call for call in (read_call(text, masked, m) for m in CALL.finditer(masked)) if call]
    groups = [call for call in calls if call["kind"] == "describe"]
    loops = loop_ranges(masked)
    cases = []
    for call in calls:
        if call["kind"] != "case":
            continue
        around = [g for g in groups if g["start"] < call["start"] < g["end"]]
        looped = any(a < call["start"] < b for a, b in loops)
        tables = [item for item in [*around, call] if item["table"]]
        rows = None
        if tables and not looped and all(item["rows"] is not None for item in tables):
            rows = 1
            for item in tables:
                rows *= item["rows"]
        cases.append({"start": call["start"], "title": call["title"],
                      "describe": [g["title"] for g in around],
                      "table": bool(tables) or looped, "rows": rows})
    return cases


# ---------------------------------------------------------------- shared suites

def shared_suites(path, text):
    """Functions imported from a helper file that define cases when they are called.

    The storage and mail contracts work like this: the test file only calls
    `storageContract('memory bucket', ...)` and the cases live in the helper.
    """
    suites = {}
    for names, target in IMPORT.findall(text):
        helper = (path.parent / target).with_suffix(".ts")
        if not helper.exists():
            continue
        helper_text = helper.read_text(encoding="utf-8", errors="replace")
        masked = mask(helper_text)
        for name in re.findall(r"[\w$]+", names):
            found = re.search(rf"\bfunction\s+{re.escape(name)}\s*(?=\()", masked)
            if not found:
                continue
            opened = re.compile(r"\{").search(masked, closing(masked, found.end()))
            body = (opened.start(), closing(masked, opened.start()))
            cases = [c for c in cases_in(helper_text) if body[0] < c["start"] < body[1]]
            if cases:
                parameter = re.match(r"\(\s*([\w$]+)", masked[found.end():])
                suites[name] = (helper, parameter[1] if parameter else "", cases)
    return suites


def cases_of_file(path):
    """The cases of one test file, with the cases of the shared suites it calls."""
    text = path.read_text(encoding="utf-8", errors="replace")
    masked = mask(text)
    cases = cases_in(text)
    for name, (helper, parameter, shared) in shared_suites(path, text).items():
        for match in re.finditer(rf"(?<![\w.$]){re.escape(name)}\s*\(", masked):
            first = split_top_level(masked, match.end(), closing(masked, match.end() - 1))[0]
            value = read_title(text[slice(*first)])
            for case in shared:
                titles = [t.replace("${" + parameter + "}", value) for t in case["describe"]]
                cases.append({**case, "start": match.start(), "describe": titles, "helper": helper})
    return sorted(cases, key=lambda case: case["start"])  # sorted() keeps equal positions in order


# ---------------------------------------------------------------- pinned sources

def read_pins(path=PINS):
    """Lines of `repository branch commit` as {repository: commit}."""
    lines = [line.split() for line in path.read_text(encoding="utf-8").splitlines() if line.strip()]
    return {repository: commit for repository, _branch, commit in lines}


def current_commit(repository):
    result = subprocess.run(["git", "-C", str(repository), "rev-parse", "HEAD"],
                            capture_output=True, text=True)
    return result.stdout.strip()


def wrong_checkouts(folder, pins):
    """One message for every repository that is missing or not at its pinned commit."""
    errors = []
    for repository, commit in pins.items():
        if not (folder / repository).is_dir():
            errors.append(f"{repository} is missing in {folder}")
        elif current_commit(folder / repository) != commit:
            errors.append(f"{repository} is not at its pinned commit {commit}")
    return errors


# ---------------------------------------------------------------- output

def test_files(repository):
    for path in sorted(repository.rglob("*")):
        if SKIPPED_FOLDERS & set(path.relative_to(repository).parts):
            continue
        if path.name.endswith((".test.ts", ".spec.ts", ".test.tsx", ".spec.tsx", ".test.mjs")):
            yield path


def inventory_of(repository):
    service = repository.name.removeprefix("bp-")
    rows = []
    for path in test_files(repository):
        file = path.relative_to(repository).as_posix()
        for n, case in enumerate(cases_of_file(path), start=1):
            row = {"id": f"{service}/{file}#{n}", "file": file, "n": n, "title": case["title"],
                   "describe": case["describe"], "table": case["table"], "rows": case["rows"]}
            if "helper" in case:  # the case is written in this shared helper file
                row["helper"] = case["helper"].resolve().relative_to(repository.resolve()).as_posix()
            rows.append(row)
    return service, rows


def main():
    if missing_files(PINS):
        print(missing_files(PINS))
        return 1
    folder, pins = sources_folder(), read_pins()
    errors = wrong_checkouts(folder, pins)
    if errors:
        print("\n".join(f"error: {error}" for error in errors))
        return 1
    summary = {"total": 0, "tables": 0, "files": 0, "services": {}}
    for name in sorted(pins):
        service, rows = inventory_of(folder / name)
        files = {path.relative_to(folder / name).as_posix(): 0 for path in test_files(folder / name)}
        for row in rows:
            files[row["file"]] += 1
        for file, count in files.items():
            if count == 0:
                print(f"warning: no case found in {service}/{file}")
        write_json(INVENTORY / f"{service}.json", rows)
        tables = sum(row["table"] for row in rows)
        scope = "out" if service in OUT_OF_SCOPE else "in"
        summary["services"][service] = {"scope": scope, "total": len(rows), "tables": tables, "files": files}
        if scope == "in":  # the totals count only what the monolith must prove
            summary["total"] += len(rows)
            summary["tables"] += tables
            summary["files"] += len(files)
        print(f"{service:18} {len(rows):5} cases in {len(files):3} files, {tables:3} tables, scope {scope}")
    write_json(INVENTORY / "summary.json", summary)
    print(f"{'in scope':18} {summary['total']:5} cases in {summary['files']:3} files, {summary['tables']:3} tables")
    return 0


if __name__ == "__main__":
    sys.exit(main())
