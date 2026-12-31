"""Write one GitHub issue per task.

    python3 blueprint/tools/issues.py                      write blueprint/issues/T001.md ... and issues.json, nothing leaves this machine
    python3 blueprint/tools/issues.py create               give every task its issue on GitHub, with labels and milestone
    python3 blueprint/tools/issues.py create T001          the same for one task
    python3 blueprint/tools/issues.py create T001 --fresh  the same, and open all its boxes

A task never gets two issues. An issue with the task id at the start of its title is taken over: title, text,
labels and milestone come from the plan, ticked boxes stay. So `create` can be stopped and started again, and
run again when the plan has changed.
"""

import re
import sys
from collections import defaultdict
from itertools import groupby

import common
from fragments import LOCAL_LAYERS
from github import GitHub, GitHubError, ticked_atoms

FOLDER = common.BLUEPRINT / "issues"
MAX_BODY = 60_000
COLOURS = {"module": "0d6b50", "phase": "4558b8", "role": "8c6a00", "risk": "b3261e"}
OURS = ("OWNER", "MEMBER", "COLLABORATOR")


# ---------------------------------------------------------------- Markdown

def code(text):
    """A code span, also for a text that holds backticks."""
    text = " ".join(str(text).split())
    return f"`` {text} ``" if "`" in text else f"`{text}`"


def prose(text):
    """Plain text that GitHub shows as it is: no tag, no mention of a person, no link to an issue."""
    parts = re.split(r"(`[^`]*`)", str(text))
    for i in range(0, len(parts), 2):  # the odd parts are code spans already
        parts[i] = parts[i].replace("<", "&lt;")
        parts[i] = re.sub(r"[\w.+-]*@[\w/.-]*\w|#\d+", lambda match: f"`{match[0]}`", parts[i])
    return "".join(parts)


def bullets(items, none):
    return "\n".join(f"- {code(item)}" for item in items) or none


# ---------------------------------------------------------------- the body

def atom_lines(atom):
    local = f" · {common.LEAN_LABEL}" if atom.get("layer") in LOCAL_LAYERS else ""
    lines = [f"- [ ] **{atom['id']}** {prose(atom['t'])} ({atom['role']}{local})"]
    lines += [f"  - {prose(line)}" for line in atom["do"]]
    lines += [f"  - Not {prose(wrong)}, but {prose(right)}." for wrong, right in atom["instead"]]
    if atom["needs"] == "person":
        lines.append("  - A person does this step.")
    lines.append(f"  - Writes: {', '.join(code(path) for path in atom['write'])}")
    lines.append(f"  - Proof: {code(atom['proof']['cmd'])} shows: {prose(atom['proof']['success'])}")
    return lines


def tests_first(task):
    testers = [atom for atom in task["atoms"] if atom["role"] == "tester" and atom.get("writesTests")]
    if not testers:
        return []
    lines = ["### Tests first", "Nobody builds before these proofs are red. A test must fail on its own check, not on a build error. "
             "The builder never changes a test file, and the auditor is a third person.", ""]
    for atom in testers:
        local = f" ({common.LEAN_LABEL})" if atom.get("layer") in LOCAL_LAYERS else ""
        lines.append(f"- **{atom['id']}**{local}, {len(atom['writesTests'])} tests: {code(atom['proof']['cmd'])} "
                     f"shows: {prose(atom['proof']['success'])}")
    return [*lines, ""]


def case_lines(rows, short):
    if not rows:
        return []
    lines = ["### Original test cases", f"<details><summary>{len(rows)} cases with their Rust tests</summary>", ""]
    for file, group in groupby(rows, key=lambda row: row["id"].split("#")[0]):
        group = list(group)
        lines += [f"**{code(file)}** to {code(group[0]['rust_file'])}", ""]
        if short:
            lines += [f"- {len(group)} cases, listed in {code('blueprint/ledger.csv')}", ""]
            continue
        for row in group:
            state = f", adapted: {prose(row['note'])}" if row["state"] == "adapted" else ""
            lines.append(f"- {row['id'].split('#')[1]}. {code(row['title'])} is {code(row['rust_test'])}{state}")
        lines.append("")
    return [*lines, "</details>", ""]


