//! The words of the Makefile that the workflow calls. Every program is a stand-in that only
//! writes down how it was called.

use std::fs;
use std::os::unix::fs::MetadataExt;

use crate::planted::{Checked, Planted, SCRIPTS, assert_no_problems};

/// Writes down its call, with its own name. The program in FAILS ends with a failure.
const STAND_IN: &str = r#"#!/bin/sh
name=${0##*/}
echo "$name $*" >> "$CALLS_FILE"
[ "$name" != "$FAILS" ] || exit 3
"#;

/// Writes down the variables of the CI that reach a script.
const SHOWS_VARIABLES: &str = r#"#!/bin/sh
echo "${CI_START-none} ${CI_END-none} ${GITHUB_STEP_SUMMARY-none}" >> "$CALLS_FILE"
"#;

const LINT: &str = "cargo clippy --workspace --all-targets --locked -- -D warnings";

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
fn problems_of(options: &str, user: &str, summary: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let mut has_user = false;
    for (option, value) in options_of(options) {
        let is_allowed = match option {
            "--rm" => value.is_empty(),
            "--user" | "-u" => {
                has_user = true;
                value.split(':').next() == Some(user)
            }
            "--env" | "-e" => {
                value.split('=').next() == Some("GITHUB_STEP_SUMMARY") || value == "HOME=/tmp"
            }
            "--volume" | "-v" => path_inside(value, summary).is_some(),
            _ => false,
        };
        if !is_allowed {
            problems.push(format!("{option} {value} is not allowed"));
        }
    }
    if !has_user {
        problems.push(format!("--user {user} is missing"));
    }
    problems
}

/// Where the summary lies in the container with `--volume <machine>:<container>`, which names
/// the file or a folder above it.
fn path_inside(volume: &str, summary: &str) -> Option<String> {
    let volume = volume.strip_suffix(":rw").unwrap_or(volume);
    let (from, to) = volume.split_once(':')?;
    let rest = summary.strip_prefix(from)?;
    (!summary.is_empty() && !to.contains(':')).then(|| format!("{to}{rest}"))
}

/// True when the variable in the container leads to the summary of the machine.
fn hands_over(options: &str, summary: &str) -> bool {
    let options = options_of(options);
    let variable = options.iter().find_map(|(_, value)| {
        let rest = value.strip_prefix("GITHUB_STEP_SUMMARY")?;
        // `--env NAME` takes the value of the machine, `--env NAME=value` sets another one.
        Some(rest.strip_prefix('=').unwrap_or(summary))
    });
    let Some(inside) = variable else {
        return false;
    };
    options
        .iter()
        .filter(|(option, _)| ["--volume", "-v"].contains(option))
        .any(|(_, value)| path_inside(value, summary).as_deref() == Some(inside))
}

/// The calls of one word. A call of docker becomes `in the image: <command>`, or it stays as
/// it is, with what is wrong with its options.
fn calls_of(planted: &Planted, words: &[&str], summary: &str) -> Checked<Vec<String>> {
    planted.forget_calls()?;
    let variables = [("GITHUB_STEP_SUMMARY", summary)];
    // GitHub always sets the variable, a developer does not.
    let variables = if summary.is_empty() {
        &[][..]
    } else {
        &variables
    };
    let run = planted.make(words, variables)?;
    if !run.is_green() {
        return Ok(vec![format!("make failed: {}", run.text)]);
    }
    let user = user_of_the_machine(planted)?;
    let short = |call: &String| {
        let Some((options, command)) = in_workspace(call) else {
            return call.trim().to_string();
        };
        let problems = problems_of(options, &user, summary);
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

fn check_words(planted: &Planted, summary: &str) -> Checked {
    let mut problems = Vec::new();
    for (word, expected) in all_words() {
        let calls = calls_of(planted, &[word], summary)?;
        if calls != [expected.as_str()] {
            problems.push(format!("make {word} calls {calls:?}, not {expected}"));
        }
    }
    assert_no_problems("Makefile", &problems);
    Ok(())
}

/// clippy is told that a warning is an error.
pub fn check_lint(name: &str) -> Checked {
    let calls = calls_of(&repository(name)?, &["lint"], "")?;
    assert_eq!(calls, [format!("in the image: {LINT}")], "make lint");
    Ok(())
}

#[test]
fn each_word_calls_its_tool_or_script() -> Checked {
    check_words(&repository("make-words")?, "")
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
    check_words(&planted, "")?;
    let calls = calls_of(&planted, &["coverage", "m=app"], "")?;
    assert_eq!(calls.len(), 2, "make coverage beside its file: {calls:?}");
    Ok(())
}

#[test]
fn failure_of_a_call_is_red() -> Checked {
    let planted = repository("make-failures")?;
    let mut words = all_words();
    words.push(("coverage", "in the image: cargo llvm-cov".to_string()));
    let mut problems = Vec::new();
    for (word, call) in words {
        let program = match call.split_once(' ') {
            Some(("in", _)) => "docker",
            Some((program, _)) => program,
            None => &call,
        };
        planted.forget_calls()?;
        let run = planted.make(&[word, "m=app"], &[("FAILS", program)])?;
        let was_called = planted
            .calls()?
            .iter()
            .any(|call| call.starts_with(program));
        if !run.is_red() || !was_called {
            problems.push(format!(
                "make {word} does not end with the failure of {program}: {}",
                run.text
            ));
        }
    }
    assert_no_problems("Makefile", &problems);
    Ok(())
}

/// The whole call: another option can leave out files or tests, or hide a red test.
/// Cargo.lock decides about the packages, not the day of the run.
#[test]
fn coverage_leaves_nothing_out() -> Checked {
    let planted = repository("make-coverage")?;
    for (name, limit) in [("app", "80"), ("identity", "95")] {
        let calls = calls_of(&planted, &["coverage", &format!("m={name}")], "")?;
        let call = calls.last().map_or("", String::as_str);
        let expected =
            format!("in the image: cargo llvm-cov --locked -p {name} --fail-under-lines {limit}");
        assert_eq!(
            sorted_words(call),
            sorted_words(&expected),
            "make coverage m={name} calls {calls:?}, not {expected}, in any order"
        );
    }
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
    let planted = repository("make-summary")?;
    let summary = planted.new_summary()?;
    let summary = summary.to_string_lossy();
    check_words(&planted, &summary)?;

    let mut problems = Vec::new();
    for word in WITH_SUMMARY {
        calls_of(&planted, &[word], &summary)?;
        let calls = planted.calls()?;
        let mut options = calls.iter().filter_map(|call| Some(in_workspace(call)?.0));
        if !options.any(|options| hands_over(options, &summary)) {
            problems.push(format!(
                "make {word} needs --env GITHUB_STEP_SUMMARY and a --volume with its file: {calls:?}"
            ));
        }
    }
    assert_no_problems("Makefile", &problems);
    Ok(())
}

/// The Makefile neither hides a variable of the step nor sets the start of the commits.
#[test]
fn scripts_on_the_machine_get_the_variables_of_the_step() -> Checked {
    let planted = repository("make-variables")?;
    let summary = planted.new_summary()?;
    let summary = summary.to_string_lossy();
    for word in ["ci-commits", "ci-guards", "ci-coverage"] {
        planted.write_program(&format!("{SCRIPTS}/{word}.sh"), SHOWS_VARIABLES)?;
        planted.forget_calls()?;
        let variables = [("CI_END", "HEAD^2"), ("GITHUB_STEP_SUMMARY", &*summary)];
        planted.make(&[word], &variables)?;
        assert_eq!(
            planted.calls()?,
            [format!("none HEAD^2 {summary}")],
            "CI_START, CI_END and GITHUB_STEP_SUMMARY of make {word}"
        );
    }
    Ok(())
}
