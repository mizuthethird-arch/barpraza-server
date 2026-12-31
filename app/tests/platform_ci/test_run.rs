//! `ci-tests.sh <kind>`: each kind of test runs in a step of its own, once with default
//! threads and once with one. `cargo` is a stand-in that runs a planted workspace.

use crate::planted::{Checked, Planted, Run, long_text};

const HEADER: &str = "| Kind | Files | Tests | Result |";

const KINDS: [&str; 4] = ["unit", "integration", "smoke", "e2e"];

/// What the planted workspace tests, with the kind it belongs to. Each file holds the number
/// of its tests. `doc-tests` stands for the tests in the documentation of a crate.
const TESTS: [(&str, &str); 25] = [
    ("unit", "app/src/lib.rs"),
    ("unit", "app/src/main.rs"),
    ("unit", "crates/kernel/src/lib.rs"),
    ("unit", "modules/venue/src/lib.rs"),
    ("unit", "modules/bare/src/main.rs"),
    ("unit", "app/src/bin/tool.rs"),
    ("unit", "crates/kernel/src/bin/deep/main.rs"),
    ("unit", "crates/kernel/doc-tests"),
    ("unit", "crates/kernel/tests/unit_rules.rs"),
    ("unit", "modules/venue/tests/unit_prices/main.rs"),
    ("smoke", "app/tests/smoke.rs"),
    ("smoke", "crates/kernel/tests/smoke.rs"),
    ("smoke", "modules/venue/tests/smoke/main.rs"),
    ("e2e", "app/tests/e2e_order.rs"),
    ("e2e", "modules/venue/tests/e2e_bill/main.rs"),
    ("integration", "crates/kernel/tests/errors.rs"),
    ("integration", "modules/venue/tests/errors.rs"),
    ("integration", "modules/venue/tests/races/main.rs"),
    // Names that only look like another kind.
    ("integration", "app/tests/unit.rs"),
    ("integration", "app/tests/units.rs"),
    ("integration", "app/tests/my_unit_rules.rs"),
    ("integration", "app/tests/smoke_login.rs"),
    ("integration", "app/tests/my_smoke.rs"),
    ("integration", "app/tests/e2e.rs"),
    ("integration", "app/tests/my_e2e_order.rs"),
];

/// Shared code of the tests. cargo does not run it.
const HELPERS: [&str; 4] = [
    "crates/kernel/tests/common/mod.rs",
    "crates/kernel/tests/unit_data/rows.rs",
    "modules/venue/tests/e2e_data/mod.rs",
    "modules/venue/tests/smoke_data/table.sql",
];

/// Chooses the files as cargo does and writes down each one that runs. With one thread it
/// prints twice the number of tests, so the two runs can be told apart.
/// cargo prints the names of the files to stderr, and the tests print to stdout.
/// A test plants a fault with the answer `<threads>/<file>`: another result line, `did not
/// run`, `another file ran: <path>` or `error: ...`. Beside an answer `<threads>/<file>.once`
/// it is used only one time.
const CARGO_STAND_IN: &str = r#"#!/bin/sh
threads=${RUST_TEST_THREADS-default}
echo "$threads: cargo $*" >> "$CALLS_FILE"
code=0
stop() { echo "error: $1" >&2; exit 101; }

all=yes; lib=; bins=; doc=; names=; found=
while [ $# -gt 0 ]; do
    case "$1" in
    test | --workspace | --locked | --no-fail-fast) ;;
    --lib) lib=yes; all= ;;
    --bins) bins=yes; all= ;;
    --doc) doc=yes; all= ;;
    --test) names="$names $2"; all=; shift ;;
    --test=*) names="$names ${1#--test=}"; all= ;;
    *) stop "the stand-in for cargo does not know $1" ;;
    esac
    shift
done
[ -z "$doc" ] || [ -z "$lib$bins$names" ] || stop "Can't mix --doc with other target selecting options"

