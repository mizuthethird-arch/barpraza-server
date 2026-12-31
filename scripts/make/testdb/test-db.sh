#!/bin/sh
# Starts the MySQL of the tests and waits until it answers. A second call changes nothing.
# Two worktrees that start it at the same moment can clash, so a failed start is tried again.
set -eu
for try in 1 2 3; do
    docker compose -p barpraza-test -f compose.test.yaml up -d --wait --no-recreate && exit 0
    status=$?
    if [ "$try" -lt 3 ]; then
        sleep 1
    fi
done
exit "$status"
