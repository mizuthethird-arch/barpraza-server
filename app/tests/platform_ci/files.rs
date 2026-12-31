//! The files beside the workflow: the scripts, the settings of gitleaks and the image.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use crate::planted::{
    Checked, SCRIPTS, assert_no_problems, read_repo_text, repo_root, repo_scripts,
};

const DOCKERFILE: &str = "docker/workspace.Dockerfile";

const NEEDED_SCRIPTS: [&str; 6] = [
    "ci-audit.sh",
    "ci-commits.sh",
    "ci-coverage.sh",
    "ci-guards.sh",
    "ci-leaks.sh",
    "ci-tests.sh",
];

/// The lines without comments and without empty lines.
fn code_lines(text: &str) -> Vec<&str> {
    let lines = text.lines().map(str::trim);
    lines
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
}

#[test]
fn scripts_stop_at_the_first_fault() -> Checked {
    let names = repo_scripts()?;
    let mut problems = Vec::new();
    for needed in NEEDED_SCRIPTS {
        if !names.iter().any(|name| name == needed) {
            problems.push(format!("{needed} is missing"));
        }
    }
    for name in names {
        let path = format!("{SCRIPTS}/{name}");
        let text = read_repo_text(&path)?;
        let lines = code_lines(&text);

        let first_line = text.lines().next().unwrap_or_default();
        if !(first_line.starts_with("#!") && first_line.ends_with("bash")) {
            problems.push(format!("{name} does not start with bash: {first_line}"));
        }
        if lines.first() != Some(&"set -euo pipefail") {
            problems.push(format!("{name} does not begin with set -euo pipefail"));
        }
        for line in &lines {
            if hides_a_failure(line) {
                problems.push(format!("{name} hides a failure: {line}"));
            }
            if line.split_whitespace().any(|word| word == "docker") {
                problems.push(format!("{name} calls docker: {line}"));
            }
            if calls_another_makefile(line) {
                problems.push(format!("{name} calls make without -f Makefile: {line}"));
            }
        }

        let metadata = fs::metadata(repo_root().join(&path)).map_err(|error| error.to_string())?;
        if metadata.permissions().mode() & 0o111 != 0o111 {
            problems.push(format!("{name} is not executable"));
        }
    }
    assert_no_problems(SCRIPTS, &problems);
    Ok(())
}

/// `|| :` is another way to write `|| true`.
pub fn hides_a_failure(line: &str) -> bool {
    let line = line.split_whitespace().collect::<String>();
    line.contains("||true") || line.contains("||:")
}

/// Every script works in the folder where it is started.
#[test]
fn scripts_never_change_their_folder() -> Checked {
    let mut problems = Vec::new();
    for name in repo_scripts()? {
        let text = read_repo_text(&format!("{SCRIPTS}/{name}"))?;
        for line in code_lines(&text) {
            let mut words = line.split([' ', '\t', ';', '&', '|', '(', ')']);
            if words.any(|word| word == "cd" || word == "pushd") {
                problems.push(format!("{name} changes its folder: {line}"));
            }
        }
    }
    assert_no_problems(SCRIPTS, &problems);
    Ok(())
}

/// Without `-f Makefile` a file named GNUmakefile or makefile takes the place of every check.
fn calls_another_makefile(line: &str) -> bool {
    line.match_indices("make ").any(|(start, _)| {
        let is_word = !line[..start].ends_with(|letter: char| {
            letter.is_alphanumeric() || ['-', '_', '.', '/'].contains(&letter)
        });
        is_word && !line[start..].starts_with("make -f Makefile ")
    })
}

/// A finding is named by its commit, its file, its rule and its line, never by a path alone.
#[test]
fn ignored_findings_are_named_one_by_one() -> Checked {
    let text = read_repo_text(".gitleaksignore")?;
    let lines = code_lines(&text);
    assert!(!lines.is_empty(), ".gitleaksignore names no finding");
    for line in lines {
        let parts: Vec<&str> = line.split(':').collect();
        let is_finding = match parts[..] {
            [commit, _file, _rule, number] => is_hex(commit, 40) && number.parse::<u32>().is_ok(),
            _ => false,
        };
        assert!(is_finding, "not <40 digits>:<file>:<rule>:<line>: {line}");
    }
    Ok(())
}

