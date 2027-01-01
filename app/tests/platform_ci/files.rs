//! The files beside the workflow: the scripts, the settings of gitleaks and the image.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use crate::planted::{
    Checked, Planted, SCRIPTS, assert_no_problems, read_repo_text, repo_root, repo_scripts,
};
use crate::yaml::{at, keys_of, read_yaml, text_at};

const DOCKERFILE: &str = "docker/workspace.Dockerfile";

/// The lines without comments and without empty lines.
fn code_lines(text: &str) -> Vec<&str> {
    let lines = text.lines().map(str::trim);
    lines
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
}

#[test]
fn scripts_stop_at_the_first_fault() -> Checked {
    let mut problems = Vec::new();
    for name in repo_scripts()? {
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

/// A script in the image knows none of these variables, so no planted run can show it.
#[test]
fn no_script_asks_where_it_runs() -> Checked {
    let mut files = vec!["Makefile".to_string()];
    files.extend(
        repo_scripts()?
            .iter()
            .map(|name| format!("{SCRIPTS}/{name}")),
    );
    let mut problems = Vec::new();
    for file in files {
        for line in code_lines(&read_repo_text(&file)?) {
            if asks_where_it_runs(line) {
                problems.push(format!("{file} asks where it runs: {line}"));
            }
        }
    }
    assert_no_problems("the Makefile or a script", &problems);
    Ok(())
}

fn asks_where_it_runs(line: &str) -> bool {
    let is_part = |letter: char| letter.is_alphanumeric() || letter == '_';
    !only_prints(line)
        && line.split(|letter| !is_part(letter)).any(|word| {
            word == "CI"
                || word.starts_with("RUNNER_")
                || (word.starts_with("GITHUB_") && word != "GITHUB_STEP_SUMMARY")
        })
}

fn only_prints(line: &str) -> bool {
    line.starts_with("echo ") || line.starts_with("printf ")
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
        is_word && !line[start..].starts_with("make -f Makefile ") && !only_prints(line)
    })
}

/// A finding is named by its commit, its file, its rule and its line, never by a path alone.
/// A new one needs a task of its own, which adds it here too.
#[test]
fn only_the_known_findings_are_ignored() -> Checked {
    let text = read_repo_text(".gitleaksignore")?;
    let mut lines = code_lines(&text);
    lines.sort();
    let place = "017eda948fc5a7c6be13e07aa1cfc90f3433e05d:blueprint/site/data/cases.json";
    let known = ["6072", "6227"].map(|line| format!("{place}:generic-api-key:{line}"));
    assert_eq!(lines, known, "the lines of .gitleaksignore");
    Ok(())
}

/// A coverage run leaves these files in the folders of the crates.
#[test]
fn files_of_a_coverage_run_are_ignored() -> Checked {
    let ignored = read_repo_text(".gitignore")?;
    assert!(
        ignored.lines().any(|line| line == "*.profraw"),
        ".gitignore has no line *.profraw"
    );

    let planted = Planted::with_git("files-profraw")?;
    planted.copy(".gitignore")?;
    planted.write("default.profraw", "")?;
    planted.write("crates/kernel/default_1_2.profraw", "")?;
    planted.git(&["add", "--all"])?;
    assert_eq!(planted.git(&["ls-files"])?, ".gitignore\n");
    Ok(())
}

pub fn is_hex(text: &str, length: usize) -> bool {
    text.len() == length && text.chars().all(|letter| letter.is_ascii_hexdigit())
}

/// The checks that run in the image need git, gitleaks and cargo-audit.
#[test]
fn image_has_the_pinned_tools_of_the_checks() -> Checked {
    let commands = commands_of_the_image()?;
    let mut problems = Vec::new();

    for (tool, words) in [
        ("git", &["RUN", "apt-get", "install", " git "][..]),
        ("gitleaks", &["COPY", "--from=", "gitleaks"]),
        ("cargo-audit", &["cargo-audit"]),
    ] {
        let brings_it = |command: &String| words.iter().all(|word| command.contains(word));
        if !commands.iter().any(brings_it) {
            problems.push(format!("the image has no {tool}"));
        }
    }

    for image in images_of(&commands) {
        let digest = image
            .split_once("@sha256:")
            .map_or("", |(_, digest)| digest);
        if !is_hex(digest, 64) {
            problems.push(format!("the image {image} has no digest"));
        }
    }
    for command in &commands {
        if command.contains("://") && !checks_a_sum(command) {
            problems.push(format!("a program without a checksum: {command}"));
        }
        for step in command
            .split("&&")
            .filter(|step| step.contains("cargo install"))
        {
            if !(step.contains("--locked") && names_a_version(step)) {
                problems.push(format!("no --locked or no full version: {}", step.trim()));
            }
        }
    }
    assert_no_problems(DOCKERFILE, &problems);
    Ok(())
}

