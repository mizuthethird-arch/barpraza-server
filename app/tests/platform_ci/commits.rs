//! `ci-commits.sh`: the addresses, the messages and the files that must not exist.
//! The lines that the check looks for stand here in parts and are joined when a test runs.

use std::collections::BTreeSet;
use std::os::unix::fs::symlink;

use crate::planted::{
    Checked, GOOD_ADDRESS, Planted, Run, SCRIPTS, assert_no_orders, read_repo_text,
};

const SCRIPT: &str = "ci-commits.sh";

/// The first commit of dev that is not checked any more.
const START: &str = "7654a4573bf40da4e12bd8cd632fcdfa4127064e";

const RULES: [&str; 7] = [
    "author-address",
    "committer-address",
    "credit-line",
    "skip-word",
    "empty-range",
    "start-missing",
    "forbidden-file",
];

/// The address that GitHub writes as committer when it merges.
const GITHUB_ADDRESS: &str = "noreply@github.com";

const FORBIDDEN_FILES: [&str; 14] = [
    ".env",
    ".gitattributes",
    ".cargo",
    "rustfmt.toml",
    ".rustfmt.toml",
    "clippy.toml",
    ".clippy.toml",
    "rust-toolchain",
    "GNUmakefile",
    "makefile",
    "compose.override.yaml",
    "compose.override.yml",
    "docker-compose.override.yaml",
    "docker-compose.override.yml",
];

/// Fails for each call with the word in GIT_FAILS, after it printed what the real git prints.
const GIT_STAND_IN: &str = r#"#!/bin/sh
PATH=${PATH#*:}
git "$@"
code=$?
case " $* " in
*" $GIT_FAILS "*)
    echo "$GIT_FAILS" >> "$CALLS_FILE"
    exit 128
    ;;
esac
exit "$code"
"#;

/// A repository with one commit, which is the start of the range.
struct Range {
    planted: Planted,
    start: String,
}

impl Range {
    fn new(name: &str) -> Checked<Self> {
        let planted = Planted::with_git(name)?;
        planted.write("README.md", "A planted repository.\n")?;
        let start = planted.commit("Start")?;
        Ok(Self { planted, start })
    }

    /// Takes away everything after the start.
    fn reset(&self) -> Checked {
        self.planted
            .git(&["reset", "--quiet", "--hard", &self.start])?;
        self.planted.git(&["clean", "--quiet", "-ffdx"])?;
        Ok(())
    }

    fn check(&self) -> Checked<Run> {
        self.check_with(&[])
    }

    fn check_with(&self, variables: &[(&str, &str)]) -> Checked<Run> {
        let mut all = vec![("CI_START", self.start.as_str())];
        all.extend(variables);
        self.planted.run_script(SCRIPT, &all)
    }
}

#[test]
fn good_commits_are_accepted() -> Checked {
    let range = Range::new("commits-good")?;
    for (what, committer, message) in [
        ("a plain commit", GOOD_ADDRESS, "Add a table"),
        ("a merge by GitHub", GITHUB_ADDRESS, "Merge a branch"),
        (
            "credit words inside a line",
            GOOD_ADDRESS,
            &format!(
                "Read the line\n\nThe word {} is not at its start.",
                credit_starts()[0]
            ),
        ),
        (
            "a line that only begins alike",
            GOOD_ADDRESS,
            "Generate the files\n\nGenerated files stay out.",
        ),
        (
            "skip words without brackets",
            GOOD_ADDRESS,
            "Explain how to skip ci",
        ),
    ] {
        range.reset()?;
        range
            .planted
            .commit_as(GOOD_ADDRESS, committer, &format!("planted {message}"))?;
        let run = range.check()?;
        assert_eq!(run.code, Some(0), "{what}: {}", run.text);
        assert_says_nothing_of_others(what, &run);
    }
    Ok(())
}

