//! The steps run in a clean copy, on the merge of the branch with the newest dev.

use crate::planted::{Checked, Planted, assert_no_problems};

/// Red only when the file of the branch and the one of dev lie in the same folder.
const RED_ONLY_TOGETHER: &str = "[ ! -f branch.txt ] || [ ! -f dev.txt ]";

/// Gives the numbers of the commits that a step has below it.
const SHOWS_PARENTS: &str = "git rev-parse HEAD^1 HEAD^2 > \"$log/$word.parents\"";

/// What is wrong with a run that had to be green on the newest dev of origin.
fn problems_of_green(planted: &Planted, variables: &[(&str, &str)]) -> Checked<Vec<String>> {
    planted.step("one", SHOWS_PARENTS)?;
    let run = planted.run_with(variables)?;
    let (branch, dev) = (planted.head("caller")?, planted.head("origin")?);
    if run.code != Some(0) || run.last_line() != format!("green: {branch} on dev {dev}") {
        return Ok(vec![format!("ends with {:?}: {}", run.code, run.text)]);
    }
    let parents = planted.seen("one", "parents")?;
    if parents != format!("{dev}\n{branch}\n") {
        return Ok(vec![format!("the steps run on a merge of {parents}")]);
    }
    Ok(Vec::new())
}

#[test]
fn a_fault_that_only_the_merge_has_is_red() -> Checked {
    let planted = Planted::new("fault-of-merge")?;
    planted.step("two", RED_ONLY_TOGETHER)?;
    let before = planted.run()?;
    assert_eq!(before.code, Some(0), "the branch alone: {}", before.text);
    planted.commit("origin", "dev.txt", "of dev\n")?;
    let run = planted.run()?;
    assert_eq!(run.code, Some(1), "{}", run.text);
    assert_eq!(run.last_line(), "red: 1 of 3 steps");
    Ok(())
}

/// The caller has never fetched the new commit.
#[test]
fn the_newest_dev_comes_from_the_address_of_origin() -> Checked {
    let planted = Planted::new("moved-dev")?;
    // A tag of the same name must not take the place of the branch.
    planted.git("origin", &["tag", "dev"])?;
    planted.commit("origin", "dev.txt", "of dev\n")?;
    assert_no_problems(&problems_of_green(&planted, &[])?);
    Ok(())
}

#[test]
fn the_copy_is_named_barpraza_server_and_lies_in_the_temp_folder() -> Checked {
    let planted = Planted::new("copy")?;
    planted.run()?;
    let folder = planted.seen("one", "folder")?;
    let folder = folder.trim();
    assert!(folder.ends_with("/barpraza-server"), "{folder}");
    let temp = planted.path("tmp");
    assert!(folder.starts_with(&*temp.to_string_lossy()), "{folder}");
    Ok(())
}

/// A step that writes into a file that both have would change the repository of the caller.
#[test]
fn the_copy_shares_no_file_with_the_caller() -> Checked {
    let planted = Planted::new("no-shared-file")?;
    let shared = "find .git/objects -type f -links +1 > \"$log/one.shared\"";
    planted.step("one", shared)?;
    planted.run()?;
    assert_eq!(planted.seen("one", "shared")?, "");
    Ok(())
}

#[test]
fn a_conflict_with_dev_ends_with_1() -> Checked {
    let planted = Planted::new("conflict")?;
    planted.commit("caller", "shared.txt", "as the branch wants it\n")?;
    planted.commit("origin", "shared.txt", "as dev wants it\n")?;
    let run = planted.run()?;
    assert_no_problems(&planted.problems_of_stop(&run, 1, "conflict with dev")?);
    Ok(())
}

#[test]
fn a_branch_without_a_common_commit_cannot_be_merged() -> Checked {
    let planted = Planted::new("no-common-commit")?;
    planted.git("caller", &["switch", "--quiet", "--orphan", "alone"])?;
    // The files of dev are gone with it, and the script has to be there.
    planted.git("caller", &["checkout", "--quiet", "feature", "--", "."])?;
    planted.commit("caller", "alone.txt", "alone\n")?;
    let run = planted.run()?;
    assert_no_problems(&planted.problems_of_stop(&run, 2, "cannot merge")?);
    Ok(())
}

#[test]
fn a_branch_that_dev_already_has_ends_with_2() -> Checked {
    let planted = Planted::without_branch("nothing-to-merge")?;
    let message = "nothing to merge";
    let same = planted.run()?;
    let mut problems = planted.problems_of_stop(&same, 2, message)?;
    planted.commit("origin", "dev.txt", "of dev\n")?;
    let older = planted.run()?;
    problems.extend(planted.problems_of_stop(&older, 2, message)?);
    assert_no_problems(&problems);
    Ok(())
}