def completion_lines(task_id):
    return ["### Complete it", "A task is complete only when the page shows it.", "",
            f"1. Tick each atom when its proof is seen: {code(f'python3 blueprint/tools/sync.py tick {task_id}.A01')}",
            "2. All gates are green and the branch is merged.",
            f"3. Close and sync: {code(f'python3 blueprint/tools/sync.py complete {task_id}')}. It refuses while an atom is open or a task above is not closed.",
            f"4. Write {code('blueprint/progress/state.json')} to the page's database as {code('progress/state')}.",
            f"5. Read it back and see {task_id} as closed. The next task starts after that.", ""]


def body_of(task_id, task, titles, rows, short=False):
    """`(issue of T001)` stands for a number that is not known yet; see `link`."""
    layers = [common.LEAN_LABEL if layer in LOCAL_LAYERS else layer for layer in task["layers"]]
    needs = [f"- (issue of {dep}) {dep} {prose(titles[dep])}" for dep in task["deps"]]
    lines = [f"**Goal.** {prose(task['goal'])}", "", f"**Why it exists.** {prose(task['about'])}", "",
             f"**Done when.** {prose(task['dw'])}", "", f"**See it.** {code(task['demo'])}", "",
             f"**Branch.** {code(task['branch'])}", "", f"**Test layers.** {', '.join(layers) or 'none of its own'}", "",
             "### Needs", *(needs or ["Nothing. It can start now."]), "",
             "### Files it may write", bullets(task["files"], "None."), "",
             "### Original files to read", "They are read-only.", "", bullets(task["reads"], "None."), "",
             *tests_first(task), "### Atoms", "In this order. Each one has its full prompt on the blueprint page.", ""]
    for atom in task["atoms"]:
        lines += atom_lines(atom)
    lines += ["", *case_lines(rows, short), *completion_lines(task_id)]
    return "\n".join(lines).strip() + "\n"


def link(body, issue_map):
    """Put real issue numbers where they are known."""
    return re.sub(r"\(issue of (T\d{3})\)", lambda m: f"#{issue_map[m[1]]}" if m[1] in issue_map else m[0], body)


# ---------------------------------------------------------------- all issues

def make_issues(plan, ledger):
    """[{task, title, labels, milestone, body}] in plan order."""
    lines = {line["k"]: (phase, line) for phase in plan["phases"] for line in phase["tasks"]}
    titles = {task_id: line["t"] for task_id, (_, line) in lines.items()}
    rows = defaultdict(list)
    for row in ledger:
        rows[row["task"]].append(row)
    issues = []
    for task_id, (phase, line) in lines.items():
        task = plan["tasks"][task_id]
        body = body_of(task_id, task, titles, rows[task_id])
        if len(body) >= MAX_BODY:
            body = body_of(task_id, task, titles, rows[task_id], short=True)
        if len(body) >= MAX_BODY:
            raise ValueError(f"{task_id}: the issue has {len(body)} characters, {MAX_BODY} at most")
        labels = [f"module: {task['module']}", f"phase: {phase['id']}", f"role: {line['r']}"]
        if task["risk"] == "high":
            labels.append("risk: high")
        issues.append({"task": task_id, "title": f"{task_id} · {line['t']}", "labels": labels,
                       "milestone": f"{phase['id']} {phase['n']}", "body": body})
    return issues


def write_files(issues, folder=None):
    folder = folder or FOLDER
    folder.mkdir(parents=True, exist_ok=True)
    for old in folder.glob("T*.md"):
        old.unlink()
    for issue in issues:
        (folder / f"{issue['task']}.md").write_text(issue["body"], encoding="utf-8")
    common.write_json(folder / "issues.json", [{k: v for k, v in issue.items() if k != "body"} for issue in issues])


def find_issues(github, issue_map):
    """{task id: its issue on GitHub}. The task id is in the map, or at the start of the title: "T001: ..." or "T001 · ..."."""
    found, by_number = defaultdict(dict), {}
    for issue in github.issues():
        by_number[issue["number"]] = issue
        title = re.match(r"(T\d{3})(?::| ·)", issue["title"])
        if title and issue.get("author_association") in OURS:  # anybody can open an issue with our title
            found[title[1]][issue["number"]] = issue
    for task_id, number in issue_map.items():
        if number not in by_number:
            raise ValueError(f"GitHub does not show issue {number} of {task_id}, which issue-map.json names")
        found[task_id][number] = by_number[number]
    for task_id, issues in found.items():
        if len(issues) > 1:
            issues = {n: issue for n, issue in issues.items() if issue.get("state_reason") != "not_planned"} or issues
        if len(issues) > 1:
            raise ValueError(f"{task_id} has the issues {', '.join(map(str, sorted(issues)))}; close all but one as not planned")
        found[task_id] = next(iter(issues.values()))
    return dict(found)


