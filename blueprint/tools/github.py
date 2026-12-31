"""The one place that talks to GitHub, through the `gh` command."""

import json
import re
import subprocess
import time

from common import REPOSITORY

PAUSE_AFTER_WRITE = 1.5         # seconds; GitHub asks for at least one second between writes
WAITS = [60, 120, 240, 480, 960]  # seconds to wait when GitHub says "too many requests"


class GitHubError(Exception):
    """GitHub refused, or `gh` could not run."""


class GitHub:
    def __init__(self, repository=REPOSITORY, run=subprocess.run, sleep=time.sleep):
        self.repository, self.run, self.sleep = repository, run, sleep

    def call(self, method, path, body=None):
        """One request to the repository, repeated only when GitHub limits the rate."""
        command = ["gh", "api", "-X", method, f"repos/{self.repository}/{path}"]
        text = None
        if body is not None:
            command += ["--input", "-"]
            text = json.dumps(body)
        for wait in [*WAITS, None]:
            result = self.run(command, input=text, capture_output=True, text=True)
            if result.returncode == 0:
                if method != "GET":
                    self.sleep(PAUSE_AFTER_WRITE)
                return json.loads(result.stdout) if result.stdout.strip() else None
            limited = "HTTP 429" in result.stderr or ("HTTP 403" in result.stderr and "rate limit" in result.stderr.lower())
            if not limited or wait is None:
                raise GitHubError(f"{method} {path}: {result.stderr.strip() or 'gh failed'}")
            print(f"GitHub limits the rate, waiting {wait} seconds")
            self.sleep(wait)

    def all(self, path):
        """Every item of a list, 100 per page."""
        items, page = [], 1
        while True:
            found = self.call("GET", f"{path}{'&' if '?' in path else '?'}per_page=100&page={page}")
            items += found
            if len(found) < 100:
                return items
            page += 1

    def issues(self):
        return [issue for issue in self.all("issues?state=all") if "pull_request" not in issue]


def ticked_atoms(body):
    """The atom ids of all ticked boxes in the text of an issue."""
    return re.findall(r"^- \[[xX]\] \*\*(T\d{3}\.A\d{2,3})\*\*", body or "", re.MULTILINE)