#[test]
fn wrong_addresses_are_refused() -> Checked {
    let range = Range::new("commits-addresses")?;
    let wrong = "dev@example.com";
    for (author, committer, rule) in [
        (wrong, GOOD_ADDRESS, "author-address"),
        // Only a committer may be GitHub itself.
        (GITHUB_ADDRESS, GOOD_ADDRESS, "author-address"),
        (
            "dev@users.noreply.github.com.example.com",
            GOOD_ADDRESS,
            "author-address",
        ),
        (
            "dev@users-noreply-github-com",
            GOOD_ADDRESS,
            "author-address",
        ),
        (
            "dev@other-users.noreply.github.com",
            GOOD_ADDRESS,
            "author-address",
        ),
        (GOOD_ADDRESS, wrong, "committer-address"),
        (
            GOOD_ADDRESS,
            "other-noreply@github.com",
            "committer-address",
        ),
        (
            GOOD_ADDRESS,
            "noreply@github.com.example.com",
            "committer-address",
        ),
        (GOOD_ADDRESS, "noreply@github-com", "committer-address"),
        (
            GOOD_ADDRESS,
            "dev@other-users.noreply.github.com",
            "committer-address",
        ),
        (
            GOOD_ADDRESS,
            "dev@users.noreply.github.com.example.com",
            "committer-address",
        ),
    ] {
        range.reset()?;
        let commit = range
            .planted
            .commit_as(author, committer, "planted message")?;
        let run = range.check()?;
        let what = format!("author {author}, committer {committer}");
        assert_refused(&what, &run, &[rule]);
        assert_names_commit(&what, &run, &commit);
    }
    Ok(())
}

/// git can show another address than the one in the commit.
#[test]
fn mailmap_does_not_hide_an_address() -> Checked {
    let range = Range::new("commits-mailmap")?;
    let mailmap = format!("Dev <{GOOD_ADDRESS}> <dev@example.com>\n");
    range.planted.write(".mailmap", mailmap)?;
    range
        .planted
        .commit_as("dev@example.com", "dev@example.com", "planted message")?;
    let run = range.check()?;
    assert_refused(".mailmap", &run, &["author-address", "committer-address"]);
    Ok(())
}

#[test]
fn credit_lines_are_refused() -> Checked {
    let range = Range::new("commits-credits")?;
    for start in credit_starts() {
        for start in [start.clone(), start.to_lowercase(), start.to_uppercase()] {
            for message in [
                format!("{start} planted"),
                format!("planted\n\nText.\n{start} planted\nMore text."),
            ] {
                range.reset()?;
                let commit = range.planted.commit(&message)?;
                let run = range.check()?;
                assert_refused(&message, &run, &["credit-line"]);
                assert_names_commit(&message, &run, &commit);
            }
        }
    }
    Ok(())
}

#[test]
fn skip_words_are_refused() -> Checked {
    let range = Range::new("commits-skip-words")?;
    for word in skip_words() {
        for message in [
            format!("planted {word}"),
            format!("planted\n\nText.\n\n{word} true"),
        ] {
            range.reset()?;
            let commit = range.planted.commit(&message)?;
            let run = range.check()?;
            assert_refused(&message, &run, &["skip-word"]);
            assert_names_commit(&message, &run, &commit);
        }
    }
    Ok(())
}

#[test]
fn every_commit_of_the_range_is_checked() -> Checked {
    let range = Range::new("commits-every")?;
    let planted = &range.planted;
    let bad = format!("planted {}", skip_words()[0]);

    let older = planted.commit(&bad)?;
    planted.commit("A good commit")?;
    let run = range.check()?;
    assert_refused("a bad commit before a good one", &run, &["skip-word"]);
    assert_names_commit("a bad commit before a good one", &run, &older);

    range.reset()?;
    planted.git(&["checkout", "--quiet", "-B", "side"])?;
    let on_side = planted.commit(&bad)?;
    planted.git(&["checkout", "--quiet", "dev"])?;
    planted.merge("side", "Merge the side")?;
    let run = range.check()?;
    assert_refused("a bad commit of a merged branch", &run, &["skip-word"]);
    assert_names_commit("a bad commit of a merged branch", &run, &on_side);

    range.reset()?;
    planted.git(&["checkout", "--quiet", "-B", "side"])?;
    planted.commit("A good commit")?;
    planted.git(&["checkout", "--quiet", "dev"])?;
    let merge = planted.merge("side", &bad)?;
    let run = range.check()?;
    assert_refused("a bad merge commit", &run, &["skip-word"]);
    assert_names_commit("a bad merge commit", &run, &merge);
    Ok(())
}

