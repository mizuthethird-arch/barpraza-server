//! The words of the Makefile that the workflow calls. Every program is a stand-in that only
//! writes down how it was called.

use std::fs;
use std::os::unix::fs::MetadataExt;

use crate::coverage::limit_of;
use crate::planted::{Checked, Planted, SCRIPTS, assert_no_problems, repo_crates};

/// Writes down its call, with its own name. The program in FAILS ends with the number in CODE.
const STAND_IN: &str = r#"#!/bin/sh
name=${0##*/}
echo "$name $*" >> "$CALLS_FILE"
[ "$name" != "$FAILS" ] || exit "$CODE"
"#;

/// Writes down the variables of the CI that reach a script.
const SHOWS_VARIABLES: &str = r#"#!/bin/sh
echo "${CI_START-none} ${CI_END-none} ${GITHUB_STEP_SUMMARY-none}" >> "$CALLS_FILE"
"#;

const LINT: &str = "cargo clippy --workspace --all-targets --locked -- -D warnings";

/// Takes away the one thread that the image sets. Each of these spellings is accepted.
const WITH_ALL_THREADS: [&str; 3] = [
    "env --unset=RUST_TEST_THREADS ",
    "env --unset RUST_TEST_THREADS ",
    "env -u RUST_TEST_THREADS ",
];

/// The words that write a row to the summary from inside the image.
const WITH_SUMMARY: [&str; 4] = ["ci-unit", "ci-integration", "ci-smoke", "ci-e2e"];

/// The words that run a command in the workspace image.
const IN_THE_IMAGE: [(&str, &str); 9] = [
    ("ci-format", "cargo fmt --check"),
    ("ci-leaks", "scripts/make/ci/ci-leaks.sh"),
    ("ci-audit", "scripts/make/ci/ci-audit.sh"),
    ("lint", LINT),
    ("build", "cargo build --workspace --locked"),
    ("ci-unit", "scripts/make/ci/ci-tests.sh unit"),
    ("ci-integration", "scripts/make/ci/ci-tests.sh integration"),
    ("ci-smoke", "scripts/make/ci/ci-tests.sh smoke"),
    ("ci-e2e", "scripts/make/ci/ci-tests.sh e2e"),
];

/// The words that run on the machine itself.
const ON_THE_MACHINE: [(&str, &str); 6] = [
    ("ci-commits", "ci-commits.sh"),
    ("ci-guards", "ci-guards.sh"),
    ("ci-image", "docker compose build workspace"),
    ("test-db", "test-db.sh"),
    ("ci-coverage", "ci-coverage.sh"),
    (
        "ci-blueprint",
        "python3 -P -m unittest discover -s blueprint/tools/tests",
    ),
];

/// A copy of the Makefile. The scripts are stand-ins too, so each word has exactly one call.
fn repository(name: &str) -> Checked<Planted> {
    let planted = Planted::new(name)?;
    planted.copy("Makefile")?;
    planted.write("app/Cargo.toml", "")?;
    for script in ["commits", "guards", "leaks", "audit", "tests", "coverage"] {
        planted.write_program(&format!("{SCRIPTS}/ci-{script}.sh"), STAND_IN)?;
    }
    planted.write_program("scripts/make/testdb/test-db.sh", STAND_IN)?;
    for program in ["docker", "python3", "cargo", "git", "gitleaks"] {
        planted.stand_in(program, STAND_IN)?;
    }
    Ok(planted)
}

/// The options before the name of the service, and the command behind it.
fn in_workspace(call: &str) -> Option<(&str, &str)> {
    call.strip_prefix("docker compose run ")?
        .split_once(" workspace ")
}

/// `--option value`, `--option=value` and `--rm`, which has no value.
fn options_of(text: &str) -> Vec<(&str, &str)> {
    let mut options = Vec::new();
    let mut words = text.split_whitespace();
    while let Some(word) = words.next() {
        options.push(match word.split_once('=') {
            Some(option) => option,
            None if word == "--rm" => (word, ""),
            None => (word, words.next().unwrap_or_default()),
        });
    }
    options
}

/// The user of a GitHub machine is not the one of the image, and target/ belongs to the machine.
fn user_of_the_machine(planted: &Planted) -> Checked<String> {
    // The temp folder belongs to whoever runs this test.
    let metadata = fs::metadata(planted.root()).map_err(|error| error.to_string())?;
    Ok(metadata.uid().to_string())
}

/// What is wrong with the options of a container. Only four are allowed, because others, such
/// as --detach and --entrypoint, make every check green.
fn problems_of(options: &str, user: &str, summary: &str, needs_summary: bool) -> Vec<String> {
    let mut problems = Vec::new();
    let mut has_user = false;
    // Where the summary lies in the container, by the variable and by the volumes.
    let mut in_variable = None;
    let mut in_volumes = Vec::new();
    for (option, value) in options_of(options) {
        match (option, value.split_once('=')) {
            ("--rm", _) => {}
            ("--user", _) if value.split(':').next() == Some(user) => has_user = true,
            // A name alone takes the value of the machine.
            ("--env", None) if value == "GITHUB_STEP_SUMMARY" => in_variable = Some(summary),
            ("--env", Some(("GITHUB_STEP_SUMMARY", place))) => in_variable = Some(place),
            ("--env", _) if value == "HOME=/tmp" => {}
            ("--volume", _) if path_inside(value, summary).is_some() => {
                in_volumes.extend(path_inside(value, summary));
            }
            _ => problems.push(format!("{option} {value} is not allowed")),
        }
    }
    if !has_user {
        problems.push(format!("--user {user} is missing"));
    }
    let has_summary = in_volumes.iter().any(|place| Some(&**place) == in_variable);
    if needs_summary && !has_summary {
        problems.push("--env GITHUB_STEP_SUMMARY or a --volume with its file is missing".into());
    }
    problems
}

/// Where the summary lies in the container with `--volume <machine>:<container>`, which names
/// the file or a folder above it.
fn path_inside(volume: &str, summary: &str) -> Option<String> {
    let (from, to) = volume.split_once(':')?;
    let rest = summary.strip_prefix(from)?;
    (!summary.is_empty() && !to.contains(':')).then(|| format!("{to}{rest}"))
}

/// The calls of one word. A call of docker becomes `in the image: <command>`, or it stays as
/// it is, with what is wrong with its options. GitHub always gives a file for the summary, a
/// developer has none.
fn calls_of(planted: &Planted, words: &[&str], has_summary: bool) -> Checked<Vec<String>> {
    planted.forget_calls()?;
    let run = planted.make(words, &[], has_summary)?;
    if !run.is_green() {
        return Ok(vec![format!("make failed: {}", run.text)]);
    }
    let summary = if has_summary {
        planted.summary_file().to_string_lossy().to_string()
    } else {
        String::new()
    };
    let user = user_of_the_machine(planted)?;
    let needs_summary = has_summary && WITH_SUMMARY.contains(&words[0]);
    let short = |call: &String| {
        let Some((options, command)) = in_workspace(call) else {
            return call.trim().to_string();
        };
        let problems = problems_of(options, &user, &summary, needs_summary);
        if problems.is_empty() {
            format!("in the image: {}", command.trim())
        } else {
            format!("{call} ({})", problems.join(", "))
        }
    };
    Ok(planted.calls()?.iter().map(short).collect())
}

fn all_words() -> Vec<(&'static str, String)> {
    let in_the_image = IN_THE_IMAGE.map(|(word, call)| (word, format!("in the image: {call}")));
    let on_the_machine = ON_THE_MACHINE.map(|(word, call)| (word, call.to_string()));
    in_the_image.into_iter().chain(on_the_machine).collect()
}

fn check_words(planted: &Planted, has_summary: bool) -> Checked {
    let mut problems = Vec::new();
    for (word, expected) in all_words() {
        let calls = calls_of(planted, &[word], has_summary)?;
        if calls != [expected.as_str()] {
            problems.push(format!("make {word} calls {calls:?}, not {expected}"));
        }
    }
    assert_no_problems("Makefile", &problems);
    Ok(())
}

/// clippy is told that a warning is an error.
pub fn check_lint(name: &str) -> Checked {
    let calls = calls_of(&repository(name)?, &["lint"], true)?;
    assert_eq!(calls, [format!("in the image: {LINT}")], "make lint");
    Ok(())
}

#[test]
fn each_word_calls_its_tool_or_script() -> Checked {
    check_words(&repository("make-words")?, false)
}

/// A file with the name of a word makes it "up to date", and its check does not run.
#[test]
fn files_with_the_name_of_a_word_change_nothing() -> Checked {
    let planted = repository("make-phony")?;
    planted.write("FORCE", "")?;
    for (word, _) in all_words() {
        planted.write(word, "")?;
    }
    planted.write("coverage", "")?;
    check_words(&planted, true)?;
    let calls = calls_of(&planted, &["coverage", "m=app"], true)?;
    assert_eq!(calls.len(), 2, "make coverage beside its file: {calls:?}");
    Ok(())
}

/// The program that a word starts, such as `docker` or `ci-commits.sh`.
fn program_of(call: &str) -> &str {
    if call.starts_with("in the image: ") {
        "docker"
    } else {
        call.split(' ').next().unwrap_or(call)
    }
}

/// 137 is the number of a program that was killed.
#[test]
fn failure_of_a_call_is_red() -> Checked {
    let planted = repository("make-failures")?;
    let mut words = all_words();
    words.push(("coverage", "in the image: cargo llvm-cov".to_string()));
    let mut problems = Vec::new();
    for (word, call) in words {
        let program = program_of(&call);
        for (has_summary, code) in [(true, "1"), (true, "137"), (false, "1"), (false, "137")] {
            planted.forget_calls()?;
            let fails = [("FAILS", program), ("CODE", code)];
            let run = planted.make(&[word, "m=app"], &fails, has_summary)?;
            let calls = planted.calls()?;
            let was_called = calls.iter().any(|call| call.starts_with(program));
            if !run.is_red() || !was_called {
                problems.push(format!(
                    "make {word} is not red when {program} ends with {code}, summary: {has_summary}: {}",
                    run.text
                ));
            }
        }
    }
    assert_no_problems("Makefile", &problems);
    Ok(())
}

#[test]
fn missing_program_is_red() -> Checked {
    let planted = repository("make-missing")?;
    let mut problems = Vec::new();
    for tool in ["docker", "python3"] {
        let path = planted.path_without(tool)?;
        for (word, _) in all_words()
            .iter()
            .filter(|(_, call)| program_of(call) == tool)
        {
            for has_summary in [true, false] {
                let run = planted.make(&[word], &[("PATH", &path)], has_summary)?;
                if !run.is_red() {
                    problems.push(format!("make {word} is not red without {tool}"));
                }
            }
        }
    }
    assert_no_problems("Makefile", &problems);
    Ok(())
}

/// The whole call for every crate: another option can leave out files or tests, or hide a red
/// test. Cargo.lock decides about the packages, not the day of the run. The tests use all
/// threads here, because ci-tests.sh runs them with one thread too.
#[test]
fn coverage_leaves_nothing_out() -> Checked {
    let planted = repository("make-coverage")?;
    let mut problems = Vec::new();
    for folder in repo_crates()? {
        planted.write(&format!("{folder}/Cargo.toml"), "")?;
        let name = folder.rsplit('/').next().unwrap_or(&folder);
        let limit = limit_of(name);
        let expected =
            format!("in the image: cargo llvm-cov --locked -p {name} --fail-under-lines {limit}");
        let calls = calls_of(&planted, &["coverage", &format!("m={name}")], true)?;
        let call = calls.last().map_or("", String::as_str);
        let all_threads = WITH_ALL_THREADS
            .iter()
            .find(|start| call.starts_with(&format!("in the image: {start}cargo ")));
        if all_threads.is_none() {
            problems.push(format!(
                "make coverage m={name} does not take RUST_TEST_THREADS away: {calls:?}"
            ));
        }
        let call = all_threads.map_or(call.to_string(), |start| call.replacen(start, "", 1));
        if sorted_words(&call) != sorted_words(&expected) {
            problems.push(format!(
                "make coverage m={name} calls {calls:?}, not {expected}"
            ));
        }
    }
    assert_no_problems("Makefile", &problems);
    Ok(())
}

/// In the Makefile only the coverage takes RUST_TEST_THREADS away.
/// `each_word_calls_its_tool_or_script` holds the words of the CI, and this test holds shell,
/// fmt, unit and integration.
#[test]
fn words_of_a_developer_keep_the_threads_of_the_image() -> Checked {
    let planted = repository("make-threads")?;
    planted.write("app/tests/unit_sample.rs", "")?;
    planted.write("app/tests/sample.rs", "")?;
    let mut problems = Vec::new();
    for (word, expected) in [
        ("shell", "bash"),
        ("fmt", "cargo fmt"),
        ("unit", "cargo test --locked -p app --test unit_sample"),
        ("integration", "cargo test --locked -p app --test sample"),
    ] {
        let expected = format!("in the image: {expected}");
        let calls = calls_of(&planted, &[word, "m=app"], true)?;
        let call = calls.last().map_or("", String::as_str);
        if sorted_words(call) != sorted_words(&expected) {
            problems.push(format!("make {word} calls {calls:?}, not {expected}"));
        }
    }
    assert_no_problems("Makefile", &problems);
    Ok(())
}

/// The words of a call whose options may stand in any order. `--a=b` is the same as `--a b`.
pub fn sorted_words(call: &str) -> Vec<&str> {
    let mut words: Vec<&str> = call
        .split([' ', '='])
        .filter(|word| !word.is_empty())
        .collect();
    words.sort();
    words
}

/// A container knows no variable and no file of the machine that it is not given.
#[test]
fn container_of_the_tests_gets_the_summary() -> Checked {
    check_words(&repository("make-summary")?, true)
}

/// The Makefile neither hides a variable of the step nor sets the start of the commits.
#[test]
fn scripts_on_the_machine_get_the_variables_of_the_step() -> Checked {
    let planted = repository("make-variables")?;
    let summary = planted.summary_file();
    let summary = summary.to_string_lossy();
    for word in ["ci-commits", "ci-guards", "ci-coverage"] {
        planted.write_program(&format!("{SCRIPTS}/{word}.sh"), SHOWS_VARIABLES)?;
        planted.forget_calls()?;
        planted.make(&[word], &[("CI_END", "HEAD^2")], true)?;
        assert_eq!(
            planted.calls()?,
            [format!("none HEAD^2 {summary}")],
            "CI_START, CI_END and GITHUB_STEP_SUMMARY of make {word}"
        );
    }
    Ok(())
}
