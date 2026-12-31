#!/usr/bin/env bash
# Measures the lines that the tests of each crate cover and writes one table for all.
set -euo pipefail

target=80
exit_code=0
measured=0
table='| Crate | Lines | Limit | Result |
| --- | --- | --- | --- |'

has_code() { # <folder of a crate>
    [ -d "$1/src" ] && grep -RqF 'fn ' "$1/src"
}

for folder in app crates/* modules/*; do
    # Without any crate in it, crates/* stays as it is.
    if [ ! -f "$folder/Cargo.toml" ]; then
        continue
    fi
    name=${folder##*/}
    # The same limits as in the Makefile.
    case $name in
    identity | gateway | payments | fiscal) limit=95 ;;
    *) limit=75 ;;
    esac

    if has_code "$folder"; then
        measured=$((measured + 1))
        code=0
        output=$(make -f Makefile coverage "m=$name" 2>&1) || code=$?
        printf '%s\n' "$output"
        # The row TOTAL holds regions, functions and lines, each as: all, missed, percent.
        lines=$(awk '$1 == "TOTAL" { lines = $10 } END { print lines }' <<< "$output")
        lines=${lines%\%}
        if [ "$code" -ne 0 ] || [[ ! $lines =~ ^[0-9]+\.[0-9]+$ ]] || [ "${lines%.*}" -lt "$limit" ]; then
            result=FAIL
            exit_code=1
        elif [ "${lines%.*}" -lt "$target" ]; then
            result='under target'
        else
            result=ok
        fi
    else
        # llvm-cov ends with an error on a crate without code.
        lines=-
        result='no code yet'
    fi
    table+=$'\n'"| \`${name//[\`<|]/}\` | ${lines:--} | $limit | $result |"
done

if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
    printf '%s\n' "$table" >> "$GITHUB_STEP_SUMMARY"
else
    printf '%s\n' "$table"
fi

if [ "$measured" -eq 0 ]; then
    echo "Coverage: no crate was measured."
    exit_code=1
fi
exit "$exit_code"
