//! `CI_DOCKERFILE`: another file for the image on a machine behind a proxy.

use std::fs;
use std::os::unix::fs::symlink;

use crate::planted::{COMMITTED_IMAGE, Checked, Planted, WORKFLOW, assert_no_problems, workflow};

const OTHER_IMAGE: &str = "FROM other\n";

/// The word `ci-image` between two others.
fn planted_with_image(name: &str) -> Checked<Planted> {
    let planted = Planted::new(name)?;
    let steps = [("Before", "one"), ("Image", "ci-image"), ("After", "two")];
    planted.commit("caller", WORKFLOW, &workflow(&steps))?;
    planted.write("other.Dockerfile", OTHER_IMAGE)?;
    Ok(planted)
}

#[test]
fn only_the_step_of_the_image_sees_the_other_file() -> Checked {
    let planted = planted_with_image("image")?;
    let full = planted.path("other.Dockerfile");
    let full = full.to_string_lossy();
    let (branch, dev) = (planted.head("caller")?, planted.head("origin")?);
    let green = format!("green: {branch} on dev {dev} (image from CI_DOCKERFILE)");
    let red = "red: 1 of 3 steps (image from CI_DOCKERFILE)".to_string();
    let mut problems = Vec::new();
    for (what, file, end, last) in [
        ("a full path", &*full, "", &green),
        ("a relative path", "../other.Dockerfile", "", &green),
        ("a red image", &*full, "exit 1", &red),
    ] {
        planted.step("ci-image", end)?;
        let run = planted.run_with(&[("CI_DOCKERFILE", file)])?;
        if run.last_line() != last {
            problems.push(format!("{what}: the last line is not {last}: {}", run.text));
        }
        for (word, expected) in [
            ("one", COMMITTED_IMAGE),
            ("ci-image", OTHER_IMAGE),
            ("two", COMMITTED_IMAGE),
        ] {
            let image = planted.seen(word, "image")?;
            if image != expected {
                problems.push(format!("{what}: {word} sees {image}"));
            }
        }
    }
    assert_no_problems(&problems);
    Ok(())
}

#[test]
fn a_blank_in_the_temp_folder_and_in_the_image_file() -> Checked {
    let planted = planted_with_image("blanks everywhere")?;
    planted.write("the other.Dockerfile", OTHER_IMAGE)?;
    let run = planted.run_with(&[("CI_DOCKERFILE", "../the other.Dockerfile")])?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    assert_eq!(planted.seen("ci-image", "image")?, OTHER_IMAGE);
    let left = planted.left_over()?;
    assert!(left.is_empty(), "{left:?}");
    Ok(())
}

#[test]
fn without_the_variable_every_step_sees_the_committed_file() -> Checked {
    let planted = planted_with_image("committed-image")?;
    // An empty value means that it is not set.
    for variables in [&[][..], &[("CI_DOCKERFILE", "")]] {
        let run = planted.run_with(variables)?;
        assert_eq!(run.code, Some(0), "{variables:?}: {}", run.text);
        for word in ["one", "ci-image", "two"] {
            let image = planted.seen(word, "image")?;
            assert_eq!(image, COMMITTED_IMAGE, "{variables:?}: {word}");
        }
        assert!(!run.last_line().contains("CI_DOCKERFILE"), "{}", run.text);
    }
    Ok(())
}

#[test]
fn a_file_that_does_not_exist_ends_with_2() -> Checked {
    let planted = planted_with_image("no-image")?;
    let mut problems = Vec::new();
    for (what, file) in [
        ("no file", "../nothing.Dockerfile"),
        ("a folder", ".."),
        ("a missing folder", "../nothing/here.Dockerfile"),
    ] {
        let run = planted.run_with(&[("CI_DOCKERFILE", file)])?;
        for problem in planted.problems_of_stop(&run, 2, "")? {
            problems.push(format!("{what}: {problem}"));
        }
    }
    assert_no_problems(&problems);
    Ok(())
}

/// A copy to the path would write through a link, into a file of the developer.
#[test]
fn an_image_file_that_is_not_plain_ends_with_2() -> Checked {
    let mut problems = Vec::new();
    for (what, link, target) in [
        (
            "the file",
            "caller/docker/workspace.Dockerfile",
            "outside/workspace.Dockerfile",
        ),
        ("the folder", "caller/docker", "outside"),
        // A copy into a folder takes the name of the given file.
        (
            "in a folder",
            "caller/docker/workspace.Dockerfile/other.Dockerfile",
            "outside/workspace.Dockerfile",
        ),
    ] {
        let planted = planted_with_image(&format!("link at {what}"))?;
        planted.write("outside/workspace.Dockerfile", COMMITTED_IMAGE)?;
        fs::remove_dir_all(planted.path("caller/docker"))?;
        let link = planted.path(link);
        fs::create_dir_all(link.parent().ok_or("no folder")?)?;
        symlink(planted.path(target), link)?;
        planted.commit("caller", "branch.txt", "with a link\n")?;

        let run = planted.run_with(&[("CI_DOCKERFILE", "../other.Dockerfile")])?;
        let message = "docker/workspace.Dockerfile is not a plain file";
        for problem in planted.problems_of_stop(&run, 2, message)? {
            problems.push(format!("{what}: {problem}"));
        }
        let outside = fs::read_to_string(planted.path("outside/workspace.Dockerfile"))?;
        if outside != COMMITTED_IMAGE {
            problems.push(format!("{what}: the file outside is now {outside:?}"));
        }
    }
    assert_no_problems(&problems);
    Ok(())
}
