//! `ci-leaks.sh`: the real gitleaks reads the whole history of planted repositories.
//! A key never stands whole in this file: the leak scan reads this repository too.

use std::sync::OnceLock;

use crate::planted::{Checked, GOOD_ADDRESS, Planted, assert_no_orders, need_tool, read_repo_text};

const SCRIPT: &str = "ci-leaks.sh";
const CONFIG: &str = ".gitleaks.toml";
const IGNORED: &str = ".gitleaksignore";

/// Prints what the real gitleaks prints after a git error in the middle: some commits, and 0.
const GITLEAKS_AFTER_GIT_ERROR: &str = r#"#!/bin/sh
echo "7:56PM ERR [git] fatal: a planted git error" >&2
echo "7:56PM ERR error=\"stderr is not empty\"" >&2
echo "7:56PM INF 5 commits scanned." >&2
echo "7:56PM INF no leaks found" >&2
"#;

/// The same without the error.
const GITLEAKS_WITHOUT_ERROR: &str = r#"#!/bin/sh
echo "7:56PM INF 5 commits scanned." >&2
echo "7:56PM INF no leaks found" >&2
"#;

/// A git that cannot read the history.
const GIT_WITHOUT_LOG: &str = r#"#!/bin/sh
PATH=${PATH#*:}
case " $* " in
*" log "*)
    echo "fatal: a planted git error" >&2
    exit 128
    ;;
esac
exec git "$@"
"#;

/// Looks like the token of an account and opens nothing.
fn planted_key() -> String {
    [
        "gh",
        "p_",
        "R7kQ2mXw9L",
        "tZ4vBn8HcJ",
        "5sYd3FgA6p",
        "UeK1rT",
    ]
    .concat()
}

/// Asks once for all tests, because each start of gitleaks takes a moment.
fn need_gitleaks() -> Checked {
    static ANSWER: OnceLock<Checked> = OnceLock::new();
    ANSWER
        .get_or_init(|| need_tool("gitleaks", "version"))
        .clone()
}

/// A repository with the settings of this one and one good commit.
fn repository(name: &str) -> Checked<Planted> {
    need_gitleaks()?;
    let planted = Planted::with_git(name)?;
    planted.copy(CONFIG)?;
    planted.copy(IGNORED)?;
    planted.write("README.md", "A planted repository.\n")?;
    planted.commit("Start")?;
    Ok(planted)
}

#[track_caller]
fn assert_clean(what: &str, planted: &Planted) -> Checked {
    let run = planted.run_script(SCRIPT, &[])?;
    assert_eq!(run.code, Some(0), "{what}: {}", run.text);
    Ok(())
}

/// Red, and the key itself is not in the output.
#[track_caller]
fn assert_leak(what: &str, planted: &Planted) -> Checked {
    let run = planted.run_script(SCRIPT, &[])?;
    assert!(run.is_red(), "{what}: the key is not found: {}", run.text);
    assert!(
        !run.text.contains(&planted_key()),
        "{what}: the output holds the key"
    );
    assert_no_orders(what, &run.text);
    Ok(())
}

#[test]
fn leaked_key_is_found() -> Checked {
    let key = planted_key();
    let rows = [
        ("a text file", "notes.txt", format!("{key}\n")),
        (
            "a line that allows it",
            "notes.txt",
            format!("{key} # gitleaks:allow\n"),
        ),
        // A zero byte makes the file binary for git, and git shows no lines of it.
        ("a binary file", "data.txt", format!("a\0b\n{key}\n")),
        (
            "a test file",
            "crates/testkit/src/keys.rs",
            format!("{key}\n"),
        ),
    ];
    // Every start of gitleaks takes half a second, so there is one for each row.
    let planted = repository("leaks-found")?;
    assert_clean("before the keys", &planted)?;
    for (what, file, content) in rows {
        planted.git(&["checkout", "--quiet", "-B", "side", "dev"])?;
        planted.write(file, content)?;
        planted.commit("A commit with a key")?;
        // A later commit does not take it out of the history.
        planted.git(&["rm", "--quiet", file])?;
        planted.commit("Take the key away")?;
        assert_leak(what, &planted)?;
    }
    Ok(())
}

#[test]
fn key_in_the_first_commit_is_found() -> Checked {
    need_gitleaks()?;
    let planted = Planted::with_git("leaks-first-commit")?;
    planted.copy(CONFIG)?;
    planted.copy(IGNORED)?;
    planted.write("notes.txt", planted_key())?;
    planted.commit("Start")?;
    planted.git(&["rm", "--quiet", "notes.txt"])?;
    planted.commit("Take the key away")?;
    assert_leak("the first commit", &planted)?;
    Ok(())
}

