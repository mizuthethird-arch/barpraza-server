#!/usr/bin/env bash
# Looks for keys and passwords in every commit up to HEAD.
set -euo pipefail

# --remerge-diff shows what a merge itself changed, --text reads binary files too.
code=0
output=$(gitleaks git --no-banner --no-color --config .gitleaks.toml --redact \
    --ignore-gitleaks-allow --log-opts "--remerge-diff --text HEAD" 2>&1) || code=$?
printf '%s\n' "$output"

if [ "$code" -ne 0 ]; then
    echo "Leaks: gitleaks ended with $code. Its option --verbose shows the place on your machine."
    exit 1
fi
# gitleaks ends with 0 after an error of git, and after a scan of nothing.
# Not `printf | grep -q`: grep stops at its hit, printf fails, and the hit is lost.
if grep -q ' ERR ' <<< "$output"; then
    echo "Leaks: the scan had an error."
    exit 1
fi
if ! grep -qE '(^| )[1-9][0-9]* commits scanned' <<< "$output"; then
    echo "Leaks: no commit was scanned."
    exit 1
fi