/// One run shows every fault.
#[test]
fn all_faults_are_named_in_one_run() -> Checked {
    let range = Range::new("commits-all-faults")?;
    let planted = &range.planted;
    let first = planted.commit_as("dev@example.com", GOOD_ADDRESS, "planted message")?;
    let second = planted.commit(&format!("{} planted", credit_starts()[0]))?;
    planted.write("makefile", "")?;
    let third = planted.commit(&format!("planted {}", skip_words()[0]))?;

    let run = range.check()?;
    let rules = [
        "author-address",
        "credit-line",
        "skip-word",
        "forbidden-file",
    ];
    assert_refused("four faults", &run, &rules);
    for commit in [first, second, third] {
        assert_names_commit("four faults", &run, &commit);
    }
    Ok(())
}

#[test]
fn commits_up_to_the_start_are_not_checked() -> Checked {
    let planted = Planted::with_git("commits-before-start")?;
    planted.commit_as("dev@example.com", "dev@example.com", "planted message")?;
    let start = planted.commit(&format!("planted {}", skip_words()[0]))?;
    planted.commit("A good commit")?;
    let run = planted.run_script(SCRIPT, &[("CI_START", &start)])?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    Ok(())
}

#[test]
fn empty_range_is_refused() -> Checked {
    let range = Range::new("commits-empty")?;
    let run = range.check()?;
    assert_refused("no commit after the start", &run, &["empty-range"]);

    range.planted.commit("A good commit")?;
    let run = range.check()?;
    assert!(run.is_green(), "one commit after the start: {}", run.text);
    Ok(())
}

#[test]
fn missing_start_is_refused_with_a_hint() -> Checked {
    let range = Range::new("commits-start")?;
    let planted = &range.planted;
    planted.git(&["checkout", "--quiet", "-b", "side"])?;
    let on_side = planted.commit("A commit of another branch")?;
    planted.git(&["checkout", "--quiet", "dev"])?;
    planted.commit("A good commit")?;
    let run = range.check()?;
    assert!(run.is_green(), "the start is there: {}", run.text);

    let unknown = "1234567890".repeat(4);
    for (what, variables) in [
        ("an unknown start", vec![("CI_START", unknown.as_str())]),
        ("no ancestor", vec![("CI_START", on_side.as_str())]),
        // The planted repository does not have the start of this one.
        ("the start of the script itself", vec![]),
    ] {
        let run = planted.run_script(SCRIPT, &variables)?;
        assert_refused(what, &run, &["start-missing"]);
        let hint = run.text.to_lowercase();
        assert!(
            hint.contains("merge") && hint.contains("newest dev"),
            "{what}: the hint to merge the newest dev first is missing: {}",
            run.text
        );
    }
    Ok(())
}

/// A tag with a short number as its name wins over the commit, so all 40 digits stand there.
#[test]
fn start_of_the_script_has_40_digits() -> Checked {
    let script = read_repo_text(&format!("{SCRIPTS}/{SCRIPT}"))?;
    assert!(script.contains(START), "{SCRIPT} does not name {START}");
    Ok(())
}