/// The key stands in no branch, only in what the merge itself changed.
#[test]
fn key_in_a_merge_commit_is_found() -> Checked {
    let planted = repository("leaks-merge")?;
    start_merge(&planted)?;
    planted.commit("Merge the side")?;
    assert_clean("a merge without a key", &planted)?;

    let planted = repository("leaks-merge-with-key")?;
    start_merge(&planted)?;
    planted.write("merged.txt", planted_key())?;
    planted.commit("Merge the side")?;
    assert_leak("a merge with a key", &planted)?;
    Ok(())
}

/// Merges the branch side, but leaves the commit to the test.
fn start_merge(planted: &Planted) -> Checked {
    planted.git(&["checkout", "--quiet", "-b", "side"])?;
    planted.write("side.txt", "The side.\n")?;
    planted.commit("A commit of the side")?;
    planted.git(&["checkout", "--quiet", "dev"])?;
    planted.git(&["merge", "--quiet", "--no-ff", "--no-commit", "side"])?;
    Ok(())
}

/// A finding that is named stays quiet, also when a merge brings it to another branch.
#[test]
fn named_finding_is_ignored_in_its_commit_only() -> Checked {
    let planted = repository("leaks-named")?;
    planted.git(&["checkout", "--quiet", "-b", "side"])?;
    planted.write("notes.txt", planted_key())?;
    let commit = planted.commit("A false hit")?;
    assert_leak("before it is named", &planted)?;

    planted.write(
        IGNORED,
        format!("{}{commit}:notes.txt:github-pat:1\n", ignored_lines()?),
    )?;
    planted.commit("Name the false hit")?;
    assert_clean("after it is named", &planted)?;

    planted.git(&["checkout", "--quiet", "dev"])?;
    planted.write("dev.txt", "Another commit of dev.\n")?;
    planted.commit("A commit of dev")?;
    planted.merge("side", "Merge the side")?;
    assert_clean("after the merge", &planted)?;

    planted.write("more.txt", planted_key())?;
    planted.commit("Another key")?;
    assert_leak("the same key in another file", &planted)?;
    Ok(())
}

fn ignored_lines() -> Checked<String> {
    let text = read_repo_text(IGNORED)?;
    Ok(format!("{}\n", text.trim_end()))
}

#[test]
fn only_the_history_of_head_is_read() -> Checked {
    let planted = repository("leaks-other-branch")?;
    planted.git(&["checkout", "--quiet", "-b", "side"])?;
    planted.write("notes.txt", planted_key())?;
    planted.commit("A key on another branch")?;
    assert_leak("the branch with the key", &planted)?;
    planted.git(&["checkout", "--quiet", "dev"])?;
    assert_clean("the branch without it", &planted)
}

/// gitleaks itself ends with 0 in each of these cases.
#[test]
fn scan_of_0_commits_is_red() -> Checked {
    let planted = repository("leaks-0-commits")?;
    planted.git(&["checkout", "--quiet", "--orphan", "empty"])?;
    planted.git(&["rm", "--quiet", "--cached", "-r", "."])?;
    let no_changes = ["commit", "--quiet", "--allow-empty", "--message", "Empty"];
    planted.git_as(GOOD_ADDRESS, GOOD_ADDRESS, &no_changes)?;
    let run = planted.run_script(SCRIPT, &[])?;
    assert!(run.is_red(), "a history without a change: {}", run.text);

    // `10 commits scanned` holds the text `0 commits scanned`.
    planted.git(&["checkout", "--quiet", "--force", "dev"])?;
    for number in 2..=10 {
        planted.write("number.txt", format!("{number}\n"))?;
        planted.commit(&format!("Commit {number}"))?;
    }
    assert_clean("10 commits", &planted)
}

#[test]
fn git_error_is_red() -> Checked {
    let planted = repository("leaks-git-error")?;
    assert_clean("git works", &planted)?;
    planted.stand_in("git", GIT_WITHOUT_LOG)?;
    let run = planted.run_script(SCRIPT, &[])?;
    assert!(run.is_red(), "git cannot read the history: {}", run.text);

    let planted = repository("leaks-late-git-error")?;
    planted.stand_in("gitleaks", GITLEAKS_WITHOUT_ERROR)?;
    assert_clean("gitleaks without an error", &planted)?;
    planted.stand_in("gitleaks", GITLEAKS_AFTER_GIT_ERROR)?;
    let run = planted.run_script(SCRIPT, &[])?;
    assert!(run.is_red(), "an error after some commits: {}", run.text);

    let no_repository = Planted::new("leaks-no-repository")?;
    no_repository.copy(CONFIG)?;
    no_repository.copy(IGNORED)?;
    let run = no_repository.run_script(SCRIPT, &[])?;
    assert!(run.is_red(), "a folder without git: {}", run.text);
    Ok(())
}
