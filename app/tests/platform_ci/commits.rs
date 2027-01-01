//! `ci-commits.sh`: the addresses, the messages and the files that must not exist.
//! The lines that the check looks for stand here in parts and are joined when a test runs.

use std::os::unix::fs::symlink;

use crate::planted::{Checked, GOOD_ADDRESS, Planted, Run, assert_no_orders, long_text};

const SCRIPT: &str = "ci-commits.sh";

/// The first commit of dev that is not checked any more.
const START: &str = "2816bffbd4e647dd03814b34fe8185fb633f15a5";

const RULES: [&str; 8] = [
    "author-address",
    "committer-address",
    "credit-line",
    "skip-word",
    "octopus-merge",
    "empty-range",
    "start-missing",
    "forbidden-file",
];

const START_MISSING: &str = "start-missing: merge the newest dev first";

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

const GIT_WRITES_ITS_CALL: &str = r#"#!/bin/sh
PATH=${PATH#*:}
echo "git $*" >> "$CALLS_FILE"
exec git "$@"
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

    /// Adds a commit and gives the line of each rule that it breaks.
    fn add(&self, message: impl AsRef<[u8]>, rules: &[&str]) -> Checked<Vec<String>> {
        self.add_as(GOOD_ADDRESS, GOOD_ADDRESS, message, rules)
    }

    fn add_as(
        &self,
        author: &str,
        committer: &str,
        message: impl AsRef<[u8]>,
        rules: &[&str],
    ) -> Checked<Vec<String>> {
        let commit = self.planted.commit_as(author, committer, message)?;
        Ok(rules
            .iter()
            .map(|rule| format!("{rule}: {commit}"))
            .collect())
    }
}

#[test]
fn good_commits_are_accepted() -> Checked {
    let range = Range::new("commits-good")?;
    let credit = &credit_starts()[0];
    range.add("A planted commit", &[])?;
    range.add("", &[])?;
    range.add_as(GOOD_ADDRESS, GITHUB_ADDRESS, "A planted merge", &[])?;
    // Words that only look like a credit line or a skip word.
    range.add(format!("planted\n\nThe word {credit} is not first."), &[])?;
    range.add("planted\n\nGenerated files stay out.", &[])?;
    range.add("planted words that explain how to skip ci", &[])?;
    // Words that only look like the parents of a merge.
    range.add("planted\n\nparent a\nparent b\nparent c", &[])?;

    // Without a value the range ends at HEAD.
    for end in [vec![], vec![("CI_END", "")]] {
        let run = range.check_with(&end)?;
        assert_eq!(run.code, Some(0), "{end:?}: {}", run.text);
        assert_says_nothing_of_others("good commits", &run);
    }
    Ok(())
}

#[test]
fn wrong_addresses_are_refused() -> Checked {
    let range = Range::new("commits-addresses")?;
    let mut faults = range.add("planted", &[])?;
    let in_capitals = GOOD_ADDRESS.to_uppercase();
    for author in [
        "",
        "dev@example.com",
        // Only a committer may be GitHub itself.
        GITHUB_ADDRESS,
        "dev@users.noreply.github.com.example.com",
        "dev@users-noreply-github-com",
        "dev@other-users.noreply.github.com",
        &in_capitals,
    ] {
        faults.extend(range.add_as(author, GOOD_ADDRESS, "planted", &["author-address"])?);
    }
    for committer in [
        "",
        "dev@example.com",
        "other-noreply@github.com",
        "noreply@github.com.example.com",
        "noreply@github-com",
        "dev@other-users.noreply.github.com",
        "dev@users.noreply.github.com.example.com",
        &in_capitals,
    ] {
        faults.extend(range.add_as(GOOD_ADDRESS, committer, "planted", &["committer-address"])?);
    }
    assert_refused("addresses", &range.check()?, &faults);
    Ok(())
}

/// git can show another address than the one in the commit.
#[test]
fn mailmap_does_not_hide_an_address() -> Checked {
    let range = Range::new("commits-mailmap")?;
    let mailmap = format!("Dev <{GOOD_ADDRESS}> <dev@example.com>\n");
    range.planted.write(".mailmap", mailmap)?;
    let both = ["author-address", "committer-address"];
    let wrong = "dev@example.com";
    let faults = range.add_as(wrong, wrong, "planted message", &both)?;
    assert_refused(".mailmap", &range.check()?, &faults);
    Ok(())
}

