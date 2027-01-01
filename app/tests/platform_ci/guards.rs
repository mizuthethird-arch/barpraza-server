//! `ci-guards.sh`: the summary lists each guard file that the pull request changes.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};

use crate::planted::{Checked, Planted, Run, assert_no_orders};

const SCRIPT: &str = "ci-guards.sh";

const GUARD_FILES: [&str; 19] = [
    ".github/workflows/ci.yml",
    ".github/CODEOWNERS",
    "Makefile",
    "scripts/make/ci/planted.sh",
    "scripts/make/testdb/test-db.sh",
    "docker/workspace.Dockerfile",
    "compose.yaml",
    "compose.test.yaml",
    "compose.added.yaml",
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

const OTHER_FILES: [&str; 11] = [
    "README.md",
    "Cargo.lock",
    "app/src/main.rs",
    "app/tests/smoke.rs",
    "blueprint/docker/notes.md",
    "blueprint/scripts/make/notes.md",
    "crates/kernel/src/rebuild.rs",
    "modules/venue/Cargo.toml.md",
    "dockerfiles.md",
    "blueprint/compose.yaml",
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

/// Runs the script on GitHub, which is green whatever it finds.
#[track_caller]
fn run_green(planted: &Planted) -> Checked<Run> {
    // The range of the commits is another one, so it changes nothing here.
    let range = [("CI_START", "HEAD^2"), ("CI_END", "HEAD^1")];
    let run = planted.run_script(SCRIPT, &range)?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    assert_no_orders("the output", &run.text);
    Ok(run)
}

#[track_caller]
fn assert_lists(what: &str, text: &str, files: &[&str]) {
    let mut problems = Vec::new();
    for file in GUARD_FILES.iter().chain(&OTHER_FILES) {
        let expected = usize::from(files.contains(file));
        let name = format!("`{file}`");
        let found = text.lines().filter(|line| line.contains(&name)).count();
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
    let run = run_green(&planted)?;
    assert_lists("the summary", &run.summary, &GUARD_FILES);

    let run = planted.run_script_with(SCRIPT, &[], false)?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    assert_lists("the output without a summary", &run.text, &GUARD_FILES);
    Ok(())
}

#[test]
fn only_changed_guard_files_are_listed() -> Checked {
    let planted = repository("guards-some")?;
    planted.write("app/src/main.rs", "After\n")?;
    planted.commit("Change no guard file")?;
    let run = run_green(&planted)?;
    assert_lists("no guard file", &run.summary, &[]);
    assert!(!says_nothing_to_compare(&run), "{}", run.summary);

    // The commits before the last one are not looked at.
    planted.write("Makefile", "After\n")?;
    planted.commit("Change one guard file")?;
    // An open change of the checkout is not part of the pull request.
    planted.write("Cargo.toml", "Open\n")?;
    let run = run_green(&planted)?;
    assert_lists("one guard file", &run.summary, &["Makefile"]);
    Ok(())
}

#[test]
fn removed_and_renamed_guard_files_are_listed() -> Checked {
    let planted = repository("guards-renamed")?;
    planted.git(&["rm", "--quiet", ".gitleaks.toml"])?;
    planted.git(&["mv", "scripts/make/testdb/test-db.sh", "scripts/moved.sh"])?;
    planted.commit("Move files")?;
    let gone = [".gitleaks.toml", "scripts/make/testdb/test-db.sh"];
    assert_lists("removed", &run_green(&planted)?.summary, &gone);
    Ok(())
}

/// The text of the file stays as it is.
#[test]
fn guard_file_with_another_type_or_mode_is_listed() -> Checked {
    let planted = repository("guards-types")?;
    let failed = |error: std::io::Error| error.to_string();
    let makefile = planted.root().join("Makefile");
    fs::remove_file(&makefile).map_err(failed)?;
    symlink("README.md", &makefile).map_err(failed)?;
    let script = planted.root().join("scripts/make/ci/planted.sh");
    fs::set_permissions(script, fs::Permissions::from_mode(0o755)).map_err(failed)?;
    planted.commit("Change a type and a mode")?;
    let changed = ["Makefile", "scripts/make/ci/planted.sh"];
    assert_lists("a link and a mode", &run_green(&planted)?.summary, &changed);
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
    let run = run_green(&planted)?;
    assert_lists("a pull request", &run.summary, &["Cargo.toml"]);
    Ok(())
}

/// A name can be an order to GitHub, or hide the lines behind it in the summary.
#[test]
fn file_names_are_no_orders() -> Checked {
    let planted = repository("guards-orders")?;
    planted.write("::error::planted/Cargo.toml", "")?;
    planted.write("docker/planted\n::error::name", "")?;
    planted.write("docker/planted-ñandú", "")?;
    planted.write("<!--planted/build.rs", "")?;
    planted.write("docker/planted-`|<b>", "")?;
    planted.commit("Add files with odd names")?;

    let printed = planted.run_script_with(SCRIPT, &[], false)?;
    assert_eq!(printed.code, Some(0), "{}", printed.text);
    assert_no_orders("the output without a summary", &printed.text);
    for text in [run_green(&planted)?.summary, printed.text] {
        let lines = text.lines().filter(|line| line.contains("planted")).count();
        assert_eq!(lines, 5, "one line for each file: {text}");
        for name in [
            "!--planted/build.rs",
            "docker/planted-b>",
            "docker/planted-ñandú",
        ] {
            let name = format!("`{name}`");
            assert!(text.contains(&name), "{name} is missing: {text}");
        }
    }
    Ok(())
}

/// An empty list would look as if no guard file had changed.
#[test]
fn first_commit_has_nothing_to_compare() -> Checked {
    let planted = repository("guards-first-commit")?;
    let printed = planted.run_script_with(SCRIPT, &[], false)?;
    assert_eq!(printed.code, Some(0), "{}", printed.text);
    for run in [run_green(&planted)?, printed] {
        assert!(
            says_nothing_to_compare(&run),
            "`nothing to compare` is missing: {run:?}"
        );
    }
    Ok(())
}

fn says_nothing_to_compare(run: &Run) -> bool {
    let sentence = "nothing to compare";
    run.text.contains(sentence) || run.summary.contains(sentence)
}

/// Neither an empty list nor `nothing to compare` may stand for a git that failed.
#[test]
fn failing_git_is_red() -> Checked {
    let planted = repository("guards-git-fails")?;
    planted.write("Makefile", "After\n")?;
    planted.commit("Change one guard file")?;
    planted.assert_red_without("git", SCRIPT)?;
    planted.assert_each_call_of_git_counts(SCRIPT, "")?;
    Planted::new("guards-no-repository")?.assert_red("a folder without git", SCRIPT, &[])?;
    Ok(())
}