#[test]
fn a_dev_that_cannot_be_read_ends_with_2() -> Checked {
    let planted = Planted::new("unreadable-dev")?;
    let mut problems = Vec::new();
    // From row to row less is there. The last dev that was fetched stays in the caller.
    for (what, folder, arguments) in [
        (
            "no dev",
            "origin",
            &["branch", "--move", "dev", "other"][..],
        ),
        (
            "no repository",
            "caller",
            &["remote", "set-url", "origin", "/nothing/here"],
        ),
        (
            "no address",
            "caller",
            &["config", "--unset", "remote.origin.url"],
        ),
    ] {
        planted.git(folder, arguments)?;
        let run = planted.run()?;
        for problem in planted.problems_of_stop(&run, 2, "cannot read the newest dev")? {
            problems.push(format!("{what}: {problem}"));
        }
    }
    assert_no_problems(&problems);
    Ok(())
}

// The machine of the caller

/// git refuses to guess a name here, so the merge needs one of its own.
#[test]
fn it_works_without_an_identity_and_with_signed_commits() -> Checked {
    let planted = Planted::new("git-settings")?;
    let mut problems = Vec::new();
    for (what, settings) in [
        ("no identity", "[user]\n\tuseConfigOnly = true\n"),
        (
            "signed commits",
            "[commit]\n\tgpgsign = true\n[gpg]\n\tprogram = false\n",
        ),
    ] {
        planted.write("home/.gitconfig", settings)?;
        for problem in problems_of_green(&planted, &[])? {
            problems.push(format!("{what}: {problem}"));
        }
    }
    assert_no_problems(&problems);
    Ok(())
}

/// GitHub has no such hook. It could hide a fault of the merge, or stop a good one.
#[test]
fn no_hook_of_the_caller_runs_in_the_copy() -> Checked {
    let planted = Planted::new("hooks")?;
    let hooks = planted.path("hooks");
    let settings = format!("[core]\n\thooksPath = {}\n", hooks.display());
    planted.write("home/.gitconfig", &settings)?;
    planted.step("two", "[ ! -f hook.txt ]")?;
    let mut problems = Vec::new();
    for (what, lines) in [
        ("adds a file", "echo hook > hook.txt; git add hook.txt"),
        ("ends with 1", "exit 1"),
    ] {
        // `git merge --no-verify` leaves out the first hook only.
        for hook in ["pre-merge-commit", "post-merge"] {
            planted.program(&format!("hooks/{hook}"), &format!("#!/bin/sh\n{lines}\n"))?;
        }
        for problem in problems_of_green(&planted, &[])? {
            problems.push(format!("a hook that {what}: {problem}"));
        }
    }
    assert_no_problems(&problems);
    Ok(())
}

/// The branch starts at an older dev, so the merge needs the commit that both have.
#[test]
fn it_works_from_a_shallow_repository() -> Checked {
    let planted = Planted::new("shallow")?;
    planted.git("caller", &["push", "--quiet", "origin", "feature"])?;
    planted.commit("origin", "dev.txt", "of dev\n")?;
    let address = format!("file://{}", planted.path("origin").display());
    std::fs::rename(planted.path("caller"), planted.path("old-caller"))?;
    let clone = ["clone", "--quiet", "--depth=1", "--branch=feature"];
    planted.git("", &[&clone[..], &[&address, "caller"]].concat())?;
    let shallow = planted.git("caller", &["rev-parse", "--is-shallow-repository"])?;
    assert_eq!(shallow, "true\n");
    assert_no_problems(&problems_of_green(&planted, &[])?);
    Ok(())
}

#[test]
fn it_works_with_a_relative_address_of_origin() -> Checked {
    let planted = Planted::new("relative-address")?;
    planted.git("caller", &["remote", "set-url", "origin", "../origin"])?;
    assert_no_problems(&problems_of_green(&planted, &[])?);
    Ok(())
}

#[test]
fn it_works_from_a_folder_with_a_blank() -> Checked {
    let planted = Planted::new("a folder with blanks")?;
    assert_no_problems(&problems_of_green(&planted, &[])?);
    Ok(())
}

#[test]
fn it_works_without_a_branch_at_the_commit() -> Checked {
    let planted = Planted::new("detached")?;
    planted.git("caller", &["switch", "--quiet", "--detach"])?;
    planted.commit("caller", "detached.txt", "of no branch\n")?;
    assert_no_problems(&problems_of_green(&planted, &[])?);
    Ok(())
}