#[test]
fn credit_lines_are_refused() -> Checked {
    let range = Range::new("commits-credits")?;
    let mut faults = range.add("planted", &[])?;
    for start in credit_starts() {
        for start in [start.clone(), start.to_lowercase(), start.to_uppercase()] {
            for message in [
                format!("{start} planted"),
                format!("planted\n\nText.\n{start} planted\nMore text."),
                format!("planted\n\n \t {start} planted"),
            ] {
                faults.extend(range.add(message, &["credit-line"])?);
            }
        }
    }
    let credit = &credit_starts()[0];
    for message in [
        format!("planted\r\n\r\n{credit} planted\r\n").as_bytes(),
        format!("::error::planted\n\n{credit} planted").as_bytes(),
        format!("planted\n\n{credit} planted\n{}", long_text()).as_bytes(),
    ] {
        faults.extend(range.add(message, &["credit-line"])?);
    }
    // \xf1 is no letter in UTF-8. git repairs such a byte, but not in an encoding it does not know.
    range
        .planted
        .git(&["config", "i18n.commitEncoding", "unknown"])?;
    let broken = [b"planted \xf1\n\n", credit.as_bytes(), b" planted \xf1\n"].concat();
    faults.extend(range.add(broken, &["credit-line"])?);
    assert_refused("credit lines", &range.check()?, &faults);
    Ok(())
}

/// Signs that make a list, a quote or bold text do not hide a credit line.
#[test]
fn credit_lines_behind_signs_are_refused() -> Checked {
    let range = Range::new("commits-credits-signs")?;
    let mut faults = Vec::new();
    for credit in credit_starts() {
        for signs in [
            "-", "*", ">", "_", "- ", "* ", "> ", "**", "__", "***", "-\t", "  - ", "\t* ", "> > ",
            ">> ", "- **", "> - _", "* * ", "_ -*> ",
        ] {
            let line = format!("{signs}{credit} planted");
            faults.extend(range.add(&line, &["credit-line"])?);
            // The text around it matters in the same way for each credit line.
            if credit == credit_starts()[0] {
                let message = format!("planted\n\nText.\n{line}\nMore text.");
                faults.extend(range.add(message, &["credit-line"])?);
            }
        }
        let message = format!("planted\n\n- {}", credit.to_lowercase());
        faults.extend(range.add(message, &["credit-line"])?);
    }
    let message = format!("Merge\n\n- {} planted", credit_starts()[0]);
    let merge = merge_branches(&range.planted, 1, &message)?;
    faults.push(format!("credit-line: {merge}"));
    assert_refused("signs before a credit line", &range.check()?, &faults);
    Ok(())
}

#[test]
fn credit_lines_with_signs_before_the_colon_are_refused() -> Checked {
    let range = Range::new("commits-credits-colon")?;
    let mut faults = Vec::new();
    for credit in credit_starts() {
        let Some(words) = credit.strip_suffix(':') else {
            continue;
        };
        for line in [
            format!("**{words}**: planted"),
            format!("**{words}:** planted"),
            format!("__{words}__: planted"),
            format!("_{words}_: planted"),
            format!("- **{words}** : planted"),
            format!("> *{words}*\t: planted"),
            format!("{words} : planted"),
            format!("{words}-: planted"),
            format!("{words}>: planted"),
            format!("**{}**: planted", words.to_uppercase()),
        ] {
            faults.extend(range.add(format!("planted\n\n{line}"), &["credit-line"])?);
        }
    }
    assert_eq!(faults.len(), 20, "two credit lines have a colon");
    assert_refused("signs before the colon", &range.check()?, &faults);
    Ok(())
}

#[test]
fn harmless_lines_with_signs_are_accepted() -> Checked {
    let range = Range::new("commits-harmless-signs")?;
    for credit in credit_starts() {
        range.add(format!("planted\n\n- The word {credit} is not first."), &[])?;
        range.add(format!("planted\n\n**Text** {credit} planted"), &[])?;
        // Without its colon it is only a word.
        if let Some(words) = credit.strip_suffix(':') {
            range.add(format!("planted\n\n- {words} is a planted word"), &[])?;
            range.add(format!("planted\n\n**{words}** planted: text"), &[])?;
        }
    }
    for text in [
        "- Generated files stay out.",
        "* **Generated** tables by hand",
        "> A planted quote: text",
        "- planted\n- - planted\n***\n---\n___",
        "__planted__: text",
    ] {
        range.add(format!("planted\n\n{text}"), &[])?;
    }
    let run = range.check()?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    Ok(())
}