/// On a pull request HEAD is a merge that GitHub makes, with the real address of a person.
#[test]
fn range_ends_at_ci_end() -> Checked {
    let range = Range::new("commits-end")?;
    let planted = &range.planted;
    let merge = |message: &str| -> Checked {
        planted.git(&["checkout", "--quiet", "-B", "pull-request"])?;
        planted.commit(message)?;
        planted.git(&["checkout", "--quiet", "dev"])?;
        let merge = ["merge", "--quiet", "--no-ff", "-m", "Merge", "pull-request"];
        planted.git_as("dev@example.com", GITHUB_ADDRESS, &merge)?;
        Ok(())
    };
    let end = [("CI_END", "HEAD^2")];

    merge("A good commit")?;
    let run = range.check_with(&end)?;
    assert_eq!(run.code, Some(0), "up to HEAD^2: {}", run.text);
    let run = range.check()?;
    assert_refused("up to HEAD", &run, &["author-address"]);

    range.reset()?;
    merge(&format!("planted {}", skip_words()[0]))?;
    let run = range.check_with(&end)?;
    assert_refused("a bad commit up to HEAD^2", &run, &["skip-word"]);

    let run = range.check_with(&[("CI_END", "no-such-commit")])?;
    assert!(run.is_red(), "an unknown end is accepted: {}", run.text);
    Ok(())
}

/// The merge of GitHub holds the start, because dev has it, but the branch itself does not.
#[test]
fn branch_from_before_the_start_has_to_merge_dev() -> Checked {
    let planted = Planted::with_git("commits-old-branch")?;
    planted.commit("Before the start")?;
    planted.git(&["checkout", "--quiet", "-b", "pull-request"])?;
    planted.commit("A commit of the branch")?;
    planted.git(&["checkout", "--quiet", "dev"])?;
    let start = planted.commit("Start")?;
    planted.merge("pull-request", "Merge")?;
    let range = [("CI_START", start.as_str()), ("CI_END", "HEAD^2")];
    let run = planted.run_script(SCRIPT, &range)?;
    assert_refused("a branch from before the start", &run, &["start-missing"]);

    planted.git(&["checkout", "--quiet", "pull-request"])?;
    planted.merge(&start, "Merge the newest dev")?;
    planted.git(&["checkout", "--quiet", "dev"])?;
    planted.merge("pull-request", "Merge")?;
    let run = planted.run_script(SCRIPT, &range)?;
    assert_eq!(run.code, Some(0), "after the merge of dev: {}", run.text);
    Ok(())
}

#[test]
fn failing_git_is_red() -> Checked {
    let range = Range::new("commits-git-fails")?;
    range.planted.commit("A good commit")?;
    range.planted.stand_in("git", GIT_STAND_IN)?;
    let run = range.check_with(&[("GIT_FAILS", "nothing")])?;
    assert!(run.is_green(), "git works: {}", run.text);

    // The script may use only some of them. A call that did not happen cannot fail.
    for word in ["ls-files", "log", "rev-list", "merge-base", "show"] {
        range.planted.forget_calls()?;
        let run = range.check_with(&[("GIT_FAILS", word)])?;
        let was_called = !range.planted.calls()?.is_empty();
        assert!(was_called || word != "ls-files", "git ls-files is not read");
        assert!(
            !was_called || run.is_red(),
            "git {word} failed and the check is green: {}",
            run.text
        );
    }

    let no_repository = Planted::new("commits-no-repository")?;
    let run = no_repository.run_script(SCRIPT, &[("CI_START", START)])?;
    assert!(run.is_red(), "a folder without git: {}", run.text);
    Ok(())
}

#[test]
fn forbidden_files_are_refused_in_any_folder() -> Checked {
    let range = Range::new("commits-forbidden")?;
    let folders = [
        "",
        "planted-folder/",
        "planted/ñandú/",
        "planted\n::error::folder/",
    ];
    range.planted.commit("A good message")?;
    let run = range.check()?;
    assert_eq!(run.code, Some(0), "no forbidden file: {}", run.text);
    for name in FORBIDDEN_FILES {
        for folder in folders {
            // The check asks git for the files it knows, so they need no commit.
            let file = format!("{folder}{name}");
            range.planted.write(&file, "")?;
            range.planted.git(&["add", &file])?;
            let what = format!("{folder:?} with {name}");
            assert_forbids(&what, &range.check()?, name);
            range.planted.git(&["rm", "--quiet", "--force", &file])?;
        }
    }
    Ok(())
}