pub fn is_hex(text: &str, length: usize) -> bool {
    text.len() == length && text.chars().all(|letter| letter.is_ascii_hexdigit())
}

/// The checks that run in the image need git, gitleaks and cargo-audit.
#[test]
fn image_has_the_pinned_tools_of_the_checks() -> Checked {
    let text = read_repo_text(DOCKERFILE)?;
    let commands = joined_commands(&text);
    let mut problems = Vec::new();

    let installs_git = commands.iter().any(|command| {
        let words: Vec<&str> = command.split_whitespace().collect();
        ["apt-get", "install", "git"]
            .iter()
            .all(|word| words.contains(word))
    });
    if !installs_git {
        problems.push("git is not installed".to_string());
    }

    let gitleaks = commands
        .iter()
        .filter(|command| command.starts_with("COPY ") && command.contains("--from="))
        .find(|command| command.contains("gitleaks"));
    if gitleaks.is_none() {
        problems.push("gitleaks is not copied from its image".to_string());
    }
    for image in images_of(&commands) {
        let digest = image
            .split_once("@sha256:")
            .map_or("", |(_, digest)| digest);
        if !is_hex(digest, 64) {
            problems.push(format!("the image {image} has no digest"));
        }
    }

    if !commands
        .iter()
        .any(|command| command.contains("cargo-audit"))
    {
        problems.push("cargo-audit is not installed".to_string());
    }
    let loads = ["curl", "wget", "ADD http"];
    for command in &commands {
        let is_load = loads.iter().any(|word| command.contains(word)) && command.contains("://");
        if is_load && !(checks_a_sum(command) && names_a_sum(command, &commands)) {
            problems.push(format!("a program without a checksum: {command}"));
        }
    }
    assert_no_problems(DOCKERFILE, &problems);
    Ok(())
}

/// The images of FROM and of `COPY --from=`, without the names of earlier stages.
fn images_of(commands: &[String]) -> Vec<&str> {
    let mut stages = Vec::new();
    let mut images = Vec::new();
    for command in commands {
        let words: Vec<&str> = command.split_whitespace().collect();
        let image = match words[..] {
            ["FROM", ..] => words[1..]
                .iter()
                .find(|word| !word.starts_with("--"))
                .copied(),
            _ => words.iter().find_map(|word| word.strip_prefix("--from=")),
        };
        images.extend(image.filter(|image| !stages.contains(image)));
        if let ["FROM", .., "AS" | "as", stage] = words[..] {
            stages.push(stage);
        }
    }
    images
}

fn checks_a_sum(command: &str) -> bool {
    let mut words = command.split_whitespace();
    let is_check = words.any(|word| word == "-c" || word == "--check");
    (command.contains("sha256sum") && is_check) || command.contains("--checksum=sha256:")
}

/// The sum stands in the command itself or in a variable of the Dockerfile.
fn names_a_sum(command: &str, commands: &[String]) -> bool {
    let has_sum = |text: &str| {
        text.split(|letter: char| !letter.is_ascii_alphanumeric())
            .any(|word| is_hex(word, 64))
    };
    let mut variables = commands
        .iter()
        .filter(|line| line.starts_with("ARG ") || line.starts_with("ENV "));
    has_sum(command) || variables.any(|line| has_sum(line))
}

/// The commands of a Dockerfile, each in one line and without comments.
fn joined_commands(text: &str) -> Vec<String> {
    let lines = text
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'));
    let joined = lines.collect::<Vec<_>>().join("\n").replace("\\\n", " ");
    joined.lines().map(|line| line.trim().to_string()).collect()
}
