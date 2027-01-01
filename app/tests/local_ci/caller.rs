//! What comes from the caller, and what the run leaves behind there.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::planted::{Checked, Planted, SCRIPT, STEPS, assert_no_problems, repo_file};

/// The last rule of the Makefile starts the file itself.
#[test]
fn the_script_may_be_executed() -> Checked {
    let file = fs::metadata(repo_file(SCRIPT)).map_err(|error| format!("{SCRIPT}: {error}"))?;
    let mode = file.permissions().mode();
    assert_eq!(mode & 0o111, 0o111, "{SCRIPT} is not executable");
    Ok(())
}

// Refused before anything is built

#[test]
fn work_that_is_not_committed_is_refused() -> Checked {
    let mut problems = Vec::new();
    for (what, file, commands) in [
        ("changed", "shared.txt", &[][..]),
        ("staged", "shared.txt", &[&["add", "shared.txt"][..]]),
        // The file in the folder is the committed one again.
        (
            "only-staged",
            "shared.txt",
            &[
                &["add", "shared.txt"],
                &["restore", "--source=HEAD", "--worktree", "shared.txt"],
            ],
        ),
        // An ignored file is no reason, the missing one is.
        (
            "deleted",
            "ignored.txt",
            &[&["rm", "--quiet", "shared.txt"]],
        ),
        ("untracked", "new folder/new.txt", &[]),
    ] {
        let planted = Planted::new(&format!("not-committed-{what}"))?;
        // A caller who hides untracked files must still see the refusal.
        planted.write("home/.gitconfig", "[status]\n\tshowUntrackedFiles = no\n")?;
        planted.write(&format!("caller/{file}"), "not committed\n")?;
        for command in commands {
            planted.git("caller", command)?;
        }
        let run = planted.run()?;
        let message = "not committed: commit first";
        for problem in planted.problems_of_stop(&run, 2, message)? {
            problems.push(format!("{what}: {problem}"));
        }
    }
    assert_no_problems(&problems);
    Ok(())
}

#[test]
fn an_ignored_file_is_not_refused() -> Checked {
    let planted = Planted::new("ignored-file")?;
    planted.write("caller/ignored.txt", "ignored\n")?;
    let run = planted.run()?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    Ok(())
}

#[test]
fn a_docker_that_does_not_answer_ends_with_2() -> Checked {
    let planted = Planted::new("no-docker")?;
    // The program is there and knows its version, but the service does not run.
    let client =
        "#!/bin/sh\ncase \"$*\" in --version | -v | 'compose version') exit 0 ;; esac\nexit 1\n";
    planted.program("stand-ins/docker", client)?;
    let run = planted.run()?;
    assert_no_problems(&planted.problems_of_stop(&run, 2, "docker does not answer")?);
    Ok(())
}

#[test]
fn a_repository_that_git_cannot_read_ends_with_2() -> Checked {
    let planted = Planted::new("broken-index")?;
    planted.write("caller/shared.txt", "not committed\n")?;
    planted.write("caller/.git/index", "broken\n")?;
    let run = planted.run()?;
    assert_no_problems(&planted.problems_of_stop(&run, 2, "")?);
    Ok(())
}

// Nothing changes

/// Every file below the folder with its content, but the index: git writes times into it.
fn add_files(folder: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) -> Checked {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            add_files(&path, files)?;
        } else if !path.ends_with(".git/index") {
            files.insert(path.clone(), fs::read(path)?);
        }
    }
    Ok(())
}

/// The files of the caller, with its branches, its HEAD, its commits and its index.
fn state_of(planted: &Planted) -> Checked<BTreeMap<PathBuf, Vec<u8>>> {
    let index = planted.git("caller", &["ls-files", "--stage"])?;
    let mut files = BTreeMap::from([(PathBuf::from("the index"), index.into_bytes())]);
    add_files(&planted.path("caller"), &mut files)?;
    Ok(files)
}