#[test]
fn skip_words_are_refused() -> Checked {
    let range = Range::new("commits-skip-words")?;
    let mut faults = range.add("planted", &[])?;
    for word in skip_words() {
        for message in [
            format!("planted {word}"),
            format!("planted\n\nText.\n\n{word} true"),
            format!("planted {}", word.to_uppercase()),
            format!("planted {word}\n\n{}", long_text()),
        ] {
            faults.extend(range.add(message, &["skip-word"])?);
        }
    }
    assert_refused("skip words", &range.check()?, &faults);
    Ok(())
}

#[test]
fn every_commit_of_the_range_is_checked() -> Checked {
    let range = Range::new("commits-every")?;
    let planted = &range.planted;
    let bad = format!("planted {}", skip_words()[0]);
    let mut faults = range.add(&bad, &["skip-word"])?;

    planted.git(&["checkout", "--quiet", "-b", "side"])?;
    range.add("planted commit of a branch", &[])?;
    faults.extend(range.add(&bad, &["skip-word"])?);
    planted.git(&["checkout", "--quiet", "dev"])?;
    faults.push(format!("skip-word: {}", planted.merge("side", &bad)?));
    // The start stands still, so the range grows with each task.
    for _ in 0..150 {
        planted.git(&["commit", "--quiet", "--allow-empty", "--message", "planted"])?;
    }
    assert_refused("each commit", &range.check()?, &faults);
    Ok(())
}

/// Merges this number of new branches into dev and gives the merge. Its parents are dev and
/// the branches.
fn merge_branches(planted: &Planted, count: usize, message: &str) -> Checked<String> {
    let dev = planted.head()?;
    let names: Vec<String> = (1..=count).map(|number| format!("side-{number}")).collect();
    for name in &names {
        planted.git(&["checkout", "--quiet", "-B", name, &dev])?;
        planted.write(&format!("{name}-{dev}.txt"), "")?;
        planted.commit("A good commit")?;
    }
    planted.git(&["checkout", "--quiet", "dev"])?;
    let mut merge = vec!["merge", "--quiet", "--no-ff", "--message", message];
    merge.extend(names.iter().map(String::as_str));
    planted.git(&merge)?;

    let parents = planted.git(&["log", "-1", "--format=%P"])?;
    let parents = parents.split_whitespace().count();
    assert_eq!(parents, count + 1, "the parents of the planted merge");
    planted.head()
}

/// The leak scan sees nothing that a merge with more than two parents adds.
#[test]
fn merges_with_more_than_two_parents_are_refused() -> Checked {
    let range = Range::new("commits-octopus")?;
    let planted = &range.planted;
    merge_branches(planted, 1, "Merge")?;
    let run = range.check()?;
    assert_eq!(run.code, Some(0), "two parents: {}", run.text);

    let three = format!("octopus-merge: {}", merge_branches(planted, 2, "Merge")?);
    let run = range.check()?;
    assert_refused("three parents", &run, std::slice::from_ref(&three));

    // The first one is not the newest commit any more, and the other faults are named too.
    let message = format!("planted {}", skip_words()[0]);
    let commit = merge_branches(planted, 3, &message)?;
    let faults = [
        three,
        format!("octopus-merge: {commit}"),
        format!("skip-word: {commit}"),
    ];
    planted.commit("A good commit")?;
    assert_refused("three and four parents", &range.check()?, &faults);
    Ok(())
}

/// On a pull request the merge can stand on the branch.
#[test]
fn octopus_merge_of_a_branch_is_refused() -> Checked {
    let range = Range::new("commits-octopus-branch")?;
    let planted = &range.planted;
    let commit = merge_branches(planted, 2, "Merge")?;
    planted.git(&["branch", "pull-request"])?;
    planted.git(&["reset", "--quiet", "--hard", &range.start])?;
    planted.merge("pull-request", "Merge")?;
    let fault = [format!("octopus-merge: {commit}")];
    let run = range.check_with(&[("CI_END", "HEAD^2")])?;
    assert_refused("up to HEAD^2", &run, &fault);
    assert_refused("up to HEAD", &range.check()?, &fault);
    Ok(())
}