/// git lists the files of a folder, and a link has no files.
#[test]
fn cargo_settings_are_refused_as_folder_and_as_link() -> Checked {
    let range = Range::new("commits-cargo")?;
    let planted = &range.planted;
    for folder in ["", "crates/kernel/"] {
        range.reset()?;
        planted.write(&format!("{folder}.cargo/config.toml"), "")?;
        planted.commit("A good message")?;
        assert_forbids("a folder .cargo", &range.check()?, ".cargo");

        range.reset()?;
        planted.write(&format!("{folder}settings/config.toml"), "")?;
        let link = planted.root().join(folder).join(".cargo");
        symlink("settings", link).map_err(|error| format!("cannot make a link: {error}"))?;
        planted.commit("A good message")?;
        assert_forbids("a link .cargo", &range.check()?, ".cargo");
    }
    Ok(())
}

#[test]
fn files_with_similar_names_are_accepted() -> Checked {
    let range = Range::new("commits-similar")?;
    for name in [
        ".env.example",
        "test.env",
        "docs/env",
        "docs/my.gitattributes",
        ".cargo-notes",
        "docs/x.cargo",
        "docs/my-rustfmt.toml",
        "docs/rustfmt-toml",
        "clippy.toml.md",
        "rust-toolchain.toml",
        "Makefile",
        "docs/GNUmakefile.md",
        "docs/remakefile",
        "compose.yaml",
        "compose.override.yaml.md",
    ] {
        range.planted.write(name, "")?;
    }
    range.planted.commit("A good commit")?;
    // The file of one machine: git does not know it.
    range.planted.write(".env", "")?;
    let run = range.check()?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    Ok(())
}

// The lines the check looks for

fn credit_starts() -> [String; 5] {
    [
        ["Co-auth", "ored-by:"],
        ["Generat", "ed with"],
        ["Generat", "ed by"],
        ["Claude-", "Session:"],
        // The robot sign.
        ["\u{1f916}", ""],
    ]
    .map(|parts| parts.concat())
}

fn skip_words() -> [String; 6] {
    [
        ["[skip", " ci]"],
        ["[ci", " skip]"],
        ["[no", " ci]"],
        ["[skip", " actions]"],
        ["[actions", " skip]"],
        ["skip-", "checks:"],
    ]
    .map(|parts| parts.concat())
}

// Checks

/// The check ends with 1 and names exactly these rules.
#[track_caller]
fn assert_refused(what: &str, run: &Run, rules: &[&str]) {
    let words: BTreeSet<&str> = words_of(&run.text);
    let named: BTreeSet<&str> = RULES.into_iter().filter(|r| words.contains(r)).collect();
    let expected: BTreeSet<&str> = rules.iter().copied().collect();
    assert_eq!(named, expected, "{what}: the rules in: {}", run.text);
    assert_eq!(run.code, Some(1), "{what}: the exit code. {}", run.text);
    assert_says_nothing_of_others(what, run);
}

#[track_caller]
fn assert_forbids(what: &str, run: &Run, name: &str) {
    assert_refused(what, run, &["forbidden-file"]);
    assert!(
        words_of(&run.text).contains(name),
        "{what}: {name} is not named: {}",
        run.text
    );
}

/// A commit may be written with fewer digits, as git does it.
#[track_caller]
fn assert_names_commit(what: &str, run: &Run, commit: &str) {
    let short = commit.get(..7).unwrap_or(commit);
    assert!(
        run.text.contains(short),
        "{what}: the commit {commit} is not named: {}",
        run.text
    );
}

/// Every planted message and folder holds the word planted, every address holds an @.
#[track_caller]
fn assert_says_nothing_of_others(what: &str, run: &Run) {
    for secret in ["planted", "@"] {
        assert!(
            !run.text.contains(secret),
            "{what}: the output holds a text or an address of others: {}",
            run.text
        );
    }
    assert_no_orders(what, &run.text);
}

fn words_of(text: &str) -> BTreeSet<&str> {
    let is_part = |letter: char| letter.is_alphanumeric() || ['.', '-', '_'].contains(&letter);
    text.split(|letter| !is_part(letter)).collect()
}