def keep_ticks(body, old_body, task_id):
    """The new text with the boxes that are ticked in the old one."""
    for atom_id in ticked_atoms(old_body):
        if f"- [ ] **{atom_id}**" not in body:
            raise ValueError(f"the issue of {task_id} has a tick for {atom_id}, which the plan does not have")
        body = body.replace(f"- [ ] **{atom_id}**", f"- [x] **{atom_id}**")
    return body


def changes(wanted, issue):
    """The fields of an existing issue that differ from the plan. Labels of other people stay."""
    names = [label["name"] for label in issue["labels"]]
    others = [name for name in names if name.split(":")[0] not in COLOURS]
    now = {"title": issue["title"], "body": (issue["body"] or "").replace("\r\n", "\n"),
           "labels": sorted(names), "milestone": (issue["milestone"] or {}).get("number")}
    wanted = {**wanted, "labels": [*wanted["labels"], *others]}
    return {field: value for field, value in wanted.items() if (sorted(value) if field == "labels" else value) != now[field]}


def create_labels_and_milestones(github, issues):
    """Returns {milestone title: number}."""
    known_labels = {label["name"] for label in github.all("labels")}
    for label in sorted({label for issue in issues for label in issue["labels"]} - known_labels):
        github.call("POST", "labels", {"name": label, "color": COLOURS[label.split(":")[0]]})
    milestones = {item["title"]: item["number"] for item in github.all("milestones?state=all")}
    for title in dict.fromkeys(issue["milestone"] for issue in issues):
        if title not in milestones:
            milestones[title] = github.call("POST", "milestones", {"title": title})["number"]
    return milestones


def create(github, issues, map_path=None, only=None, fresh=False):
    """Give every task (or `only` one) exactly one issue with the text of the plan. Returns {task id: issue number}.

    An issue that exists is taken over and keeps its ticked boxes. `fresh` opens all boxes.
    """
    map_path = map_path or common.ISSUE_MAP
    issues = [issue for issue in issues if only in (None, issue["task"])]
    if not issues:
        raise ValueError(f"the plan has no task {only}")
    issue_map = common.read_json(map_path, {})
    existing = find_issues(github, issue_map)

    def text(issue, old):
        ticks_from = "" if old is None or fresh else old["body"]
        return link(keep_ticks(issue["body"], ticks_from, issue["task"]), issue_map)

    for issue in issues:
        text(issue, existing.get(issue["task"]))  # stops here, before the first write, when a tick has no atom
    milestones = create_labels_and_milestones(github, issues)

    def fields(issue, old=None):
        return {"title": issue["title"], "body": text(issue, old), "labels": issue["labels"], "milestone": milestones[issue["milestone"]]}

    for issue in issues:
        task_id = issue["task"]
        if task_id not in existing:
            existing[task_id] = github.call("POST", "issues", fields(issue))
        if task_id not in issue_map:
            issue_map[task_id] = existing[task_id]["number"]
            common.write_json(map_path, issue_map)
            print(f"{task_id} is issue {issue_map[task_id]}")
    # Second pass: issues that were taken over, and numbers that were not known when an issue was written.
    for issue in issues:
        path, old = f"issues/{issue_map[issue['task']]}", existing[issue["task"]]
        if changes(fields(issue, old), old):
            old = github.call("GET", path)  # somebody may have ticked a box since the start of this run
            changed = changes(fields(issue, old), old)
            github.call("PATCH", path, changed)
            print(f"{issue['task']}: wrote {', '.join(changed)}")
    return issue_map


def main(arguments, github=None):
    task_id = arguments[1] if len(arguments) > 1 else None
    fresh = arguments[2:] == ["--fresh"]
    if arguments[:1] not in ([], ["create"]) or (task_id and not re.fullmatch(r"T\d{3}", task_id)) or (arguments[2:] and not fresh):
        print(__doc__)
        return 2
    try:
        issues = make_issues(common.read_json(common.PLAN), common.read_ledger())
        write_files(issues)
        longest = max(issues, key=lambda issue: len(issue["body"]))
        print(f"{len(issues)} issues in {FOLDER}, the longest is {longest['task']} with {len(longest['body'])} characters")
        if arguments:
            print(f"{len(create(github or GitHub(), issues, only=task_id, fresh=fresh))} tasks have their issue on GitHub")
    except (OSError, ValueError, GitHubError) as error:
        print(f"error: {error}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