#[test]
fn octopus_merge_outside_the_range_is_not_checked() -> Checked {
    let planted = Planted::with_git("commits-octopus-outside")?;
    planted.commit("The first commit")?;
    merge_branches(&planted, 2, "Merge")?;
    let start = merge_branches(&planted, 3, "Merge")?;
    planted.commit("A good commit")?;
    let run = planted.run_script(SCRIPT, &[("CI_START", &start)])?;
    assert_eq!(run.code, Some(0), "up to the start: {}", run.text);

    merge_branches(&planted, 2, "Merge")?;
    let range = [("CI_START", start.as_str()), ("CI_END", "HEAD^1")];
    let run = planted.run_script(SCRIPT, &range)?;
    assert_eq!(run.code, Some(0), "behind the end: {}", run.text);
    Ok(())
}

/// One run shows every fault.
#[test]
fn all_faults_are_named_in_one_run() -> Checked {
    let range = Range::new("commits-all-faults")?;
    let credit = format!("{} planted", credit_starts()[0]);
    let both = format!("planted {}\n\n{credit}", skip_words()[0]);
    let wrong = "dev@example.com";
    range.planted.write("makefile", "")?;
    let mut faults = vec!["forbidden-file: makefile".to_string()];
    faults.extend(range.add_as(wrong, GOOD_ADDRESS, "planted", &["author-address"])?);
    range.add("planted", &[])?;
    faults.extend(range.add(&credit, &["credit-line"])?);
    faults.extend(range.add(&both, &["credit-line", "skip-word"])?);
    assert_refused("all faults", &range.check()?, &faults);
    Ok(())
}

#[test]
fn commits_up_to_the_start_are_not_checked() -> Checked {
    let planted = Planted::with_git("commits-before-start")?;
    planted.commit_as("dev@example.com", "dev@example.com", "planted message")?;
    let start = planted.commit(format!("planted {}", skip_words()[0]))?;
    planted.commit("A good commit")?;
    let run = planted.run_script(SCRIPT, &[("CI_START", &start)])?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    Ok(())
}

#[test]
fn empty_range_is_refused() -> Checked {
    let range = Range::new("commits-empty")?;
    let run = range.check()?;
    assert_refused(
        "no commit after the start",
        &run,
        &["empty-range".to_string()],
    );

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
        assert_refused(what, &run, &[START_MISSING.to_string()]);
    }
    Ok(())
}

/// A tag with a short number as its name wins over the commit, so git gets all 40 digits.
/// The first run ends early, because the planted repository does not have the real start. The
/// second one gets to its last call.
#[test]
fn start_of_the_script_has_40_digits() -> Checked {
    let range = Range::new("commits-own-start")?;
    range.planted.commit("A good commit")?;
    range.planted.stand_in("git", GIT_WRITES_ITS_CALL)?;
    let first = range.start.clone();
    for (start, variables) in [
        (START, vec![]),
        (&first, vec![("CI_START", first.as_str())]),
    ] {
        range.planted.forget_calls()?;
        let run = range.planted.run_script(SCRIPT, &variables)?;
        assert_eq!(run.is_green(), start == first, "{}", run.text);
        let calls = range.planted.calls()?.join("\n");
        assert!(calls.contains(start), "git does not get {start}: {calls}");
        let others = calls.replace(start, "");
        assert!(!others.contains(&start[..7]), "a shorter start: {calls}");
    }
    Ok(())
}

