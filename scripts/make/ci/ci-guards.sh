#!/usr/bin/env bash
# Lists the guard files that the last commit changes against its first parent. On a pull
# request that is everything the branch changes. It is never red for what it finds: the
# reviewer reads the list.
set -euo pipefail

guard_files=(
    .github/ scripts/make/ docker/ app/tests/platform_ci/
    Makefile rust-toolchain.toml .gitleaks.toml .gitleaksignore
    ':(glob)compose*.yaml'
    ':(glob)**/Cargo.toml'
    ':(glob)**/build.rs'
)

# Everything goes to the summary of GitHub, or to the screen when there is none.
if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
    exec >> "$GITHUB_STEP_SUMMARY"
fi

# 1 means that there is no such commit, any other number that git failed.
code=0
git rev-parse --verify --quiet 'HEAD^1' > /dev/null || code=$?
if [ "$code" -eq 1 ]; then
    echo "Guard files: nothing to compare, this is the first commit."
    exit 0
elif [ "$code" -ne 0 ]; then
    echo "git failed with $code" >&2
    exit "$code"
fi

# One name in each line, also when it holds a line end, and without the signs that would
# hide a part of the summary.
files=$(git diff --name-only --no-renames -z 'HEAD^1' HEAD -- "${guard_files[@]}" |
    tr '\001-\037\177' ' ' | tr '\0' '\n' | tr -d '`<|')
if [ -z "$files" ]; then
    echo "Guard files: none changed."
else
    echo "Guard files that changed, for the reviewer to read:"
    echo
    sed 's/^/- `/; s/$/`/' <<< "$files"
fi