run() { # <what cargo prints> <file with the number of its tests>
    [ -f "$2" ] || return 0
    line=$1
    good="test result: ok. $(cat "$2") passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s"
    # With one thread: "ok. 3 passed" becomes "ok. 6 passed".
    [ "$threads" = default ] || good=$(echo "$good" | sed "s/ok. [0-9]*/ok. $(($(cat "$2") * 2))/")
    text=$good
    planted="$ANSWERS/$threads/$2"
    if [ -f "$planted.txt" ]; then
        text=$(cat "$planted.txt")
        [ "$(cat "$planted.code")" = 0 ] || code=$(cat "$planted.code")
        [ ! -f "$planted.once.txt" ] || rm "$planted".*
    fi
    case "$text" in
    "did not run") return 0 ;;
    "another file ran: "*) line="  Running ${text#*: } (target/planted)"; text=$good ;;
    error*) echo "$text" >&2; return 0 ;;
    esac
    echo "$threads ran $2" >> "$CALLS_FILE"
    printf '%s\n' "   $line" >&2
    printf '\nrunning the tests\ntest counts_2_ignored_tests ... ok\n\n%s\n\n' "$text"
}
is_chosen() { # <name of a test file>
    [ -z "$all" ] || return 0
    # cargo compares a name such as unit_* itself, so the shell must not look for files.
    set -f
    for name in $names; do
        case "$1" in $name) set +f; found=yes; return 0 ;; esac
    done
    set +f
    return 1
}

for crate in app crates/* modules/*; do
    [ -z "$all$lib" ] || run "  Running unittests src/lib.rs (target/planted)" "$crate/src/lib.rs"
    for file in "$crate"/src/main.rs "$crate"/src/bin/*.rs "$crate"/src/bin/*/main.rs; do
        [ -z "$all$bins" ] || run "  Running unittests ${file#"$crate/"} (target/planted)" "$file"
    done
    for file in "$crate"/tests/*.rs "$crate"/tests/*/main.rs; do
        [ -f "$file" ] || continue
        path=${file#"$crate/tests/"}
        name=${path%/main.rs}
        if is_chosen "${name%.rs}"; then
            run "  Running tests/$path (target/planted)" "$file"
        fi
    done
done
[ -z "$names" ] || [ -n "$found" ] || stop "no test target matches$names"
for crate in app crates/* modules/*; do
    [ -z "$all$doc" ] || run "Doc-tests ${crate##*/}" "$crate/doc-tests"
done
exit "$code"
"#;

/// Four crates without a test. One of them has no src/lib.rs.
fn empty_workspace(name: &str) -> Checked<Planted> {
    let planted = Planted::new(name)?;
    let members = "[workspace]\nmembers = [\"app\", \"crates/*\", \"modules/*\"]\n";
    planted.write("Cargo.toml", members)?;
    for folder in ["app", "crates/kernel", "modules/venue"] {
        add_crate(&planted, folder)?;
    }
    planted.write("app/src/main.rs", "0")?;
    planted.write("modules/bare/Cargo.toml", "")?;
    planted.write("modules/bare/src/main.rs", "0")?;
    for file in HELPERS {
        planted.write(file, "")?;
    }
    planted.stand_in("cargo", CARGO_STAND_IN)?;
    Ok(planted)
}

fn add_crate(planted: &Planted, folder: &str) -> Checked {
    planted.write(&format!("{folder}/Cargo.toml"), "")?;
    planted.write(&format!("{folder}/src/lib.rs"), "0")
}

/// The same crates with three tests in each place.
fn workspace(name: &str) -> Checked<Planted> {
    workspace_without(name, "")
}

fn workspace_without(name: &str, missing_kind: &str) -> Checked<Planted> {
    let planted = empty_workspace(name)?;
    for (kind, file) in TESTS {
        if kind != missing_kind {
            planted.write(file, "3")?;
        }
    }
    Ok(planted)
}

fn files_of(kind: &str) -> Vec<&'static str> {
    let of_kind = TESTS.iter().filter(|(its_kind, _)| *its_kind == kind);
    of_kind.map(|(_, file)| *file).collect()
}

/// Runs the script for one kind. The image sets RUST_TEST_THREADS.
fn run(planted: &Planted, kind: &str) -> Checked<Run> {
    planted.forget_calls()?;
    planted.run_script(
        &format!("ci-tests.sh {kind}"),
        &[("RUST_TEST_THREADS", "1")],
    )
}

/// The files that ran, such as `default ran app/tests/smoke.rs`.
fn files_that_ran(planted: &Planted) -> Checked<Vec<String>> {
    let mut calls = planted.calls()?;
    calls.retain(|call| call.contains(" ran "));
    calls.sort();
    Ok(calls)
}

