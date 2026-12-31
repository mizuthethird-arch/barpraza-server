"""Read the GitHub issues and write blueprint/progress/state.json for the page.

    python3 blueprint/tools/sync.py                 read all issues
    python3 blueprint/tools/sync.py tick T012.A03   tick one atom, read it back, write the state
    python3 blueprint/tools/sync.py complete T012   close the issue of a finished task, read it back, write the state

The state file must then be written to the page's database as the document progress/state.
Only the issues in issue-map.json count. In a public repository anybody can open an issue with our title.
"""

import re
import sys
from datetime import datetime, timezone

import common
from github import GitHub, GitHubError, ticked_atoms


class Refused(Exception):
    """The step is not allowed yet."""


def is_done(issue):
    """Closed as completed. An issue closed as "not planned" is not done."""
    return issue["state"] == "closed" and issue.get("state_reason") != "not_planned"


def task_state(issue):
    done = is_done(issue)
    return {"issue": issue["number"], "state": "closed" if done else "open",
            "closedAt": issue.get("closed_at") if done else None, "atoms": ticked_atoms(issue.get("body"))}


def read_tasks(github, issue_map):
    """{task id: issue} for every task that has an issue."""
    by_number = {issue["number"]: issue for issue in github.issues()}
    missing = [task for task, number in issue_map.items() if number not in by_number]
    if missing:
        raise Refused("GitHub does not show the issues of " + ", ".join(missing))
    return {task: by_number[number] for task, number in sorted(issue_map.items())}


def write_state(issues, path):
    now = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    state = {"updatedAt": now, "tasks": {task: task_state(issue) for task, issue in issues.items()}}
    common.write_json(path, state)
    return state


def tick(github, issue_map, plan, atom_id, path):
    task_id = atom_id.split(".")[0]
    task = plan["tasks"].get(task_id)
    if not task or atom_id not in [atom["id"] for atom in task["atoms"]]:
        raise Refused(f"the plan has no atom {atom_id}")
    if task_id not in issue_map:
        raise Refused(f"{task_id} has no issue")
    issue_path = f"issues/{issue_map[task_id]}"
    body = github.call("GET", issue_path)["body"] or ""
    before = set(ticked_atoms(body))
    if atom_id not in before:
        new_body, count = re.subn(rf"^- \[ \] (\*\*{re.escape(atom_id)}\*\*)", r"- [x] \1", body, flags=re.MULTILINE)
        if count != 1:
            raise Refused(f"the issue of {task_id} has {count} open boxes for {atom_id}, not 1")
        github.call("PATCH", issue_path, {"body": new_body})
    issue = github.call("GET", issue_path)
    lost = (before | {atom_id}) - set(ticked_atoms(issue["body"]))
    if lost:
        raise Refused(f"read back without a tick for {', '.join(sorted(lost))}; somebody edited the issue at the same time, run it again")
    return write_state({**read_tasks(github, issue_map), task_id: issue}, path)


def complete(github, issue_map, plan, task_id, path):
    if task_id not in plan["tasks"]:
        raise Refused(f"the plan has no task {task_id}")
    if task_id not in issue_map:
        raise Refused(f"{task_id} has no issue")
    issues, task = read_tasks(github, issue_map), plan["tasks"][task_id]
    ticked = ticked_atoms(issues[task_id]["body"])
    unticked = [atom["id"] for atom in task["atoms"] if atom["id"] not in ticked]
    if unticked:
        raise Refused(f"{task_id} is not finished, open atoms: {', '.join(unticked)}")
    waiting = [dep for dep in task["deps"] if dep not in issues or not is_done(issues[dep])]
    if waiting:
        raise Refused(f"{task_id} needs tasks that are still open: {', '.join(waiting)}")
    issue_path = f"issues/{issue_map[task_id]}"
    if not is_done(issues[task_id]):
        github.call("PATCH", issue_path, {"state": "closed", "state_reason": "completed"})
    issue = github.call("GET", issue_path)
    if not is_done(issue):
        raise Refused(f"the issue of {task_id} still reads as open")
    # Read all again: another task may have been completed in the meantime.
    return write_state({**read_tasks(github, issue_map), task_id: issue}, path)


def main(arguments, github=None):
    github = github or GitHub()
    issue_map, plan = common.read_json(common.ISSUE_MAP, {}), common.read_json(common.PLAN, {"tasks": {}})
    try:
        if not issue_map:
            raise Refused("issue-map.json is missing or empty, create the issues first")
        if arguments == []:
            state = write_state(read_tasks(github, issue_map), common.STATE)
        elif len(arguments) == 2 and arguments[0] in ("tick", "complete"):
            step = tick if arguments[0] == "tick" else complete
            state = step(github, issue_map, plan, arguments[1], common.STATE)
        else:
            print(__doc__)
            return 2
    except (Refused, GitHubError) as error:
        print(f"refused: {error}")
        return 1
    tasks = state["tasks"].values()
    print(f"{sum(t['state'] == 'closed' for t in tasks)} of {len(tasks)} tasks done, "
          f"{sum(len(t['atoms']) for t in tasks)} atoms ticked, {state['updatedAt']}")
    print(f"Now write {common.STATE} to the page's database as progress/state, and read it back.")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
