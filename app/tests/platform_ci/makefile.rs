//! The words of the Makefile that the workflow calls. Every program is a stand-in that only
//! writes down how it was called.

use std::fs;
use std::os::unix::fs::MetadataExt;

use crate::planted::{Checked, Planted, SCRIPTS, assert_no_problems};

/// Writes down its call, with its own name, and ends as the test wants it.
const STAND_IN: &str = r#"#!/bin/sh
echo "${0##*/} $*" >> "$CALLS_FILE"
exit "$EXIT_CODE"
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

/// The command behind `docker compose run ... workspace`, and the options before it.
fn in_workspace(call: &str) -> Option<(&str, &str)> {
    call.strip_prefix("docker compose run ")?
        .split_once(" workspace ")
}

/// The calls of one word, without the options of docker and without spaces at the end.
fn calls_of(planted: &Planted, words: &[&str]) -> Checked<Vec<String>> {
    planted.forget_calls()?;
    let run = planted.make(words, &[("EXIT_CODE", "0")])?;
    if !run.is_green() {
        return Ok(vec![format!("make failed: {}", run.text)]);
    }
    let calls = planted.calls()?;
    let short = |call: &String| match in_workspace(call) {
        Some((_, command)) => format!("in the image: {}", command.trim()),
        None => call.trim().to_string(),
    };
    Ok(calls.iter().map(short).collect())
}

fn all_words() -> Vec<(&'static str, String)> {
    let in_the_image = IN_THE_IMAGE.map(|(word, call)| (word, format!("in the image: {call}")));
    let on_the_machine = ON_THE_MACHINE.map(|(word, call)| (word, call.to_string()));
    in_the_image.into_iter().chain(on_the_machine).collect()
}

fn check_words(planted: &Planted) -> Checked {
    let mut problems = Vec::new();
    for (word, expected) in all_words() {
        let calls = calls_of(planted, &[word])?;
        if calls != [expected.as_str()] {
            problems.push(format!("make {word} calls {calls:?}, not {expected}"));
        }
    }
    assert_no_problems("Makefile", &problems);
    Ok(())
}

/// clippy is told that a warning is an error.
pub fn check_lint(name: &str) -> Checked {
    let calls = calls_of(&repository(name)?, &["lint"])?;
    assert_eq!(calls, [format!("in the image: {LINT}")], "make lint");
    Ok(())
}

#[test]
fn each_word_calls_its_tool_or_script() -> Checked {
    check_words(&repository("make-words")?)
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
    check_words(&planted)?;
    let calls = calls_of(&planted, &["coverage", "m=app"])?;
    assert_eq!(calls.len(), 2, "make coverage beside its file: {calls:?}");
    Ok(())
}

#[test]
fn failure_of_a_call_is_red() -> Checked {
    let planted = repository("make-failures")?;
    let mut problems = Vec::new();
    for (word, _) in all_words() {
        planted.forget_calls()?;
        let run = planted.make(&[word], &[("EXIT_CODE", "3")])?;
        if !run.is_red() || planted.calls()?.is_empty() {
            problems.push(format!(
                "make {word} does not end with the failure of its call: {}",
                run.text
            ));
        }
    }
    assert_no_problems("Makefile", &problems);
    Ok(())
}

/// Cargo.lock decides about the packages, not the day of the run.
#[test]
fn coverage_is_measured_with_the_locked_packages() -> Checked {
    let planted = repository("make-coverage")?;
    let calls = calls_of(&planted, &["coverage", "m=app"])?;
    let command = calls.last().map_or("", String::as_str);
    let words: Vec<&str> = command.split_whitespace().collect();
    assert!(
        command.starts_with("in the image: cargo llvm-cov") && words.contains(&"--locked"),
        "make coverage has no --locked: {calls:?}"
    );
    Ok(())
}

/// A container knows no variable and no file of the machine that it is not given.
#[test]
fn container_of_the_tests_gets_the_summary() -> Checked {
    let planted = repository("make-summary")?;
    let summary = planted.new_summary()?;
    let summary = summary.to_string_lossy();
    let mut problems = Vec::new();
    for word in WITH_SUMMARY {
        planted.forget_calls()?;
        let variables = [("EXIT_CODE", "0"), ("GITHUB_STEP_SUMMARY", &*summary)];
        planted.make(&[word], &variables)?;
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

/// True when the path in the variable leads to this file, inside the container too.
fn hands_over(options: &str, file: &str) -> bool {
    let variable = values_of(options, "--env", "-e")
        .into_iter()
        .find_map(|value| value.strip_prefix("GITHUB_STEP_SUMMARY"));
    let Some(variable) = variable else {
        return false;
    };
    // `--env NAME` takes the value of the machine, `--env NAME=value` sets another one.
    let inside = variable.strip_prefix('=').unwrap_or(file);

    values_of(options, "--volume", "-v").iter().any(|volume| {
        // <path of the machine>:<path of the container>, a file or a folder above it.
        match volume.split(':').collect::<Vec<_>>()[..] {
            [from, to] | [from, to, "rw"] => {
                match (file.strip_prefix(from), inside.strip_prefix(to)) {
                    (Some(rest), Some(rest_inside)) => rest == rest_inside,
                    _ => false,
                }
            }
            _ => false,
        }
    })
}

/// The values of `--option value`, `--option=value` and `-o value`.
fn values_of<'a>(options: &'a str, long: &str, short: &str) -> Vec<&'a str> {
    let words: Vec<&str> = options.split_whitespace().collect();
    let behind = words
        .windows(2)
        .filter(|pair| pair[0] == long || pair[0] == short)
        .map(|pair| pair[1]);
    let joined = words
        .iter()
        .filter_map(|word| word.strip_prefix(long)?.strip_prefix('='));
    behind.chain(joined).collect()
}

/// The user of a GitHub machine is not the one of the image, and target/ belongs to the machine.
#[test]
fn container_runs_as_the_user_of_the_machine() -> Checked {
    let planted = repository("make-user")?;
    // The temp folder belongs to whoever runs this test.
    let user = fs::metadata(planted.root())
        .map_err(|error| error.to_string())?
        .uid()
        .to_string();
    let mut problems = Vec::new();
    for (word, _) in IN_THE_IMAGE {
        calls_of(&planted, &[word])?;
        for call in planted.calls()? {
            let options = in_workspace(&call).map_or("", |(options, _)| options);
            let users = values_of(options, "--user", "-u");
            let is_user = |value: &&str| value.split(':').next() == Some(user.as_str());
            if !users.first().is_some_and(is_user) {
                problems.push(format!("make {word} has no --user {user}: {call}"));
            }
        }
    }
    assert_no_problems("Makefile", &problems);
    Ok(())
}