/// The cells of the only row of this kind below the header: files, tests and result.
fn row_of(kind: &str, text: &str) -> Checked<[String; 3]> {
    let mut rows = Vec::new();
    for line in text.lines().skip_while(|line| *line != HEADER) {
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        if let ["", first, files, tests, result, ""] = cells[..]
            && first == kind
        {
            rows.push([files, tests, result].map(str::to_string));
        }
    }
    match <[_; 1]>::try_from(rows) {
        Ok([row]) => Ok(row),
        Err(rows) => Err(format!(
            "{} rows of {kind} below {HEADER} in: {text}",
            rows.len()
        )),
    }
}

#[test]
fn each_file_runs_in_the_step_of_its_kind_and_in_no_other() -> Checked {
    let planted = workspace("tests-kinds")?;
    for kind in KINDS {
        let run = run(&planted, kind)?;
        assert_eq!(run.code, Some(0), "{kind}: {}", run.text);
        let mut expected = Vec::new();
        for threads in ["1", "default"] {
            for file in files_of(kind) {
                expected.push(format!("{threads} ran {file}"));
            }
        }
        expected.sort();
        assert_eq!(files_that_ran(&planted)?, expected, "the files of {kind}");
    }
    Ok(())
}

#[test]
fn tests_run_with_default_threads_and_with_one() -> Checked {
    let planted = workspace("tests-calls")?;
    for kind in KINDS {
        let run = run(&planted, kind)?;
        assert_eq!(run.code, Some(0), "{kind}: {}", run.text);
        let mut calls = planted.calls()?;
        calls.retain(|call| call.contains(": cargo "));
        for threads in ["default", "1"] {
            let start = format!("{threads}: cargo test ");
            let has_call = calls.iter().any(|call| call.starts_with(&start));
            assert!(has_call, "{kind} has no run {threads}: {calls:?}");
        }
        for call in calls {
            for option in ["--workspace", "--locked", "--no-fail-fast"] {
                let has_option = call.split(' ').any(|word| word == option);
                assert!(has_option, "{kind}: a call without {option}: {call}");
            }
        }
    }
    Ok(())
}

#[test]
fn row_of_each_kind_counts_its_files_and_tests() -> Checked {
    let planted = workspace("tests-rows")?;
    for kind in KINDS {
        let run = run(&planted, kind)?;
        assert_eq!(run.code, Some(0), "{kind}: {}", run.text);
        let printed = planted.run_script_with(&format!("ci-tests.sh {kind}"), &[], false)?;
        for text in [run.summary, printed.text] {
            let [files, tests, result] = row_of(kind, &text)?;
            // The tests inside src/ and the doc tests count only as tests.
            let all = files_of(kind);
            let in_tests = all.iter().filter(|file| file.contains("/tests/")).count();
            assert_eq!(files, in_tests.to_string(), "the files in: {text}");
            assert_eq!(tests, (3 * all.len()).to_string(), "the tests in: {text}");
            assert_eq!(result, "ok", "the result in: {text}");
        }
    }
    Ok(())
}

