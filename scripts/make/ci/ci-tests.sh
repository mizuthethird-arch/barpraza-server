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
    # A line end in a path must not start a new line: it could be an order to GitHub.
    echo "$kind tests: ${1//[[:cntrl:]]/ }"
    result=FAIL
}

# cargo builds these files by itself: tests/a.rs, tests/a/main.rs, the same below src/bin/,
# src/lib.rs and src/main.rs.
is_root() { # <path inside the crate>
    [[ $1 =~ ^((tests|src/bin)/[^./][^/]*(/main)?|src/(lib|main))\.rs$ ]]
}

# Is there a line `mod <name>;` for this file in a file of its module?
has_mod_line() { # <crate> <path inside the crate>
    local crate=$1 folder=${2%/*} name=${2##*/}
    name=${name%.rs}
    if [ "$name" = mod ]; then
        name=${folder##*/}
        folder=${folder%/*}
    fi
    # Any other sign cannot stand in a mod line, but it could mean something to grep.
    if [[ $name == *[![:alnum:]_]* ]]; then
        return 1
    fi
    local parents=("$crate/$folder"/{main,lib,mod}.rs)
    # In a root `mod x;` means the file beside it, not the one in the folder of its name.
    if ! is_root "$folder.rs"; then
        parents+=("$crate/$folder.rs")
    fi
    if [ "$folder" = tests ]; then
        parents+=("$crate"/tests/*.rs)
    fi
    local public='(pub[[:blank:]]*(\([^)]*\))?[[:blank:]]*)?'
    grep -qsE "^[[:blank:]]*${public}mod[[:blank:]]+(r#)?$name[[:blank:]]*;" "${parents[@]}"
}

find_links() {
    local folder
    for folder in app crates modules; do
        # -e follows a link, so only -L sees a broken one.
        if [ -e "$folder" ] || [ -L "$folder" ]; then
            find "$folder" -type l -print0 || return 1
        fi
    done
}

# A link can lead a search out of the repository, so the other searches run only without one.
has_no_links() {
    local links
    if ! find_links > "$log"; then
        fail "the search for links failed"
        return 1
    fi
    mapfile -d '' -t links < "$log"
    if [ "${#links[@]}" -gt 0 ]; then
        fail "a link is not allowed here:"
        printf -- '- %s\n' "${links[@]//[[:cntrl:]]/ }"
        return 1
    fi
}

# cargo never compiles a file that no mod line names, so a red test in it stays unseen.
check_mod_lines() { # <tests or src>
    local crate file lost=()
    for crate in app crates/* modules/*; do
        if [ ! -d "$crate/$1" ]; then
            continue
        fi
        find "$crate/$1" -name '*.rs' ! -type d -print0 > "$log" || fail "the search for files failed"
        while IFS= read -r -d '' file; do
            if ! is_root "${file#"$crate/"}" && ! has_mod_line "$crate" "${file#"$crate/"}"; then
                lost+=("$file")
            fi
        done < "$log"
    done
    if [ "${#lost[@]}" -gt 0 ]; then
        fail "no mod line names these files:"
        printf -- '- %s\n' "${lost[@]//[[:cntrl:]]/ }"
    fi
}

# A [[test]] can name a file outside of tests/, and this script would not know it.
check_own_targets() {
    local file
    for file in app/Cargo.toml crates/*/Cargo.toml modules/*/Cargo.toml; do
        if grep -qsE "^[[:blank:]]*\[\[[[:blank:]]*[\"']?test[\"']?[[:blank:]]*\]\]" "$file"; then
            fail "own test target: $file"
        fi
    done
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

case $kind in
unit)
    if has_no_links; then
        check_mod_lines src
    fi
    ;;
integration)
    if has_no_links; then
        check_mod_lines tests
        check_own_targets
    fi
    ;;
esac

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