/// ENTRYPOINT would replace every check, and a variable such as RUSTFLAGS can hide a warning.
#[test]
fn image_sets_only_the_known_things() -> Checked {
    let allowed = [
        "FROM", "ARG", "RUN", "COPY", "ADD", "USER", "WORKDIR", "SHELL",
    ];
    let mut problems = Vec::new();
    for command in commands_of_the_image()? {
        let word = command.split_whitespace().next().unwrap_or_default();
        if !allowed.contains(&word) && command != "ENV RUST_TEST_THREADS=1" {
            problems.push(format!("not allowed: {command}"));
        }
        // After `set -e` a line stops at its first fault, without it only `&&` does that.
        let goes_on = command.contains(';') && !command.starts_with("RUN set -e");
        // A pipe ends as its last command, so only the check of a sum may stand there.
        let mut behind_pipes = command.split('|').skip(1);
        let has_pipe = behind_pipes.any(|part| !part.trim_start().starts_with("sha256sum "));
        if has_pipe || goes_on {
            problems.push(format!("hides a failure: {command}"));
        }
    }
    assert_no_problems(DOCKERFILE, &problems);
    Ok(())
}

/// The same for the service: `entrypoint: ["true"]` makes every check in the image green.
#[test]
fn workspace_service_sets_only_the_known_things() -> Checked {
    let file = "compose.yaml";
    let compose = read_yaml(file)?;
    let service = at(&compose, &["services", "workspace"])
        .ok_or_else(|| format!("{file} has no service workspace"))?;
    let allowed = [
        "profiles",
        "build",
        "working_dir",
        "volumes",
        "networks",
        "environment",
    ];
    for key in keys_of(service) {
        assert!(allowed.contains(&key), "workspace has the setting {key}");
    }

    let build = at(service, &["build"]).ok_or("workspace has no build")?;
    assert_eq!(keys_of(build), ["context", "dockerfile"], "build");
    let path = [
        text_at(build, &["context"]).unwrap_or_default(),
        text_at(build, &["dockerfile"]).unwrap_or_default(),
    ];
    assert_eq!(path.join("/"), DOCKERFILE, "the Dockerfile of workspace");

    let environment = at(service, &["environment"]).ok_or("workspace has no environment")?;
    let mut variables = keys_of(environment);
    variables.retain(|name| *name != "RUST_TEST_THREADS");
    assert_eq!(variables, ["BP_TEST_MYSQL_URL"], "environment");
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

/// The command holds the sum and compares it with what it loads.
fn checks_a_sum(command: &str) -> bool {
    if command.starts_with("ADD ") {
        let sum = command
            .split_whitespace()
            .find_map(|word| word.strip_prefix("--checksum=sha256:"));
        return sum.is_some_and(|sum| is_hex(sum, 64));
    }
    let words: Vec<&str> = command
        .split(|letter: char| !(letter.is_ascii_alphanumeric() || letter == '-'))
        .collect();
    words.contains(&"sha256sum")
        && (words.contains(&"-c") || words.contains(&"--check"))
        && words.iter().any(|word| is_hex(word, 64))
}

/// `--version 1.2.3`, `--version=1.2.3` or `name@1.2.3`.
fn names_a_version(step: &str) -> bool {
    step.split([' ', '=', '@']).any(|word| {
        let numbers: Vec<&str> = word.split('.').collect();
        numbers.len() == 3 && numbers.iter().all(|number| number.parse::<u32>().is_ok())
    })
}

/// The commands of the Dockerfile, each in one line, without comments and with the value of
/// each ARG in its place.
fn commands_of_the_image() -> Checked<Vec<String>> {
    let text = read_repo_text(DOCKERFILE)?;
    let lines = text
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'));
    let joined = lines.collect::<Vec<_>>().join("\n").replace("\\\n", " ");

    let mut variables: Vec<(String, String)> = Vec::new();
    let mut commands = Vec::new();
    for line in joined
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        let mut command = line.to_string();
        for (name, value) in &variables {
            command = command
                .replace(&format!("${{{name}}}"), value)
                .replace(&format!("${name}"), value);
        }
        if let Some((name, value)) = command.strip_prefix("ARG ").and_then(|a| a.split_once('=')) {
            variables.push((name.to_string(), value.trim_matches('"').to_string()));
            // `$SUM_OF_AUDIT` is not `$SUM`.
            variables.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
            command = format!("ARG {name}");
        }
        commands.push(command);
    }
    Ok(commands)
}