/// Each fault stands once in the run with default threads and once in the other one.
#[test]
fn faults_of_a_run_are_red() -> Checked {
    let ignored = "test result: ok. 2 passed; 0 failed; 1 ignored;";
    let long_ignored = format!("{ignored}\n{}", long_text());
    let good = "test result: ok. 3 passed; 0 failed; 0 ignored;";
    let faults: [(&str, &str, i32, &[&str]); 11] = [
        (
            "a failing test",
            "test result: FAILED. 2 passed; 1 failed; 0 ignored;",
            101,
            &[
                "app/src/lib.rs",
                "crates/kernel/doc-tests",
                "app/tests/smoke.rs",
                "app/tests/e2e_order.rs",
                "modules/venue/tests/errors.rs",
            ],
        ),
        ("an error of cargo", good, 101, &["app/tests/smoke.rs"]),
        (
            "a killed cargo",
            good,
            137,
            &["app/src/lib.rs", "app/tests/smoke.rs"],
        ),
        // Only the doc tests may not build.
        (
            "a build error",
            "error: could not compile",
            101,
            &["crates/kernel/doc-tests"],
        ),
        (
            "an ignored test",
            ignored,
            0,
            &[
                "app/src/main.rs",
                "crates/kernel/doc-tests",
                "modules/venue/tests/races/main.rs",
            ],
        ),
        (
            "an ignored test in a long output",
            &long_ignored,
            0,
            &["app/tests/smoke.rs"],
        ),
        (
            "ten ignored tests",
            "test result: ok. 2 passed; 0 failed; 10 ignored;",
            0,
            &["app/tests/e2e_order.rs"],
        ),
        (
            "did not run",
            "did not run",
            0,
            &[
                "modules/bare/src/main.rs",
                "app/src/bin/tool.rs",
                "crates/kernel/src/bin/deep/main.rs",
                "crates/kernel/tests/unit_rules.rs",
                "modules/venue/tests/races/main.rs",
                "modules/venue/tests/e2e_bill/main.rs",
                // Another crate has a file with the same path.
                "modules/venue/src/lib.rs",
                "app/tests/smoke.rs",
                "modules/venue/tests/errors.rs",
            ],
        ),
        // Cargo.toml can give the name of a test to a file at another path.
        (
            "another file ran",
            "another file ran: tests/deep/extra.rs",
            0,
            &["app/tests/my_smoke.rs"],
        ),
        (
            "a file of this name in another folder ran",
            "another file ran: tests/old/my_smoke.rs",
            0,
            &["app/tests/my_smoke.rs"],
        ),
        (
            "no result",
            "",
            0,
            &[
                "app/src/main.rs",
                "crates/kernel/tests/errors.rs",
                "app/tests/e2e_order.rs",
                // The next result belongs to the documentation.
                "modules/venue/tests/unit_prices/main.rs",
            ],
        ),
    ];

    let planted = workspace("tests-faults")?;
    for kind in KINDS {
        let green = run(&planted, kind)?;
        assert!(green.is_green(), "{kind} without a fault: {}", green.text);
    }
    for (what, text, code, files) in faults {
        for file in files {
            for threads in ["default", "1"] {
                let answer = format!("{threads}/{file}");
                planted.answer(&answer, text, code)?;
                let kind = kind_of(file)?;
                let red = run(&planted, kind)?;
                let place = format!("{what}: {file}, threads {threads}");
                assert!(red.is_red(), "{place}: {}", red.text);
                let result = &row_of(kind, &red.summary)?[2];
                assert_eq!(result, "FAIL", "{place}: the result");
                if text.starts_with("test result:") {
                    let is_shown = red.text.contains(text);
                    assert!(is_shown, "{place}: the output of cargo is missing");
                }
                planted.forget_answer(&answer)?;
            }
        }
    }
    Ok(())
}

fn kind_of(file: &str) -> Checked<&'static str> {
    let kind = TESTS.iter().find(|(_, name)| *name == file);
    Ok(kind.ok_or("a file without a kind")?.0)
}

/// A second try would hide the races that the two runs look for.
#[test]
fn test_that_fails_only_once_is_red() -> Checked {
    let planted = workspace("tests-once")?;
    let failed = "test result: FAILED. 2 passed; 1 failed; 0 ignored;";
    for kind in KINDS {
        for file in [files_of(kind)[0], files_of(kind)[files_of(kind).len() - 1]] {
            for threads in ["default", "1"] {
                planted.answer(&format!("{threads}/{file}"), failed, 101)?;
                planted.answer(&format!("{threads}/{file}.once"), "", 0)?;
                let red = run(&planted, kind)?;
                assert!(red.is_red(), "{file}, threads {threads}: {}", red.text);
            }
        }
    }
    Ok(())
}

#[test]
fn missing_cargo_is_red() -> Checked {
    let planted = workspace("tests-no-cargo")?;
    for kind in KINDS {
        planted.assert_red_without("cargo", &format!("ci-tests.sh {kind}"))?;
    }
    Ok(())
}

/// cargo does not print the path of a file that never ran, so the script has to.
#[test]
fn files_that_did_not_run_are_named() -> Checked {
    let planted = workspace("tests-named")?;
    for (kind, crates, paths) in [
        (
            "integration",
            ["app", "modules/venue"],
            ["tests/units.rs", "tests/races/main.rs"],
        ),
        (
            "unit",
            ["app", "crates/kernel"],
            ["src/bin/tool.rs", "src/bin/deep/main.rs"],
        ),
    ] {
        for (folder, path) in crates.iter().zip(paths) {
            for threads in ["default", "1"] {
                planted.answer(&format!("{threads}/{folder}/{path}"), "did not run", 0)?;
            }
        }
        let run = run(&planted, kind)?;
        assert!(run.is_red(), "two files did not run: {}", run.text);
        for path in paths {
            assert!(run.text.contains(path), "{path} is not named: {}", run.text);
        }
    }
    Ok(())
}

