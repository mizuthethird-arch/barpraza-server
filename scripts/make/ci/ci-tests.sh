#!/usr/bin/env bash
# Runs all tests of one kind, once with default threads and once with one thread:
# ci-tests.sh unit | integration | smoke | e2e
set -euo pipefail

kind=${1:-}
case "$#:$kind" in
1:unit | 1:integration | 1:smoke | 1:e2e) ;;
*)
    echo "use: ci-tests.sh unit | integration | smoke | e2e"
    exit 2
    ;;
esac

# The name of a test file decides about its kind.
kind_of() { # <name of a test file>
    case $1 in
    unit_*) echo unit ;;
    smoke) echo smoke ;;
    e2e_*) echo e2e ;;
    *) echo integration ;;
    esac
}

# What has to run, as cargo prints it: the path inside the crate. Two crates can have the
# same path, then it stands here twice.
expected=()
options=()
files=0
shopt -s nullglob
for crate in app crates/* modules/*; do
    for file in "$crate"/tests/*.rs "$crate"/tests/*/main.rs; do
        path=${file#"$crate/"}
        name=${path#tests/}
        name=${name%/main.rs}
        name=${name%.rs}
        if [ "$(kind_of "$name")" = "$kind" ]; then
            expected+=("$path")
            options+=(--test "$name")
            files=$((files + 1))
        fi
    done
    if [ "$kind" = unit ]; then
        for file in "$crate"/src/{lib,main}.rs "$crate"/src/bin/*.rs "$crate"/src/bin/*/main.rs; do
            if [ -f "$file" ]; then
                expected+=("${file#"$crate/"}")
            fi
        done
    fi
done

log=$(mktemp)
trap 'rm -f "$log"' EXIT
result=ok

fail() {
    echo "$kind tests: $1"
    result=FAIL
}

# cargo is never started again after a red test: a second try would hide a race.
run_cargo() { # <threads> <options of cargo test>
    local threads=$1
    shift
    env "$threads" cargo test --workspace --locked --no-fail-fast "$@" 2>&1 | tee -a "$log" ||
        fail "cargo ended with an error"
}

# The path of each file that ran and has a result line of its own.
files_that_ran() {
    awk '
        $1 == "Running" { path = ($2 == "unittests") ? $3 : $2 }
        $1 == "Doc-tests" { path = "" }
        /^test result: / && path != "" { print path; path = "" }
    ' "$log"
}

check_log() {
    if grep -qE '^test result: .* [1-9][0-9]* ignored' "$log"; then
        fail "a test is ignored"
    fi
    local missing
    missing=$(comm -23 <(printf '%s\n' "${expected[@]}" | sort) <(files_that_ran | sort))
    if [ -n "$missing" ]; then
        fail "these files did not run:"
        sed 's/^/- /' <<< "$missing"
    fi
}

tests=0
if [ "${#expected[@]}" -gt 0 ]; then
    for threads in RUST_TEST_THREADS=1 --unset=RUST_TEST_THREADS; do
        : > "$log"
        if [ "$kind" = unit ]; then
            run_cargo "$threads" --lib --bins "${options[@]}"
            # cargo takes --doc only alone.
            run_cargo "$threads" --doc
        else
            run_cargo "$threads" "${options[@]}"
        fi
        check_log
    done
    # The log holds the last run, the one with default threads.
    tests=$(awk '/^test result: / { sum += $4 } END { print sum + 0 }' "$log")
fi
if [ "$result" = ok ] && [ "$files" -eq 0 ] && [ "$tests" -eq 0 ]; then
    result='no test yet'
fi

table="| Kind | Files | Tests | Result |
| --- | --- | --- | --- |
| $kind | $files | $tests | $result |"
if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
    printf '%s\n' "$table" >> "$GITHUB_STEP_SUMMARY"
else
    printf '%s\n' "$table"
fi
[ "$result" != FAIL ]