#[test]
fn the_repository_of_the_caller_stays_as_it_is() -> Checked {
    let planted = Planted::new("same-caller")?;
    planted.commit("origin", "dev.txt", "of dev\n")?;
    planted.write("caller/ignored.txt", "ignored\n")?;
    let folder = planted.path("caller");
    let folder = folder.to_string_lossy();
    let git = format!("{folder}/.git");
    let index = format!("{git}/index");
    let objects = format!("{git}/objects");
    // A hook of git sets such variables. Each of them leads git out of the copy.
    let of_git = [("GIT_DIR", &*git), ("GIT_INDEX_FILE", &*index)];
    let mut problems = Vec::new();
    for (what, end, code, variables) in [
        ("green", "", 0, &[][..]),
        ("red", "exit 1", 1, &[]),
        ("the variables of a hook", "", 0, &of_git),
        ("GIT_WORK_TREE", "", 0, &[("GIT_WORK_TREE", &*folder)]),
        ("objects", "", 0, &[("GIT_OBJECT_DIRECTORY", &*objects)]),
    ] {
        planted.step("two", end)?;
        let before = state_of(&planted)?;
        let run = planted.run_with(variables)?;
        let after = state_of(&planted)?;
        if run.code != Some(code) {
            problems.push(format!("{what}: {:?}: {}", run.code, run.text));
        }
        let changed = |(path, text): &(&PathBuf, &Vec<u8>)| before.get(*path) != Some(*text);
        for (path, _) in after.iter().filter(changed) {
            problems.push(format!("{what}: {} is new or changed", path.display()));
        }
        for path in before.keys().filter(|path| !after.contains_key(*path)) {
            problems.push(format!("{what}: {} is gone", path.display()));
        }
    }
    assert_no_problems(&problems);
    Ok(())
}

// The variables of a step

/// The variables with which the step of this word was started.
fn environment_of(planted: &Planted, word: &str) -> Checked<BTreeMap<String, String>> {
    let text = planted.seen(word, "environment")?;
    let mut variables = BTreeMap::new();
    for line in text.split_terminator('\0') {
        let (name, value) = line.split_once('=').unwrap_or((line, ""));
        // A shell between the script and make sets these by itself.
        if !["PWD", "OLDPWD", "SHLVL", "_"].contains(&name) {
            variables.insert(name.to_string(), value.to_string());
        }
    }
    Ok(variables)
}

#[test]
fn only_the_allowed_variables_reach_a_step() -> Checked {
    let planted = Planted::new("variables")?;
    let allowed = [
        ("XDG_RUNTIME_DIR", "/run/planted"),
        ("DOCKER_HOST", "unix:///run/planted.sock"),
        ("DOCKER_CONTEXT", "planted"),
        ("DOCKER_CONFIG", "/planted/a folder"),
        ("DOCKER_CERT_PATH", "/planted/certificates"),
        ("DOCKER_TLS_VERIFY", "1"),
        ("http_proxy", "http://small:1"),
        ("https_proxy", "http://small:2"),
        ("no_proxy", "localhost, small"),
        ("HTTP_PROXY", "http://capital:1"),
        ("HTTPS_PROXY", "http://capital:2"),
        ("NO_PROXY", "localhost, capital"),
    ];
    let refused = [
        ("MAKEFLAGS", "-n"),
        ("MAKEFILES", "/planted/Makefile"),
        ("COMPOSE_FILE", "/planted/compose.yaml"),
        ("BASH_FUNC_make%%", "() { echo the planted make; }"),
        ("PLANTED", "planted"),
        // Bash then exports every variable that the script makes.
        ("SHELLOPTS", "allexport"),
        // The step gets its own values for these.
        ("CI", "false"),
        ("CI_END", "HEAD"),
        ("GITHUB_STEP_SUMMARY", "/planted/summary"),
    ];
    let search_path = planted.search_path();
    let home = planted.path("home");
    let home = home.to_string_lossy();
    let always = [
        ("CI", "true"),
        ("GITHUB_ACTIONS", "true"),
        ("CI_END", "HEAD^2"),
        ("PATH", &*search_path),
        ("HOME", &*home),
    ];
    let mut problems = Vec::new();
    for (what, of_the_caller) in [("with all", &allowed[..]), ("with none", &[])] {
        planted.run_with(&[of_the_caller, &refused].concat())?;
        let expected: BTreeMap<String, String> = [&always, of_the_caller]
            .concat()
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect();
        for (_, word) in STEPS {
            let mut found = environment_of(&planted, word)?;
            found.remove("GITHUB_STEP_SUMMARY");
            if found != expected {
                problems.push(format!("{what}, {word}: {found:#?}\nnot {expected:#?}"));
            }
        }
    }
    assert_no_problems(&problems);
    Ok(())
}

