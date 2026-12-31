"""A stand-in for the `gh` command: it keeps labels, milestones and issues in memory. Nothing leaves the machine."""

import json
import re
from types import SimpleNamespace
from urllib.parse import parse_qs, urlsplit


class FakeGh:
    def __init__(self, issues=()):
        self.lists = {"labels": [], "milestones": [], "issues": list(issues)}
        self.writes, self.refusals = [], []  # refusals: error texts for the next calls
        self.after_write = None              # a function that changes an issue after a write

    def __call__(self, command, input=None, capture_output=True, text=True):
        assert command[:3] == ["gh", "api", "-X"], command
        if self.refusals:
            return SimpleNamespace(returncode=1, stdout="", stderr=self.refusals.pop(0))
        method, url = command[3], urlsplit(command[4])
        path = url.path.removeprefix("repos/mizuthethird-arch/barpraza-server/")
        body = json.loads(input) if input else None
        answer = self.answer(method, path, parse_qs(url.query), body)
        if method != "GET":
            self.writes.append((method, path, body))
        return SimpleNamespace(returncode=0, stdout=json.dumps(answer), stderr="")

    def stored(self, body):
        """Labels and a milestone are sent as names and a number, and come back as objects."""
        item = dict(body)
        if "labels" in item:
            item["labels"] = [{"name": name} for name in item["labels"]]
        if "milestone" in item:
            item["milestone"] = {"number": item["milestone"]}
        return item

    def answer(self, method, path, query, body):
        one = re.fullmatch(r"issues/(\d+)", path)
        if one:
            issue = next(i for i in self.lists["issues"] if i["number"] == int(one[1]))
            if method == "PATCH":
                issue.update(self.stored(body))
                if body.get("state") == "closed":
                    issue["closed_at"] = "2027-01-01T10:00:00Z"
                if self.after_write:
                    self.after_write(issue)
            return issue
        items = self.lists[path]
        if method == "GET":
            size, page = int(query["per_page"][0]), int(query["page"][0])
            return items[(page - 1) * size:page * size]
        item = {**self.stored(body), "number": len(items) + 1}
        if path == "issues":
            item.update(state="open", state_reason=None, closed_at=None, author_association="OWNER")
        items.append(item)
        return item


def issue(number, task_id, ticked=(), unticked=(), state="open", reason=None):
    lines = [f"- [x] **{atom}** done" for atom in ticked] + [f"- [ ] **{atom}** open" for atom in unticked]
    return {"number": number, "title": f"{task_id} · Demo", "body": "Text\r\n" + "\r\n".join(lines), "state": state, "state_reason": reason,
            "closed_at": "2027-01-01T09:00:00Z" if state == "closed" else None, "author_association": "OWNER"}
