//! `ci-tests.sh`: two runs of all tests, and every test file has to be in both.
//! `cargo` is a stand-in that prints a planted output.

use crate::planted::{Checked, Planted, Run};

const SCRIPT: &str = "ci-tests.sh";

/// Writes down the call and gives the answer for its number of threads.
/// cargo itself prints the names of the test files to stderr, and the tests print to stdout.
const CARGO_STAND_IN: &str = r#"#!/bin/sh
threads=${RUST_TEST_THREADS-default}
echo "$threads: cargo $*" >> "$CALLS_FILE"
while IFS= read -r line; do
    case "$line" in
    *Running* | *Doc-tests*) echo "$line" >&2 ;;
    *) echo "$line" ;;
    esac
done < "$ANSWERS/$threads.txt"
exit "$(cat "$ANSWERS/$threads.code")"
"#;

/// The test files of the planted workspace. Two crates have a file with the same path.
const TEST_FILES: [&str; 5] = [
    "app/tests/smoke.rs",
    "crates/kernel/tests/errors.rs",
    "crates/kernel/tests/smoke.rs",
    "modules/venue/tests/races/main.rs",
    "modules/venue/tests/tables.rs",
];

/// Shared code of the tests. cargo does not run it.
const OTHER_FILES: [&str; 3] = [
    "crates/kernel/tests/common/mod.rs",
    "modules/venue/tests/races/helper.rs",
    "modules/venue/tests/data/table.sql",
];

/// What cargo prints and how it ends.
#[derive(Clone)]
struct Answer {
    text: String,
    code: i32,
}

/// A run in which every test file has passed.
fn good() -> Answer {
    answer(&[
        ran("unittests src/lib.rs"),
        ran("tests/smoke.rs"),
        ran("tests/errors.rs"),
        ran("tests/smoke.rs"),
        ran("tests/races/main.rs"),
        ran("tests/tables.rs"),
        doc_tests(0),
    ])
}

fn answer(parts: &[String]) -> Answer {
    Answer {
        text: parts.concat(),
        code: 0,
    }
}

fn running(file: &str) -> String {
    format!("     Running {file} (target/debug/deps/planted-0123456789abcdef)\n\nrunning 3 tests\n")
}

fn result(ignored: u32) -> String {
    format!(
        "test counts_ignored_tests ... ok\n\ntest result: ok. 3 passed; 0 failed; {ignored} ignored; 0 measured; 0 filtered out; finished in 0.00s\n\n"
    )
}

fn ran(file: &str) -> String {
    running(file) + &result(0)
}

fn doc_tests(ignored: u32) -> String {
    format!(
        "   Doc-tests kernel\n\nrunning 3 tests\n{}",
        result(ignored)
    )
}

/// The good run with one part changed.
fn good_but(old: &str, new: &str) -> Answer {
    Answer {
        text: good().text.replacen(old, new, 1),
        code: 0,
    }
}

fn workspace(name: &str) -> Checked<Planted> {
    let planted = Planted::new(name)?;
    planted.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"app\", \"crates/*\", \"modules/*\"]\n",
    )?;
    for crate_folder in ["app", "crates/kernel", "modules/venue"] {
        planted.write(&format!("{crate_folder}/Cargo.toml"), "")?;
        planted.write(&format!("{crate_folder}/src/lib.rs"), "")?;
    }
    for file in TEST_FILES.iter().chain(&OTHER_FILES) {
        planted.write(file, "")?;
    }
    planted.stand_in("cargo", CARGO_STAND_IN)?;
    Ok(planted)
}

/// Runs the script with one answer for the default threads and one for a single thread.
fn run(planted: &Planted, default: &Answer, single: &Answer) -> Checked<Run> {
    planted.answer("default", &default.text, default.code)?;
    planted.answer("1", &single.text, single.code)?;
    planted.forget_calls()?;
    // The image sets this variable.
    planted.run_script(SCRIPT, &[("RUST_TEST_THREADS", "1")])
}

