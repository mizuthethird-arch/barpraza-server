"""How long the plan takes with a number of workers.

The hours of a task are its estimated run time with one worker, not a measured time. A worker has one
task at a time. A task starts when every task it needs is done and nobody writes one of its files.
Of the tasks that can start, the one with the longest chain behind it goes first.
"""

WORKERS = [4, 8, 12, 16]
GOALS = [("P07", "all code is proven"), ("P09", "the switch to the new server is done")]


def shared_paths(task, other):
    return sorted(set(task["files"]) & set(other["files"]))


def shared_files(task, other):
    """The files both tasks write. Two tasks may add different files to one folder."""
    return [path for path in shared_paths(task, other) if not path.endswith("/")]


def up_to(tasks, phase):
    """The tasks of all phases up to this one, and whatever they need."""
    wanted = {}

    def add(name):
        if name not in wanted:
            wanted[name] = tasks[name]
            for before in tasks[name]["deps"]:
                add(before)

    for name, task in tasks.items():
        if task["phase"] <= phase:
            add(name)
    return {name: task for name, task in tasks.items() if name in wanted}


def chains(tasks):
    """{task: (hours, tasks)} of the longest chain that starts with each task."""
    after = {name: [] for name in tasks}
    for name, task in tasks.items():
        for before in task["deps"]:
            after[before].append(name)
    found = {}

    def chain(name):
        if name not in found:
            hours, names = max((chain(following) for following in after[name]), key=lambda c: c[0], default=(0, []))
            found[name] = (tasks[name]["e"] + hours, [name, *names])
        return found[name]

    for name in tasks:
        chain(name)
    return found


def longest_chain(tasks):
    return max(chains(tasks).values(), key=lambda chain: chain[0], default=(0, []))


def run_time(tasks, workers):
    """Hours until the last task ends."""
    chain = chains(tasks)
    waiting = sorted(tasks, key=lambda name: (-chain[name][0], name))
    running, done, now = {}, set(), 0  # running: {task: its end}
    while waiting or running:
        for name in list(waiting):
            task = tasks[name]
            if len(running) < workers and done.issuperset(task["deps"]) and not any(shared_files(task, tasks[r]) for r in running):
                running[name] = now + task["e"]
                waiting.remove(name)
        now = min(running.values())
        done |= {name for name, end in running.items() if end == now}
        running = {name: end for name, end in running.items() if end > now}
    return now


def timing(tasks):
    """The run times for plan.json and the page."""
    goals = []
    for phase, name in GOALS:
        part = up_to(tasks, phase)
        hours, names = longest_chain(part)
        goals.append({"until": phase, "name": name, "tasks": len(part), "hours": sum(task["e"] for task in part.values()),
                      "chain": {"hours": hours, "tasks": names},
                      "workers": {str(workers): run_time(part, workers) for workers in WORKERS}})
    return goals
