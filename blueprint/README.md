# The blueprint

The plan of the refactor: tasks, atoms and the place of every original test case.

| Path | What it is | Written by |
|---|---|---|
| `plan.json`, `ledger.csv`, `task-ids.json` | The whole plan, one row per original case, the fixed task numbers | `assemble.py` |
| `site/` | The page and its data files | `page.py` |
| `issues/`, `issue-map.json` | One text per GitHub issue, and the issue number of every task | `issues.py` |
| `progress/state.json` | What is done, read from GitHub | `sync.py` |

The tools need Python 3.11 or newer and nothing else. `issues.py create` and `sync.py` also need `gh` with a login.

## Build the page and the issue texts

```sh
python3 blueprint/tools/page.py      # build the page, with the progress of progress/state.json
python3 blueprint/tools/issues.py    # write the issue texts, nothing leaves this machine
```

## Create the issues

```sh
python3 blueprint/tools/issues.py create T001    # one issue, to look at it first
python3 blueprint/tools/issues.py create         # all of them
```

It creates the missing labels, milestones and issues, and then links the dependencies. A task never gets two issues:
an issue whose title starts with the task id, such as "T001: ..." or "T001 · ...", is taken over. Its title, text, labels
and milestone come from the plan, and its ticked boxes stay. `create T001 --fresh` opens all boxes of that one issue.

So the command can be stopped and started again, and run again when the plan has changed. A text that somebody wrote
into an issue by hand is replaced, so write a comment instead. Commit `issue-map.json` afterwards and build the page
again, so that the page has the links.

## Work and sync

```sh
python3 blueprint/tools/sync.py tick T012.A03     # the proof of this atom was seen
python3 blueprint/tools/sync.py complete T012     # all atoms ticked, gates green, branch merged
python3 blueprint/tools/sync.py                   # read all issues again
```

`complete` refuses while an atom is open or a task it needs is not closed. Each command writes
`progress/state.json`. Write that file to the page's database as the document `progress/state` and read it back:
only then does the page show the change. An issue closed as "not planned" does not count as done.

## Change the plan

The plan is put together from working files that are not in the public repository: `BRIEF.md` (the rules for the
authors), `fragments/` (the plan as they write it), `sources.txt` (the commits of the original repositories) and
`inventory/` (every test case of the original services). Without them `assemble.py` and `inventory.py` only say so.
Everything else works from `plan.json` and `ledger.csv`.

```sh
python3 blueprint/tools/assemble.py --fragment money   # check one fragment, write nothing
python3 blueprint/tools/assemble.py                    # check everything and write the plan
```

`assemble.py` writes nothing while there is an error. It prints the tasks, atoms and cases of every module:
compare them with the last run, a number that fell is lost work. Task numbers never change, so keep `task-ids.json`.

It also prints how long the plan takes with 4, 8, 12 and 16 workers, and the longest chain of tasks. These times
come from the estimated hours of the tasks, nobody measured them. Two tasks that do not wait for each other may
not write the same file: that is an error, because both would change it at the same time.

Run `python3 blueprint/tools/inventory.py` only when `sources.txt` changes. It needs the original repositories at their
pinned commits, in the folder named by the variable `BP_SOURCES` or linked as `blueprint/sources`. Without them
`assemble.py` still works, but does not check that the files to read exist.

## Test the tools

```sh
python3 -m unittest discover -s blueprint/tools/tests
```

The tests use a stand-in for `gh`. They never call GitHub.