#[test]
fn tests_run_with_default_threads_and_with_one() -> Checked {
    let planted = workspace("tests-calls")?;
    let run = run(&planted, &good(), &good())?;
    assert_eq!(run.code, Some(0), "{}", run.text);

    let mut calls = planted.calls()?;
    calls.sort();
    let words: Vec<Vec<&str>> = calls.iter().map(|call| call.split(' ').collect()).collect();
    assert_eq!(words.len(), 2, "the calls: {calls:?}");
    for (words, threads) in words.iter().zip(["1:", "default:"]) {
        assert_eq!(words[..3], [threads, "cargo", "test"], "{calls:?}");
        let mut options = words[3..].to_vec();
        options.sort();
        assert_eq!(options, ["--locked", "--no-fail-fast", "--workspace"]);
    }
    Ok(())
}

/// Each fault stands once in the first run and once in the second one.
#[test]
fn faults_of_a_run_are_red() -> Checked {
    let failed = Answer {
        code: 101,
        ..good_but(
            "test result: ok. 3 passed; 0 failed",
            "test result: FAILED. 2 passed; 1 failed",
        )
    };
    let faults = [
        ("a failing test", failed),
        (
            "a build error",
            Answer {
                code: 101,
                ..good()
            },
        ),
        (
            "an ignored test",
            good_but(&ran("tests/tables.rs"), &with_ignored("tests/tables.rs", 1)),
        ),
        (
            "ten ignored tests",
            good_but(
                &ran("tests/errors.rs"),
                &with_ignored("tests/errors.rs", 10),
            ),
        ),
        (
            "an ignored test in src/",
            good_but(
                &ran("unittests src/lib.rs"),
                &with_ignored("unittests src/lib.rs", 1),
            ),
        ),
        (
            "an ignored test in the documentation",
            good_but(&doc_tests(0), &doc_tests(1)),
        ),
        (
            "a test file that did not run",
            good_but(&ran("tests/errors.rs"), ""),
        ),
        (
            "a folder of tests that did not run",
            good_but(&ran("tests/races/main.rs"), ""),
        ),
        (
            "one of two files with the same path did not run",
            good_but(&ran("tests/smoke.rs"), ""),
        ),
        (
            "a test file without a result",
            good_but(&ran("tests/tables.rs"), &running("tests/tables.rs")),
        ),
        (
            "one of two files with the same path has no result",
            good_but(&ran("tests/smoke.rs"), &running("tests/smoke.rs")),
        ),
        // The last result belongs to the documentation, not to the second file.
        (
            "one of two files with the same path before the documentation",
            answer(&[
                ran("tests/errors.rs"),
                ran("tests/races/main.rs"),
                ran("tests/tables.rs"),
                ran("tests/smoke.rs"),
                doc_tests(0),
            ]),
        ),
        ("no output at all", answer(&[])),
    ];

    let planted = workspace("tests-faults")?;
    for (what, bad) in faults {
        let twin = run(&planted, &good(), &good())?;
        assert_eq!(twin.code, Some(0), "without {what}: {}", twin.text);

        let with_default = run(&planted, &bad, &good())?;
        assert!(
            with_default.is_red(),
            "{what}, only with default threads: {}",
            with_default.text
        );
        let with_one = run(&planted, &good(), &bad)?;
        assert!(
            with_one.is_red(),
            "{what}, only with one thread: {}",
            with_one.text
        );
    }
    Ok(())
}

fn with_ignored(file: &str, ignored: u32) -> String {
    running(file) + &result(ignored)
}

/// A file of each kind of crate is looked for.
#[test]
fn test_files_of_every_crate_are_looked_for() -> Checked {
    let planted = workspace("tests-every-crate")?;
    for file in [
        "app/tests/added.rs",
        "app/tests/added/main.rs",
        "crates/added/tests/added.rs",
        "modules/added/tests/added.rs",
        "modules/venue/tests/added/main.rs",
    ] {
        let (_, path) = file.split_once("/tests/").unwrap_or_default();
        planted.write(file, "")?;
        let without = run(&planted, &good(), &good())?;
        assert!(without.is_red(), "{file} did not run: {}", without.text);
        assert!(
            without.text.contains(&format!("tests/{path}")),
            "{file} is not named: {}",
            without.text
        );

        let mut all = good();
        all.text += &ran(&format!("tests/{path}"));
        let with = run(&planted, &all, &all)?;
        assert!(with.is_green(), "{file} ran: {}", with.text);
        std::fs::remove_file(planted.root().join(file)).map_err(|error| error.to_string())?;
    }
    Ok(())
}
