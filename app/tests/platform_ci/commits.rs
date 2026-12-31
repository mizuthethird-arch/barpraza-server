//! `ci-commits.sh`: the addresses, the messages and the files that must not exist.
//! The lines that the check looks for stand here in parts and are joined when a test runs.

use std::collections::BTreeSet;
use std::os::unix::fs::symlink;

use crate::planted::{Checked, GOOD_ADDRESS, Planted, Run, assert_no_orders};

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

/// Writes down each call and ends as the real git, but the call with the number in GIT_FAILS
/// fails after it printed everything. A folder can be made only once, so two calls at the same
/// moment never get the same number.
const GIT_STAND_IN: &str = r#"#!/bin/sh
PATH=${PATH#*:}
printf '%s\n' "$(echo "git $*" | tr '\n' ' ')" >> "$CALLS_FILE"
folder="$ANSWERS/git-fails-$GIT_FAILS"
mkdir -p "$folder"
number=1
while ! mkdir "$folder/$number" 2>/dev/null; do number=$((number + 1)); done
git "$@"
code=$?
[ "$number" != "$GIT_FAILS" ] || exit 128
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

    /// Adds a commit that breaks these rules.
    fn add(&self, message: &str, rules: &[&'static str]) -> Checked<Row> {
        self.add_as(GOOD_ADDRESS, GOOD_ADDRESS, message, rules)
    }

    fn add_as(
        &self,
        author: &str,
        committer: &str,
        message: &str,
        rules: &[&'static str],
    ) -> Checked<Row> {
        let commit = self.planted.commit_as(author, committer, message)?;
        Ok(Row {
            // Two commits can have the same message.
            what: format!("{commit}, {message:?} by {author}, committed by {committer}"),
            commit,
            rules: rules.to_vec(),
        })
    }
}

/// A commit of the range, with the rules that it breaks.
struct Row {
    commit: String,
    what: String,
    rules: Vec<&'static str>,
}

#[test]
fn good_commits_are_accepted() -> Checked {
    let range = Range::new("commits-good")?;
    let credit = credit_starts()[0].clone();
    range.add("A planted commit", &[])?;
    range.add_as(GOOD_ADDRESS, GITHUB_ADDRESS, "A planted merge", &[])?;
    // Words that only look like a credit line or a skip word.
    range.add(&format!("planted\n\nThe word {credit} is not first."), &[])?;
    range.add("planted\n\nGenerated files stay out.", &[])?;
    range.add("planted words that explain how to skip ci", &[])?;

    let run = range.check()?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    assert_says_nothing_of_others("good commits", &run);
    Ok(())
}

#[test]
fn wrong_addresses_are_refused() -> Checked {
    let range = Range::new("commits-addresses")?;
    let mut rows = vec![range.add("planted", &[])?];
    for author in [
        "dev@example.com",
        // Only a committer may be GitHub itself.
        GITHUB_ADDRESS,
        "dev@users.noreply.github.com.example.com",
        "dev@users-noreply-github-com",
        "dev@other-users.noreply.github.com",
    ] {
        rows.push(range.add_as(author, GOOD_ADDRESS, "planted", &["author-address"])?);
    }
    for committer in [
        "dev@example.com",
        "other-noreply@github.com",
        "noreply@github.com.example.com",
        "noreply@github-com",
        "dev@other-users.noreply.github.com",
        "dev@users.noreply.github.com.example.com",
    ] {
        rows.push(range.add_as(GOOD_ADDRESS, committer, "planted", &["committer-address"])?);
    }
    assert_blames(&range.check()?, &rows);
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
    let mut rows = vec![range.add("planted", &[])?];
    for start in credit_starts() {
        for start in [start.clone(), start.to_lowercase(), start.to_uppercase()] {
            for message in [
                format!("{start} planted"),
                format!("planted\n\nText.\n{start} planted\nMore text."),
            ] {
                rows.push(range.add(&message, &["credit-line"])?);
            }
        }
    }
    assert_blames(&range.check()?, &rows);
    Ok(())
}

#[test]
fn skip_words_are_refused() -> Checked {
    let range = Range::new("commits-skip-words")?;
    let mut rows = vec![range.add("planted", &[])?];
    for word in skip_words() {
        for message in [
            format!("planted {word}"),
            format!("planted\n\nText.\n\n{word} true"),
        ] {
            rows.push(range.add(&message, &["skip-word"])?);
        }
    }
    assert_blames(&range.check()?, &rows);
    Ok(())
}

#[test]
fn every_commit_of_the_range_is_checked() -> Checked {
    let range = Range::new("commits-every")?;
    let planted = &range.planted;
    let bad = format!("planted {}", skip_words()[0]);
    let mut rows = vec![range.add(&bad, &["skip-word"])?];

    planted.git(&["checkout", "--quiet", "-b", "side"])?;
    rows.push(range.add("planted commit of a branch", &[])?);
    rows.push(range.add(&bad, &["skip-word"])?);
    planted.git(&["checkout", "--quiet", "dev"])?;
    rows.push(Row {
        commit: planted.merge("side", &bad)?,
        what: "a bad merge commit".to_string(),
        rules: vec!["skip-word"],
    });
    rows.push(range.add("planted last commit", &[])?);
    assert_blames(&range.check()?, &rows);
    Ok(())
}

/// One run shows every fault.
#[test]
fn all_faults_are_named_in_one_run() -> Checked {
    let range = Range::new("commits-all-faults")?;
    let credit = format!("{} planted", credit_starts()[0]);
    let both = format!("planted {}\n\n{credit}", skip_words()[0]);
    range.planted.write("makefile", "")?;
    let rows = [
        range.add_as(
            "dev@example.com",
            GOOD_ADDRESS,
            "planted",
            &["author-address"],
        )?,
        range.add("planted", &[])?,
        range.add(&credit, &["credit-line"])?,
        range.add(&both, &["credit-line", "skip-word"])?,
    ];
    let run = range.check()?;
    assert_eq!(blamed(&run.text, &rows), expected(&rows), "{}", run.text);
    let rules = [
        "author-address",
        "credit-line",
        "skip-word",
        "forbidden-file",
    ];
    assert_refused("four faults", &run, &rules);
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

/// A tag with a short number as its name wins over the commit, so git gets all 40 digits.
#[test]
fn start_of_the_script_has_40_digits() -> Checked {
    let range = Range::new("commits-own-start")?;
    range.planted.stand_in("git", GIT_STAND_IN)?;
    range.planted.run_script(SCRIPT, &[("GIT_FAILS", "0")])?;

    let calls = range.planted.calls()?.join("\n");
    assert!(calls.contains(START), "git does not get {START}: {calls}");
    let others = calls.replace(START, "");
    assert!(!others.contains(&START[..7]), "a shorter start: {calls}");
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

/// Every single call of git, one after the other.
#[test]
fn failing_git_is_red() -> Checked {
    let range = Range::new("commits-git-fails")?;
    let planted = &range.planted;
    planted.commit("A good commit")?;
    planted.stand_in("git", GIT_STAND_IN)?;
    let run = range.check_with(&[("GIT_FAILS", "0")])?;
    assert!(run.is_green(), "git works: {}", run.text);

    let calls = planted.calls()?;
    assert!(!calls.is_empty(), "{SCRIPT} does not call git");
    for (index, call) in calls.iter().enumerate() {
        let number = (index + 1).to_string();
        let run = range.check_with(&[("GIT_FAILS", &number)])?;
        assert!(
            run.is_red(),
            "call {number} failed and the check is green: {call}. {}",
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
    range.planted.commit("A good message")?;
    let run = range.check()?;
    assert_eq!(run.code, Some(0), "no forbidden file: {}", run.text);
    for folder in [
        "",
        "planted-folder/",
        "planted/ñandú/",
        "planted\n::error::folder/",
    ] {
        // The check asks git for the files it knows, so they need no commit.
        for name in FORBIDDEN_FILES {
            range.planted.write(&format!("{folder}{name}"), "")?;
        }
        range.planted.git(&["add", "--all"])?;
        let what = format!("the folder {folder:?}");
        assert_forbids(&what, &range.check()?, &FORBIDDEN_FILES);
        range.reset()?;
        range.planted.commit("A good message")?;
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
        planted.write(&format!("{folder}.cargo/planted.toml"), "")?;
        planted.commit("A good message")?;
        assert_forbids("a folder .cargo", &range.check()?, &[".cargo"]);

        range.reset()?;
        planted.write(&format!("{folder}settings/config.toml"), "")?;
        let link = planted.root().join(folder).join(".cargo");
        symlink("settings", link).map_err(|error| format!("cannot make a link: {error}"))?;
        planted.commit("A good message")?;
        assert_forbids("a link .cargo", &range.check()?, &[".cargo"]);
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

/// Names exactly these forbidden files.
#[track_caller]
fn assert_forbids(what: &str, run: &Run, names: &[&str]) {
    assert_refused(what, run, &["forbidden-file"]);
    let words = words_of(&run.text);
    let named: BTreeSet<&str> = FORBIDDEN_FILES
        .into_iter()
        .filter(|name| words.contains(name))
        .collect();
    let expected: BTreeSet<&str> = names.iter().copied().collect();
    assert_eq!(named, expected, "{what}: the files in: {}", run.text);
}

/// Each bad commit is blamed for its own rules, and no other commit for anything.
#[track_caller]
fn assert_blames(run: &Run, rows: &[Row]) {
    assert_eq!(blamed(&run.text, rows), expected(rows), "{}", run.text);
    let rules: Vec<&str> = rows.iter().flat_map(|row| row.rules.clone()).collect();
    assert_refused("the commits", run, &rules);
}

fn expected(rows: &[Row]) -> BTreeSet<String> {
    let rules = |row: &Row| -> Vec<String> {
        let rules = row.rules.iter();
        rules.map(|rule| format!("{rule}: {}", row.what)).collect()
    };
    rows.iter().flat_map(rules).collect()
}

/// What the output says of each commit. The commit stands in the line of its rule or in a line
/// above it, and it may be written with fewer digits, as git does it.
fn blamed(text: &str, rows: &[Row]) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut commits: Vec<&Row> = Vec::new();
    for line in text.lines() {
        let named = rows.iter().filter(|row| line.contains(&row.commit[..7]));
        let named: Vec<&Row> = named.collect();
        if !named.is_empty() {
            commits = named;
        }
        let words = words_of(line);
        for rule in RULES {
            if words.contains(rule) && rule != "forbidden-file" {
                found.extend(commits.iter().map(|row| format!("{rule}: {}", row.what)));
            }
        }
    }
    found
}

/// Every planted message, name and folder holds the word planted, every address holds an @.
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
