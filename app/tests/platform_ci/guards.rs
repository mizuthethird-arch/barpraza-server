//! `ci-guards.sh`: the summary lists each guard file that the pull request changes.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};

use crate::planted::{Checked, Planted, Run, assert_no_orders, long_text};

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

/// A run puts the real scripts into the repository. They are no part of a later commit.
fn empty_repository(name: &str) -> Checked<Planted> {
    let planted = Planted::with_git(name)?;
    planted.write(".git/info/exclude", "ci-*.sh\n")?;
    Ok(planted)
}

/// A repository with one commit that holds all these files.
fn repository(name: &str) -> Checked<Planted> {
    let planted = empty_repository(name)?;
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

// Links

fn link(planted: &Planted, path: &str, target: &str) -> Checked {
    let link = planted.root().join(path);
    let failed = |error: std::io::Error| format!("cannot make the link {path}: {error}");
    if let Some(folder) = link.parent() {
        fs::create_dir_all(folder).map_err(failed)?;
    }
    if link.is_symlink() || link.is_file() {
        fs::remove_file(&link).map_err(failed)?;
    } else if link.is_dir() {
        fs::remove_dir_all(&link).map_err(failed)?;
    }
    symlink(target, link).map_err(failed)
}

/// Lists exactly these names, each once.
#[track_caller]
fn assert_lists_only(what: &str, text: &str, names: &[&str]) {
    let mut found: Vec<&str> = text
        .lines()
        .filter_map(|line| line.strip_prefix("- `")?.strip_suffix('`'))
        .collect();
    found.sort_unstable();
    let mut expected = names.to_vec();
    expected.sort_unstable();
    assert_eq!(found, expected, "{what}: the names in:\n{text}");
}

/// The files below it are gone, and only those that are guard files are listed beside it.
#[test]
fn folder_that_becomes_a_link_is_listed() -> Checked {
    for (folder, target) in [
        (".github", "blueprint"),
        ("docker", "blueprint"),
        // The scripts run from there, so the folder has to exist.
        ("scripts", "blueprint"),
        ("scripts/make", "../blueprint"),
        // No guard file lies below it.
        ("crates/kernel/src", "../../app/src"),
    ] {
        let planted = repository("guards-folder-links")?;
        link(&planted, folder, target)?;
        planted.commit("Make a link of a folder")?;
        let below = format!("{folder}/");
        let mut expected = GUARD_FILES.to_vec();
        expected.retain(|file| file.starts_with(&below));
        expected.push(folder);
        assert_lists_only(folder, &run_green(&planted)?.summary, &expected);

        let printed = planted.run_script_with(SCRIPT, &[], false)?;
        assert_eq!(printed.code, Some(0), "{folder}: {}", printed.text);
        assert_lists_only(folder, &printed.text, &expected);
    }
    Ok(())
}

/// A link counts wherever it is, also when it leads nowhere.
#[test]
fn new_link_and_link_with_another_target_are_listed() -> Checked {
    let links = [
        "linked",
        "scripts/linked.sh",
        "app/src/linked.rs",
        "blueprint/a/b/linked",
        // A guard file and a link: listed once.
        "docker/linked",
        "crates/linked/Cargo.toml",
    ];
    let planted = repository("guards-links")?;
    for path in links {
        link(&planted, path, "nowhere")?;
    }
    planted.write("scripts/other.sh", "After\n")?;
    planted.commit("Add links")?;
    assert_lists_only("new links", &run_green(&planted)?.summary, &links);

    planted.write("scripts/other.sh", "Once more\n")?;
    planted.commit("Change no link")?;
    assert_lists_only("the same links", &run_green(&planted)?.summary, &[]);

    for path in links {
        link(&planted, path, "elsewhere")?;
    }
    planted.write("scripts/other.sh", "The last time\n")?;
    planted.commit("Change the targets")?;
    assert_lists_only("other targets", &run_green(&planted)?.summary, &links);
    Ok(())
}

#[test]
fn file_that_becomes_a_link_is_listed() -> Checked {
    let planted = repository("guards-file-links")?;
    link(&planted, "README.md", "Cargo.lock")?;
    planted.commit("Make a link of a file")?;
    let summary = run_green(&planted)?.summary;
    assert_lists_only("a file", &summary, &["README.md"]);

    // After this commit README.md is no link any more.
    fs::remove_file(planted.root().join("README.md")).map_err(|error| error.to_string())?;
    planted.write("README.md", "A file again\n")?;
    planted.commit("Make a file of a link")?;
    assert_lists_only("a file again", &run_green(&planted)?.summary, &[]);
    Ok(())
}

#[test]
fn moved_link_is_listed_by_its_new_path_and_removed_one_not() -> Checked {
    let planted = empty_repository("guards-moved-links")?;
    link(&planted, "old", "nowhere")?;
    link(&planted, "removed", "elsewhere")?;
    planted.commit("Add two links")?;
    planted.git(&["mv", "old", "moved"])?;
    planted.git(&["rm", "--quiet", "removed"])?;
    planted.commit("Move one link and remove the other")?;
    assert_lists_only("two links", &run_green(&planted)?.summary, &["moved"]);
    Ok(())
}

#[test]
fn odd_names_of_links_are_listed_and_are_no_orders() -> Checked {
    let planted = repository("guards-odd-links")?;
    // 120000 is the mode of a link, and here it is only a name.
    planted.write("blueprint/ 120000 A", "")?;
    planted.write("120000", "")?;
    link(&planted, "::error::linked", "nowhere")?;
    link(&planted, "blueprint/linked\n::error::name", "nowhere")?;
    link(&planted, "blueprint/linked-ñandú", "nowhere")?;
    link(&planted, "blueprint/linked-`|<b>", "nowhere")?;
    // Nothing else is in this name, and it is listed all the same.
    link(&planted, "`|<", "nowhere")?;
    planted.commit("Add links with odd names")?;
    let printed = planted.run_script_with(SCRIPT, &[], false)?;
    assert_no_orders("the output without a summary", &printed.text);
    for text in [run_green(&planted)?.summary, printed.text] {
        assert_lists_only(
            "odd names",
            &text,
            &[
                "::error::linked",
                "blueprint/linked ::error::name",
                "blueprint/linked-ñandú",
                "blueprint/linked-???b>",
                "???",
            ],
        );
    }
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

/// The same for links. No file lies in `.github`, so only the link itself can be listed.
#[test]
fn link_of_the_branch_is_listed_and_link_of_dev_not() -> Checked {
    let planted = empty_repository("guards-merge-links")?;
    planted.write("blueprint/notes.md", "")?;
    planted.commit("Start")?;
    planted.git(&["checkout", "--quiet", "-b", "pull-request"])?;
    link(&planted, ".github", "blueprint")?;
    planted.commit("Add a link on the branch")?;
    planted.git(&["checkout", "--quiet", "dev"])?;
    link(&planted, "devlink", "blueprint")?;
    planted.commit("Add a link on dev")?;
    planted.merge("pull-request", "Merge")?;
    let summary = run_green(&planted)?.summary;
    assert_lists_only("a pull request", &summary, &[".github"]);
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
            "?!--planted/build.rs",
            "docker/planted-???b>",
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

/// The words of a message are no parents, and a pipe that stops early is red for a long one.
#[test]
fn odd_and_long_messages_are_not_taken_for_a_parent() -> Checked {
    let long = format!("Start\n\n{}", long_text());
    for message in [
        "parent abc",
        "Start\n\nparent abc\n",
        "Start\n\nparent abc\n\nmore\n",
        "",
        long.as_str(),
        &format!("{long}parent abc\n"),
    ] {
        let planted = empty_repository("guards-messages")?;
        planted.write("Makefile", "Before\n")?;
        planted.commit(message)?;
        let what: String = message.chars().take(20).collect();
        let run = run_green(&planted)?;
        assert!(says_nothing_to_compare(&run), "first, {what:?}: {run:?}");

        planted.write("Makefile", "After\n")?;
        planted.commit(message)?;
        let run = run_green(&planted)?;
        assert!(!says_nothing_to_compare(&run), "second, {what:?}: {run:?}");
        assert_lists_only("the second commit", &run.summary, &["Makefile"]);
    }
    Ok(())
}

/// The newest commits of this repository, as `fetch-depth` gives them. Without `file://` git
/// ignores the depth.
fn shallow_clone(planted: &Planted, name: &str, depth: &str) -> Checked<Planted> {
    let clone = Planted::new(name)?;
    let address = format!("file://{}", planted.root().display());
    clone.git(&["clone", "--quiet", "--depth", depth, &address, "."])?;
    Ok(clone)
}

/// The commit has a parent, but the clone does not hold it.
#[test]
fn clone_without_the_parent_is_red() -> Checked {
    let planted = repository("guards-shallow")?;
    let clone = shallow_clone(&planted, "guards-shallow-first", "1")?;
    let run = run_green(&clone)?;
    assert!(says_nothing_to_compare(&run), "a first commit: {run:?}");

    planted.write("Makefile", "After\n")?;
    planted.commit("Change one guard file")?;
    let clone = shallow_clone(&planted, "guards-shallow-one", "1")?;
    let run = clone.assert_red("a clone without the parent", SCRIPT, &[])?;
    assert!(!says_nothing_to_compare(&run), "{run:?}");
    let clone = shallow_clone(&planted, "guards-shallow-two", "2")?;
    let run = run_green(&clone)?;
    assert_lists_only("a clone with the parent", &run.summary, &["Makefile"]);

    planted.git(&["checkout", "--quiet", "-b", "pull-request", "HEAD^1"])?;
    planted.write("README.md", "After\n")?;
    planted.commit("Change README.md")?;
    planted.git(&["checkout", "--quiet", "dev"])?;
    planted.merge("pull-request", "Merge")?;
    let clone = shallow_clone(&planted, "guards-shallow-merge", "1")?;
    let run = clone.assert_red("a merge without its parents", SCRIPT, &[])?;
    assert!(!says_nothing_to_compare(&run), "{run:?}");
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