/// On a pull request HEAD is a merge that GitHub makes, with the real address of a person.
#[test]
fn range_ends_at_ci_end() -> Checked {
    let range = Range::new("commits-end")?;
    let planted = &range.planted;
    // Gives the commit of the branch.
    let merge = |message: &str| -> Checked<String> {
        planted.git(&["checkout", "--quiet", "-B", "pull-request"])?;
        let commit = planted.commit(message)?;
        planted.git(&["checkout", "--quiet", "dev"])?;
        let merge = ["merge", "--quiet", "--no-ff", "-m", "Merge", "pull-request"];
        planted.git_as("dev@example.com", GITHUB_ADDRESS, &merge)?;
        Ok(commit)
    };
    let end = [("CI_END", "HEAD^2")];

    merge("A good commit")?;
    let run = range.check_with(&end)?;
    assert_eq!(run.code, Some(0), "up to HEAD^2: {}", run.text);
    let run = range.check()?;
    let fault = format!("author-address: {}", planted.head()?);
    assert_refused("up to HEAD", &run, &[fault]);

    range.reset()?;
    let fault = format!(
        "skip-word: {}",
        merge(&format!("planted {}", skip_words()[0]))?
    );
    let run = range.check_with(&end)?;
    assert_refused("a bad commit up to HEAD^2", &run, &[fault]);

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
    assert_refused(
        "a branch from before the start",
        &run,
        &[START_MISSING.to_string()],
    );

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
    range.planted.assert_red_without("git", SCRIPT)?;
    range
        .planted
        .assert_each_call_of_git_counts(SCRIPT, &range.start)?;
    Planted::new("commits-no-repository")?.assert_red("a folder without git", SCRIPT, &[])?;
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

/// The names stand in the middle of a list that is longer than a pipe holds.
#[test]
fn forbidden_file_in_a_long_list_is_refused() -> Checked {
    let range = Range::new("commits-long-list")?;
    range.planted.write("m/makefile", "")?;
    for folder in ["a", "z"] {
        for number in 0..1500 {
            let name = format!("{folder}/{number}-{}", "planted-name-".repeat(15));
            range.planted.write(&name, "")?;
        }
    }
    range.planted.commit("A good message")?;
    assert_forbids("a long list", &range.check()?, &["makefile"]);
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
        for name in [".cargo", "clippy.toml"] {
            let link = planted.root().join(folder).join(name);
            symlink("settings", link).map_err(|error| format!("cannot make a link: {error}"))?;
        }
        planted.commit("A good message")?;
        assert_forbids("two links", &range.check()?, &[".cargo", "clippy.toml"]);

        // A submodule, for which git lists the folder and no file.
        range.reset()?;
        let module = format!("160000,{},{folder}.cargo", range.start);
        planted.git(&["update-index", "--add", "--cacheinfo", &module])?;
        planted.git(&["commit", "--quiet", "--message", "A good message"])?;
        assert_forbids("a submodule .cargo", &range.check()?, &[".cargo"]);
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
        // One name with a line end in it.
        "docs/planted\nmakefile",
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

/// Without the `|`, which keeps them out of the history of this repository.
fn joined<const N: usize>(texts: [&str; N]) -> [String; N] {
    texts.map(|text| text.replace('|', ""))
}

fn credit_starts() -> [String; 5] {
    let robot = "\u{1f916}";
    joined([
        "Co-auth|ored-by:",
        "Generat|ed with",
        "Generat|ed by",
        "Claude-|Session:",
        robot,
    ])
}

fn skip_words() -> [String; 6] {
    joined([
        "[skip| ci]",
        "[ci| skip]",
        "[no| ci]",
        "[skip| actions]",
        "[actions| skip]",
        "skip-|checks:",
    ])
}

// Checks

/// The check ends with 1 and prints exactly these lines of its rules, in any order.
#[track_caller]
fn assert_refused(what: &str, run: &Run, faults: &[String]) {
    let is_fault = |line: &&str| RULES.contains(&line.split(':').next().unwrap_or_default());
    let mut found: Vec<&str> = run.text.lines().filter(is_fault).collect();
    let mut expected: Vec<&str> = faults.iter().map(String::as_str).collect();
    found.sort();
    expected.sort();
    assert_eq!(found, expected, "{what}: the faults in: {}", run.text);
    assert_eq!(run.code, Some(1), "{what}: the exit code. {}", run.text);
    assert_says_nothing_of_others(what, run);
}

/// Names exactly these forbidden files.
#[track_caller]
fn assert_forbids(what: &str, run: &Run, names: &[&str]) {
    let line = |name: &&str| format!("forbidden-file: {name}");
    let faults: Vec<String> = names.iter().map(line).collect();
    assert_refused(what, run, &faults);
}

/// Every planted message, name and folder holds the word planted, every address holds an @.
#[track_caller]
fn assert_says_nothing_of_others(what: &str, run: &Run) {
    for secret in ["planted", "@"] {
        let line = run.text.lines().find(|line| line.contains(secret));
        assert_eq!(line, None, "{what}: a text or an address of others");
    }
    assert_no_orders(what, &run.text);
}
