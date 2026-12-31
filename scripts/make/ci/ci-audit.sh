#!/usr/bin/env bash
# Looks for known advisories of the packages in Cargo.lock. A warning is red too.
set -euo pipefail

code=0
output=$(cargo audit --deny warnings 2>&1) || code=$?
printf '%s\n' "$output"

if [ "$code" -ne 0 ]; then
    echo "Packages: cargo audit ended with $code."
    exit 1
fi
# Not `printf | grep -q`: grep stops at its hit, printf fails, and the hit is lost.
if ! grep -qF 'Scanning Cargo.lock for vulnerabilities' <<< "$output"; then
    echo "Packages: cargo audit did not read Cargo.lock."
    exit 1
fi
