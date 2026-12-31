//! `ci-leaks.sh`: the real gitleaks reads the whole history of planted repositories.
//! A key never stands whole in this file: the leak scan reads this repository too.

use std::sync::OnceLock;

use crate::makefile::sorted_words;
use crate::planted::{
    ANSWERS, Checked, GOOD_ADDRESS, Planted, assert_no_orders, long_text, need_tool, read_repo_text,
};

const SCRIPT: &str = "ci-leaks.sh";
const CONFIG: &str = ".gitleaks.toml";
const IGNORED: &str = ".gitleaksignore";

/// What the real gitleaks prints after a scan without a finding.
const NO_LEAKS: &str = "7:56PM INF 5 commits scanned.\n7:56PM INF no leaks found\n";

/// A git that cannot read the history.
const GIT_WITHOUT_LOG: &str = r#"#!/bin/sh
PATH=${PATH#*:}
case " $* " in
*" log "*) echo "fatal: a planted git error" >&2; exit 128 ;;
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
    let run = planted.assert_red(what, SCRIPT, &[])?;
    assert!(
        !run.text.contains(&planted_key()),
        "{what}: the output holds the key"
    );
    assert_no_orders(what, &run.text);
    Ok(())
}

/// The whole call: another option can leave out commits, files or rules. The options may stand
/// in any order.
pub fn check_call(name: &str) -> Checked {
    let planted = Planted::with_git(name)?;
    planted.copy(CONFIG)?;
    planted.copy(IGNORED)?;
    planted.commit("Start")?;
    planted.stand_in("gitleaks", ANSWERS)?;
    planted.answer("gitleaks", NO_LEAKS, 0)?;
    assert_clean("a scan without a finding", &planted)?;

    let calls = planted.calls()?;
    let [call] = &calls[..] else {
        return Err(format!("{SCRIPT} calls gitleaks {} times", calls.len()));
    };
    let expected = "gitleaks git --config .gitleaks.toml --redact --ignore-gitleaks-allow \
                    --log-opts --remerge-diff --text HEAD";
    let mut words = sorted_words(call);
    // They only change how the output looks. `.` is the folder and 100 percent is all of a key.
    // --verbose is not among them: it prints the names of files as they are.
    let free = ["--no-banner", "--no-color", ".", "100"];
    words.retain(|word| !free.contains(word));
    assert_eq!(words, sorted_words(expected), "the words of: {call}");
    Ok(())
}

/// A later commit takes each key away again, and that does not help.
#[test]
fn leaked_key_is_found() -> Checked {
    let allowed = format!("{} # gitleaks:allow\n", planted_key());
    // For git a file with a zero byte is a binary file.
    let binary = format!("\0\u{1}\n{}\n\0", planted_key());
    for (number, (what, file, text)) in [
        ("a line that allows its key", "notes.txt", allowed),
        ("a binary file", "picture.dat", binary),
        ("a name that is an order", "n\n::error::x", planted_key()),
    ]
    .into_iter()
    .enumerate()
    {
        let planted = repository(&format!("leaks-found-{number}"))?;
        planted.write(file, text)?;
        planted.commit("A commit with a key")?;
        planted.git(&["rm", "--quiet", file])?;
        planted.commit("Take the key away")?;
        assert_leak(what, &planted)?;
    }
    Ok(())
}

/// On a pull request HEAD is a merge. The key stands in a commit of the branch, or only in
/// what the merge itself changed.
#[test]
fn key_behind_a_merge_is_found() -> Checked {
    let planted = repository("leaks-merge")?;
    start_merge(&planted, "The side.\n")?;
    planted.commit("Merge the side")?;
    assert_clean("a merge without a key", &planted)?;

    let planted = repository("leaks-merge-with-key")?;
    start_merge(&planted, "The side.\n")?;
    planted.write("merged.txt", planted_key())?;
    planted.commit("Merge the side")?;
    assert_leak("a merge with a key", &planted)?;

    let planted = repository("leaks-branch-with-key")?;
    start_merge(&planted, &planted_key())?;
    planted.commit("Merge the side")?;
    assert_leak("a merged branch with a key", &planted)
}

/// Merges a branch with one commit of this text, but leaves the merge commit to the test.
fn start_merge(planted: &Planted, text: &str) -> Checked {
    planted.git(&["checkout", "--quiet", "-b", "side"])?;
    planted.write("side.txt", text)?;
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

/// gitleaks itself ends with 0 in each of these cases.
#[test]
fn scan_of_0_commits_is_red() -> Checked {
    let planted = repository("leaks-0-commits")?;
    planted.git(&["checkout", "--quiet", "--orphan", "empty"])?;
    planted.git(&["rm", "--quiet", "--cached", "-r", "."])?;
    let no_changes = ["commit", "--quiet", "--allow-empty", "--message", "Empty"];
    planted.git_as(GOOD_ADDRESS, GOOD_ADDRESS, &no_changes)?;
    planted.assert_red("a history without a change", SCRIPT, &[])?;

    // `10 commits scanned` holds the text `0 commits scanned`.
    planted.git(&["checkout", "--quiet", "--force", "dev"])?;
    for number in 2..=10 {
        planted.write("number.txt", format!("{number}\n"))?;
        planted.commit(format!("Commit {number}"))?;
    }
    assert_clean("10 commits", &planted)
}

#[test]
fn git_error_is_red() -> Checked {
    let planted = repository("leaks-git-error")?;
    planted.assert_red_without("git", SCRIPT)?;
    planted.stand_in("git", GIT_WITHOUT_LOG)?;
    planted.assert_red("a git without a history", SCRIPT, &[])?;

    let no_repository = Planted::new("leaks-no-repository")?;
    no_repository.copy(CONFIG)?;
    no_repository.copy(IGNORED)?;
    no_repository.assert_red("a folder without git", SCRIPT, &[])?;
    Ok(())
}

/// The real gitleaks ends with 0 after a git error and after a scan of nothing.
#[test]
fn only_a_whole_scan_is_green() -> Checked {
    let planted = repository("leaks-answers")?;
    planted.stand_in("gitleaks", ANSWERS)?;
    for text in [NO_LEAKS.to_string(), format!("{NO_LEAKS}{}", long_text())] {
        planted.answer("gitleaks", &text, 0)?;
        assert_clean("a scan without a finding", &planted)?;
    }

    let git_error = "7:56PM ERR [git] fatal: a planted git error\n\
                     7:56PM ERR error=\"stderr is not empty\"\n";
    for (what, text, code) in [
        (
            "an error and some commits",
            &*format!("{git_error}{NO_LEAKS}"),
            0,
        ),
        ("an error and no commit", git_error, 0),
        ("a finding", NO_LEAKS, 1),
        ("another number", NO_LEAKS, 2),
        ("a killed gitleaks", NO_LEAKS, 137),
        ("no line with the commits", "7:56PM INF no leaks found\n", 0),
        ("0 commits", "7:56PM INF 0 commits scanned.\n", 0),
        ("no output", "", 0),
    ] {
        for text in [text.to_string(), format!("{text}{}", long_text())] {
            planted.answer("gitleaks", &text, code)?;
            planted.assert_red(what, SCRIPT, &[])?;
        }
    }
    planted.assert_red_without("gitleaks", SCRIPT)
}