/// A file in each kind of folder is looked for.
#[test]
fn test_files_of_every_crate_are_looked_for() -> Checked {
    let planted = workspace("tests-every-crate")?;
    add_crate(&planted, "crates/added")?;
    add_crate(&planted, "modules/added")?;
    for file in [
        "modules/added/src/main.rs",
        "crates/added/src/bin/added.rs",
        "app/tests/added.rs",
        "app/tests/added/main.rs",
        "crates/added/tests/added.rs",
        "modules/added/tests/added.rs",
        "modules/venue/tests/added/main.rs",
    ] {
        planted.write(file, "3")?;
        planted.answer(&format!("default/{file}"), "did not run", 0)?;
        let kind = if file.contains("/src/") {
            "unit"
        } else {
            "integration"
        };
        let without = run(&planted, kind)?;
        assert!(without.is_red(), "{file} did not run: {}", without.text);

        planted.forget_answer(&format!("default/{file}"))?;
        let with = run(&planted, kind)?;
        assert!(with.is_green(), "{file} ran: {}", with.text);
        std::fs::remove_file(planted.root().join(file)).map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// The other kinds have tests, and none of them may run in this step.
#[test]
fn kind_without_a_test_is_green_and_says_so() -> Checked {
    for (index, (kind, first_file)) in [
        ("unit", "app/src/lib.rs"),
        ("unit", "crates/kernel/doc-tests"),
        ("unit", "crates/kernel/tests/unit_rules.rs"),
        ("integration", "crates/kernel/tests/errors.rs"),
        ("smoke", "app/tests/smoke.rs"),
        ("e2e", "app/tests/e2e_order.rs"),
    ]
    .into_iter()
    .enumerate()
    {
        let planted = workspace_without(&format!("tests-none-{index}"), kind)?;
        let none = run(&planted, kind)?;
        assert_eq!(none.code, Some(0), "no test of {kind}: {}", none.text);
        assert_eq!(row_of(kind, &none.summary)?[2], "no test yet", "{kind}");
        let mut others = files_that_ran(&planted)?;
        if kind == "unit" {
            // cargo has to look into src/ to see that there is no test.
            others.retain(|file| !file.contains("/src/"));
        }
        assert!(others.is_empty(), "the step of {kind} ran {others:?}");

        planted.write(first_file, "3")?;
        let one = run(&planted, kind)?;
        assert_eq!(one.code, Some(0), "{first_file}: {}", one.text);
        let [_, tests, result] = row_of(kind, &one.summary)?;
        assert_eq!([tests, result], ["3", "ok"], "{first_file}");
    }
    Ok(())
}

/// No passed test is not the same as no test.
#[test]
fn fault_is_not_taken_for_a_kind_without_a_test() -> Checked {
    let planted = empty_workspace("tests-none-faults")?;
    let nothing_passed = "test result: ok. 0 passed; 0 failed; 1 ignored;";
    for (what, text, code) in [
        ("a build error", "error: could not compile", 101),
        ("only an ignored test", nothing_passed, 0),
    ] {
        for threads in ["default", "1"] {
            planted.answer(&format!("{threads}/app/src/lib.rs"), text, code)?;
        }
        let run = planted.assert_red(what, "ci-tests.sh unit", &[])?;
        assert!(run.text.contains(text), "{what} is not shown: {}", run.text);
        assert_eq!(row_of("unit", &run.summary)?[2], "FAIL", "{what}");
    }
    // Every src/lib.rs has a line of its own, also when it holds no test.
    planted.stand_in("cargo", "#!/bin/sh\nexit 0\n")?;
    planted.assert_red("cargo that ran nothing", "ci-tests.sh unit", &[])?;
    Ok(())
}

#[test]
fn unknown_kind_is_red() -> Checked {
    let planted = workspace("tests-unknown")?;
    let known = run(&planted, "unit")?;
    assert_eq!(known.code, Some(0), "unit is known: {}", known.text);
    for kind in [
        "",
        "all",
        "Unit",
        "units",
        "doc",
        "unit_rules",
        "--help",
        "unit smoke",
        "smoke all",
    ] {
        let run = run(&planted, kind)?;
        assert!(run.is_red(), "the kind {kind:?} is known: {}", run.text);
    }
    Ok(())
}
