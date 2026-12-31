//! `ci-guards.sh`: the summary lists each guard file that the pull request changes.

use crate::planted::{Checked, Planted, Run, assert_no_orders};

const SCRIPT: &str = "ci-guards.sh";

const GUARD_FILES: [&str; 18] = [
    ".github/workflows/ci.yml",
    ".github/CODEOWNERS",
    "Makefile",
    "scripts/make/ci/planted.sh",
    "scripts/make/testdb/test-db.sh",
    "docker/workspace.Dockerfile",
    "compose.yaml",
    "compose.test.yaml",
    "rust-toolchain.toml",
    ".gitleaks.toml",
    ".gitleaksignore",
    "app/tests/platform_ci/main.rs",
    "app/tests/platform_ci/commits.rs",
    "Cargo.toml",
    "app/Cargo.toml",
    "modules/venue/Cargo.toml",
    "build.rs",
    "crates/kernel/build.rs",
];

const OTHER_FILES: [&str; 10] = [
    "README.md",
    "Cargo.lock",
    "app/src/main.rs",
    "app/tests/smoke.rs",
    "blueprint/docker/notes.md",
    "blueprint/scripts/make/notes.md",
    "crates/kernel/src/rebuild.rs",
    "modules/venue/Cargo.toml.md",
    "dockerfiles.md",
    "scripts/other.sh",
];

/// A repository with one commit that holds all these files.
fn repository(name: &str) -> Checked<Planted> {
    let planted = Planted::with_git(name)?;
    write_all(&planted, "Before\n")?;
    planted.commit("Start")?;
    Ok(planted)
}

fn write_all(planted: &Planted, text: &str) -> Checked {
    for file in GUARD_FILES.iter().chain(&OTHER_FILES) {
        // Each file has a text of its own, so git finds no renamed ones by chance.
        planted.write(file, format!("{file}\n{text}"))?;
    }
    Ok(())
}

/// The number of lines that name exactly this file.
fn lines_with(text: &str, file: &str) -> usize {
    let ends = [' ', '\t', '`', '"', '\'', '|', ',', ':', '(', ')', '*'];
    text.lines()
        .filter(|line| line.split(ends).any(|word| word == file))
        .count()
}

#[track_caller]
fn assert_lists(what: &str, text: &str, files: &[&str]) {
    let mut problems = Vec::new();
    for file in GUARD_FILES.iter().chain(&OTHER_FILES) {
        let expected = usize::from(files.contains(file));
        let found = lines_with(text, file);
        if found != expected {
            problems.push(format!("{file} stands in {found} lines, not {expected}"));
        }
    }
    assert!(
        problems.is_empty(),
        "{what}:\n{}\nin:\n{text}",
        problems.join("\n")
    );
}

#[test]
fn changed_guard_files_are_listed() -> Checked {
    let planted = repository("guards-listed")?;
    write_all(&planted, "After\n")?;
    planted.commit("Change every file")?;

    let (run, summary) = planted.run_with_summary(SCRIPT, &[])?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    assert_lists("the summary", &summary, &GUARD_FILES);

    let run = planted.run_script(SCRIPT, &[])?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    assert_lists("the output without a summary", &run.text, &GUARD_FILES);
    Ok(())
}

#[test]
fn only_changed_guard_files_are_listed() -> Checked {
    let planted = repository("guards-some")?;
    planted.write("app/src/main.rs", "After\n")?;
    planted.commit("Change no guard file")?;
    let (run, summary) = planted.run_with_summary(SCRIPT, &[])?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    assert_lists("no guard file", &summary, &[]);
    assert!(!says_nothing_to_compare(&run, &summary), "{summary}");

    // The commits before the last one are not looked at, whatever the range of the commits is.
    planted.write("Makefile", "After\n")?;
    planted.commit("Change one guard file")?;
    // An open change of the checkout is not part of the pull request.
    planted.write("Cargo.toml", "Open\n")?;
    let range = [("CI_START", "HEAD^2"), ("CI_END", "HEAD^1")];
    let (run, summary) = planted.run_with_summary(SCRIPT, &range)?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    assert_lists("one guard file", &summary, &["Makefile"]);
    Ok(())
}

#[test]
fn removed_and_renamed_guard_files_are_listed() -> Checked {
    let planted = repository("guards-renamed")?;
    planted.git(&["rm", "--quiet", ".gitleaks.toml"])?;
    planted.git(&["mv", "scripts/make/testdb/test-db.sh", "scripts/moved.sh"])?;
    planted.commit("Move files")?;
    let (run, summary) = planted.run_with_summary(SCRIPT, &[])?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    let gone = [".gitleaks.toml", "scripts/make/testdb/test-db.sh"];
    assert_lists("removed and renamed", &summary, &gone);
    Ok(())
}

/// GitHub makes a merge for a pull request: its first parent is dev, its second the branch.
#[test]
fn changes_of_dev_are_not_listed() -> Checked {
    let planted = repository("guards-merge")?;
    planted.git(&["checkout", "--quiet", "-b", "pull-request"])?;
    planted.write("Cargo.toml", "After\n")?;
    planted.commit("Change Cargo.toml")?;
    planted.write("README.md", "After\n")?;
    planted.commit("Change README.md")?;
    planted.git(&["checkout", "--quiet", "dev"])?;
    planted.write("Makefile", "After\n")?;
    planted.commit("Change the Makefile on dev")?;
    planted.merge("pull-request", "Merge")?;

    let (run, summary) = planted.run_with_summary(SCRIPT, &[])?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    assert_lists("a pull request", &summary, &["Cargo.toml"]);
    Ok(())
}

#[test]
fn file_names_are_no_orders() -> Checked {
    let planted = repository("guards-orders")?;
    planted.write("::error::planted/Cargo.toml", "")?;
    planted.write("docker/planted\n::error::name", "")?;
    planted.write("docker/planted-ñandú", "")?;
    planted.commit("Add files with odd names")?;

    let (run, summary) = planted.run_with_summary(SCRIPT, &[])?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    assert_no_orders("the output", &run.text);
    let printed = planted.run_script(SCRIPT, &[])?;
    assert_eq!(printed.code, Some(0), "{}", printed.text);
    assert_no_orders("the output without a summary", &printed.text);

    for text in [summary, printed.text] {
        let lines = text.lines().filter(|line| line.contains("planted")).count();
        assert_eq!(lines, 3, "one line for each file: {text}");
    }
    Ok(())
}

/// The list is a help for the reviewer, so it is never red. An empty list would look as if no
/// guard file had changed.
#[test]
fn first_commit_has_nothing_to_compare() -> Checked {
    let planted = repository("guards-first-commit")?;
    let (run, summary) = planted.run_with_summary(SCRIPT, &[])?;
    let printed = planted.run_script(SCRIPT, &[])?;
    for (run, summary) in [(run, summary), (printed, String::new())] {
        assert_eq!(run.code, Some(0), "{}", run.text);
        assert!(
            says_nothing_to_compare(&run, &summary),
            "`nothing to compare` is missing: {}{summary}",
            run.text
        );
    }
    Ok(())
}

fn says_nothing_to_compare(run: &Run, summary: &str) -> bool {
    let sentence = "nothing to compare";
    run.text.contains(sentence) || summary.contains(sentence)
}
