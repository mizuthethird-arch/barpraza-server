#!/usr/bin/env bash
# Lists the guard files and links that the last commit changes against its first parent. On
# a pull request that is everything the branch changes. It is never red for what it finds:
# the reviewer reads the list.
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

# The parents stand above the first empty line, and a message can hold such a line too. Not
# `git rev-parse HEAD^1`: it answers the same for a first commit and for a shallow clone.
commit=$(git cat-file commit HEAD)
header=${commit%%$'\n\n'*}
if ! grep -q '^parent ' <<< "$header"; then
    echo "Guard files: nothing to compare, this is the first commit."
    exit 0
fi

# One name in each line, also when it holds a line end. The signs that would hide a part of
# the summary become `?`, so a name made only of them is still listed.
one_in_each_line() {
    tr '\001-\037\177' ' ' | tr '\0' '\n' | tr '`<|' '???'
}

guards=$(git diff --name-only --no-renames -z 'HEAD^1' HEAD -- "${guard_files[@]}" | one_in_each_line)
# A link can take the place of a guard file, so each one counts. git prints a line with the
# modes before each name; the second mode is the new one, and 120000 is a link.
links=$(git diff --raw --no-renames -z 'HEAD^1' HEAD -- | one_in_each_line |
    awk 'NR % 2 == 1 { is_link = ($2 == "120000"); next } is_link')
files=$(printf '%s\n' "$guards" "$links" | sed '/^$/d' | LC_ALL=C sort -u)
if [ -z "$files" ]; then
    echo "Guard files: none changed."
else
    echo "Guard files that changed, for the reviewer to read:"
    echo
    sed 's/^/- `/; s/$/`/' <<< "$files"
fi