/// Other users of the machine can read the arguments of every program.
#[test]
fn the_password_of_a_proxy_is_in_no_argument_of_env() -> Checked {
    let planted = Planted::new("proxy-password")?;
    let log = planted.path("log/env.arguments");
    let stand_in = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\nexec /usr/bin/env \"$@\"\n",
        log.display()
    );
    planted.program("stand-ins/env", &stand_in)?;
    // A script that never calls env is right too.
    planted.write("log/env.arguments", "")?;
    let password = "marmalade";
    let proxy = format!("http://somebody:{password}@proxy:1");
    let run = planted.run_with(&[("HTTPS_PROXY", &proxy)])?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    for (_, word) in STEPS {
        let variables = environment_of(&planted, word)?;
        assert_eq!(variables.get("HTTPS_PROXY"), Some(&proxy), "{word}");
    }
    let arguments = planted.seen("env", "arguments")?;
    assert!(!arguments.contains(password), "env was given: {arguments}");
    Ok(())
}

#[test]
fn the_summary_file_lies_beside_the_copy() -> Checked {
    let planted = Planted::new("summary-file")?;
    planted.run()?;
    for (_, word) in STEPS {
        let variables = environment_of(&planted, word)?;
        let summary = variables.get("GITHUB_STEP_SUMMARY").ok_or("no summary")?;
        let copy = planted.seen(word, "folder")?;
        assert!(!summary.starts_with(copy.trim()), "{word}: {summary}");
        let temp = planted.path("tmp");
        assert!(Path::new(summary).starts_with(temp), "{word}: {summary}");
    }
    Ok(())
}

// Nothing is left

#[test]
fn nothing_is_left_of_the_temp_folder() -> Checked {
    let planted = Planted::new("left-over")?;
    let mut problems = Vec::new();
    for (what, end) in [("green", ""), ("red", "exit 1")] {
        planted.step("two", end)?;
        planted.run()?;
        // Without a step that ran in it there was no folder to delete.
        planted.seen("two", "folder")?;
        for path in planted.left_over()? {
            problems.push(format!("{what}: {}", path.display()));
        }
    }
    planted.git("caller", &["remote", "set-url", "origin", "/nothing/here"])?;
    planted.run()?;
    for path in planted.left_over()? {
        problems.push(format!("refused: {}", path.display()));
    }
    assert_no_problems(&problems);
    Ok(())
}

/// The folder is an ignored one in the repository of the caller.
#[test]
fn a_relative_temp_folder_works_and_is_empty_afterwards() -> Checked {
    let planted = Planted::new("relative-temp-folder")?;
    let temp = planted.path("caller/ignored.txt");
    fs::create_dir(&temp)?;
    let run = planted.run_with(&[("TMPDIR", "ignored.txt")])?;
    let left = fs::read_dir(temp)?.count();
    let end = (run.code, left);
    assert_eq!(end, (Some(0), 0), "the code and what is left: {}", run.text);
    Ok(())
}

/// A step may die of Ctrl-C, or end by itself as if all were well.
#[test]
fn an_interrupted_run_leaves_nothing_and_is_not_green() -> Checked {
    let mut problems = Vec::new();
    for (what, lines) in [
        ("dies", "echo > \"$log/waits\"; sleep 30"),
        (
            "ends-well",
            "trap 'exit 0' INT; echo > \"$log/waits\"\nfor i in $(seq 300); do sleep 0.1; done",
        ),
    ] {
        let planted = Planted::new(&format!("interrupt-{what}"))?;
        planted.step("two", lines)?;
        let run = planted.interrupt()?;
        if run.code == Some(0) || run.out.contains("green:") {
            problems.push(format!("{what}: {:?}: {}", run.code, run.text));
        }
        for path in planted.left_over()? {
            problems.push(format!("{what}: {} is left", path.display()));
        }
    }
    assert_no_problems(&problems);
    Ok(())
}

/// The signal reaches the script alone, and the step ends with 0.
#[test]
fn a_stopped_run_leaves_nothing_and_is_not_green() -> Checked {
    let planted = Planted::new("stopped")?;
    let mut problems = Vec::new();
    for signal in ["INT", "TERM", "HUP"] {
        planted.step("three", &format!("kill -{signal} $PPID"))?;
        let run = planted.run()?;
        if run.code == Some(0) || run.out.contains("green:") {
            problems.push(format!("{signal}: {:?}: {}", run.code, run.text));
        }
        for path in planted.left_over()? {
            problems.push(format!("{signal}: {} is left", path.display()));
        }
    }
    assert_no_problems(&problems);
    Ok(())
}
