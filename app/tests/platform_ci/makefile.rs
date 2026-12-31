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

/// The words that run a command in the workspace image.
const IN_THE_IMAGE: [(&str, &str); 6] = [
    ("ci-format", "cargo fmt --check"),
    ("ci-leaks", "scripts/make/ci/ci-leaks.sh"),
    ("ci-audit", "scripts/make/ci/ci-audit.sh"),
    (
        "lint",
        "cargo clippy --workspace --all-targets --locked -- -D warnings",
    ),
    ("build", "cargo build --workspace --locked"),
    ("ci-tests", "scripts/make/ci/ci-tests.sh"),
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
            if user_of(options) != Some(user.as_str()) {
                problems.push(format!("make {word} has no --user {user}: {call}"));
            }
        }
    }
    assert_no_problems("Makefile", &problems);
    Ok(())
}

/// The user of `--user 1001`, `--user=1001` or `--user 1001:1001`.
fn user_of(options: &str) -> Option<&str> {
    let mut words = options.split([' ', '=']);
    words.find(|word| *word == "--user" || *word == "-u")?;
    words.next()?.split(':').next()
}
