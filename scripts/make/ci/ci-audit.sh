#!/usr/bin/env bash
# Looks for known advisories of the packages in Cargo.lock. A warning is red too.
set -euo pipefail

code=0
output=$(cargo audit --deny warnings 2>&1) || code=$?
printf '%s\n' "$output"

# cargo audit only warns here and can end with 0, but it then misses packages that were taken back.
if grep -qF "couldn't update crates.io index" <<< "$output"; then
    echo "Packages: cargo audit could not update the index of crates.io."
    exit 1
fi
if [ "$code" -ne 0 ]; then
    echo "Packages: cargo audit ended with $code."
    exit 1
fi
# Not `printf | grep -q`: grep stops at its hit, printf fails, and the hit is lost.
if ! grep -qF 'Scanning Cargo.lock for vulnerabilities' <<< "$output"; then
    echo "Packages: cargo audit did not read Cargo.lock."
    exit 1
fi
