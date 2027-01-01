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

a_test_failed() { # <output of make>
    grep -qE '^(test result: FAILED|error: test failed)' <<< "$1"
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
        code=0
        output=$(make -f Makefile coverage "m=$name" 2>&1) || code=$?
        printf '%s\n' "$output"
        # The row TOTAL holds regions, functions and lines, each as: all, missed, percent.
        # This takes the number of all lines and the percent from the last one.
        total=$(awk '$1 == "TOTAL" { total = $8 " " $10 } END { print total }' <<< "$output")
        lines=${total#* }
        lines=${lines%\%}
        # A crate with only traits has no line to measure, and llvm-cov ends with an error.
        # A failing test can print such a row itself.
        if [ "$total" = '0 -' ] && ! a_test_failed "$output"; then
            result='no code yet'
        elif [ "$code" -ne 0 ] || [[ ! $lines =~ ^[0-9]+\.[0-9]+$ ]] || [ "${lines%.*}" -lt "$limit" ]; then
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
    if [ "$result" != 'no code yet' ]; then
        measured=$((measured + 1))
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
