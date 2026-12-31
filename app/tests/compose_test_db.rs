//! The MySQL of the tests: compose.test.yaml and `make test-db`.
//! The make test runs in two small copies of the repository. In them `docker` is a script
//! that only writes down how it was called, so no container starts.

use serde_yaml_ng::Value;
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const COMPOSE_FILE: &str = "compose.test.yaml";
const PROJECT: &str = "barpraza-test";
const SERVICE: &str = "mysql-test";

/// The image of the service mysql in the original stack.
const IMAGE: &str =
    "mysql:8.4.13@sha256:40cbe63f35f4ebcf8261d4bf3eceabce8a7d0043fef38b36315206a0c91a60ea";

const DATA_FOLDER: &str = "/var/lib/mysql";

/// The ways to write 8 GB.
const SIZES: [&str; 4] = ["size=8g", "size=8G", "size=8192m", "size=8589934592"];

/// Four options that spare the disk, and room for ten sessions.
const OPTIONS: [&str; 5] = [
    "--skip-log-bin",
    "--innodb-flush-log-at-trx-commit=0",
    "--sync-binlog=0",
    "--innodb-doublewrite=0",
    "--max-connections=2000",
];

/// Writes one line for each call: folder, project and file of the environment, arguments.
const DOCKER_STAND_IN: &str = r#"#!/bin/sh
IFS='	'
echo "$PWD	$COMPOSE_PROJECT_NAME	$COMPOSE_FILE	$*" >> "$CALLS_FILE"
"#;

/// Words of docker that end the container another worktree is using.
const ENDING_WORDS: [&str; 7] = [
    "down",
    "rm",
    "stop",
    "kill",
    "restart",
    "--force-recreate",
    "--renew-anon-volumes",
];

#[test]
fn test_database_is_in_memory() {
    let path = repo_root().join(COMPOSE_FILE);
    assert!(path.is_file(), "there is no {COMPOSE_FILE}");
    let compose = read_yaml(&path);
    let mysql = &compose["services"][SERVICE];
    let mut problems = Vec::new();

    if compose["name"] != PROJECT {
        problems.push(format!("the project name is not {PROJECT}"));
    }
    let services = compose["services"]
        .as_mapping()
        .map_or(0, |list| list.len());
    if services != 1 || mysql.is_null() {
        problems.push(format!("{SERVICE} is not the one service"));
    }
    if mysql["image"] != IMAGE {
        problems.push(format!("the image is not {IMAGE}"));
    }

    if !texts(&mysql["tmpfs"])
        .iter()
        .any(|entry| is_data_in_memory(entry))
    {
        problems.push(format!("tmpfs has no {DATA_FOLDER} of 8 GB"));
    }

    // MySQL reads max_connections and max-connections as the same name.
    let options: Vec<String> = texts(&mysql["command"])
        .iter()
        .flat_map(|part| part.split_whitespace())
        .map(|option| option.replace('_', "-"))
        .collect();
    for option in OPTIONS {
        if !options.iter().any(|found| found == option) {
            problems.push(format!("the option {option} is missing"));
        }
    }

    let ports = texts(&mysql["ports"]);
    if ports.is_empty() {
        problems.push("no port is published as text".to_string());
    }
    for port in ports {
        if !port.starts_with("127.0.0.1:") || !port.ends_with(":3306") {
            problems.push(format!("the port {port} is not 127.0.0.1:<port>:3306"));
        }
    }
    if !mysql["network_mode"].is_null() {
        problems.push("network_mode takes the container out of its own network".to_string());
    }
    assert_no_problems(COMPOSE_FILE, &problems);
}

#[test]
fn worktrees_share_one_test_database() {
    let worktrees = [Worktree::new("worktree-one"), Worktree::new("worktree-two")];
    let mut containers = BTreeSet::new();
    let mut problems = Vec::new();

    for round in ["first", "second"] {
        for worktree in &worktrees {
            let run = format!("the {round} make test-db in {}", worktree.name);
            let calls = worktree.make_test_db(&run);

            let started: Vec<String> = calls.iter().filter_map(started_container).collect();
            if started.is_empty() {
                problems.push(format!("{run} starts no container. Calls: {calls:?}"));
            }
            containers.extend(started);

            for call in &calls {
                if call
                    .arguments
                    .iter()
                    .any(|word| ENDING_WORDS.contains(&word.as_str()))
                {
                    problems.push(format!("{run} ends the running container: {call:?}"));
                }
            }
        }
    }

    let expected = BTreeSet::from([PROJECT.to_string()]);
    if containers != expected {
        problems.push(format!(
            "the containers are {containers:?}, not {expected:?}"
        ));
    }
    assert_no_problems("make test-db", &problems);
}

// compose.test.yaml

fn is_data_in_memory(entry: &str) -> bool {
    let Some((folder, options)) = entry.split_once(':') else {
        return false;
    };
    folder == DATA_FOLDER && options.split(',').any(|option| SIZES.contains(&option))
}

/// Compose takes one text or a list of texts.
fn texts(value: &Value) -> Vec<&str> {
    match value {
        Value::String(text) => vec![text],
        Value::Sequence(list) => list.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

// make test-db

/// One call of docker.
#[derive(Debug)]
struct Call {
    folder: PathBuf,
    project: String,
    file: String,
    arguments: Vec<String>,
}

impl Call {
    fn from_line(line: &str) -> Self {
        let mut parts = line.split('\t').map(str::to_string);
        let mut next = || parts.next().unwrap_or_default();
        Self {
            folder: next().into(),
            project: next(),
            file: next(),
            arguments: parts.collect(),
        }
    }

    /// The value of an option, written as `-p name`, `--project-name name` or `--project-name=name`.
    fn option(&self, short: &str, long: &str) -> Option<String> {
        let long_with_value = format!("{long}=");
        for (index, word) in self.arguments.iter().enumerate() {
            if word == short || word == long {
                return self.arguments.get(index + 1).cloned();
            }
            if let Some(value) = word.strip_prefix(&long_with_value) {
                return Some(value.to_string());
            }
        }
        None
    }
}

/// Compose keeps one container for each service of a project, so the project names the container.
/// `docker run` and `docker compose run` make a new container at every call.
fn started_container(call: &Call) -> Option<String> {
    let has = |word: &str| call.arguments.iter().any(|argument| argument == word);
    if has("run") || has("create") {
        return Some(format!("a new one of {:?}", call.arguments));
    }
    (has("compose") && has("up")).then(|| project_of(call))
}

/// Compose takes the name from the option, the environment, the file or the folder, in this order.
fn project_of(call: &Call) -> String {
    let from_environment = Some(call.project.clone()).filter(|name| !name.is_empty());
    call.option("-p", "--project-name")
        .or(from_environment)
        .or_else(|| project_of_file(call))
        .unwrap_or_else(|| format!("the folder {}", call.folder.display()))
}

fn project_of_file(call: &Call) -> Option<String> {
    let from_environment = Some(call.file.clone()).filter(|file| !file.is_empty());
    let file = call
        .option("-f", "--file")
        .or(from_environment)
        .unwrap_or_else(|| "compose.yaml".to_string());
    let compose = read_yaml(&call.folder.join(file));
    compose["name"].as_str().map(str::to_string)
}

/// A folder with the files that make test-db may read, and with a stand-in for docker.
struct Worktree {
    name: &'static str,
    root: PathBuf,
}

impl Worktree {
    fn new(name: &'static str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        if root.exists() {
            fs::remove_dir_all(&root).expect("the old copy can be removed");
        }
        for path in ["Makefile", "compose.yaml", COMPOSE_FILE, "scripts"] {
            copy(&repo_root().join(path), &root.join(path));
        }

        let docker = root.join("stand-ins/docker");
        fs::create_dir_all(root.join("stand-ins")).expect("the folder can be created");
        fs::write(&docker, DOCKER_STAND_IN).expect("the stand-in can be written");
        fs::set_permissions(&docker, fs::Permissions::from_mode(0o755))
            .expect("the stand-in can be made executable");
        Self { name, root }
    }

    /// Runs make test-db, which must end well, and gives the calls of docker.
    fn make_test_db(&self, run: &str) -> Vec<Call> {
        let calls_file = self.root.join("calls.txt");
        fs::write(&calls_file, "").expect("the calls can be cleared");
        let old_path = std::env::var("PATH").expect("PATH is set");
        let stand_ins = self.root.join("stand-ins");

        let output = Command::new("make")
            .arg("test-db")
            .current_dir(&self.root)
            .env("PATH", format!("{}:{old_path}", stand_ins.display()))
            .env("CALLS_FILE", &calls_file)
            .env_remove("COMPOSE_PROJECT_NAME")
            .env_remove("COMPOSE_FILE")
            // The test itself can be started by make, and that make hands down its options.
            .env_remove("MAKEFLAGS")
            .env_remove("MAKELEVEL")
            .stdin(Stdio::null())
            .output()
            .unwrap_or_else(|error| panic!("make does not start: {error}"));
        assert!(
            output.status.success(),
            "{run} ends with {}:\n{}{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );

        let calls = fs::read_to_string(&calls_file).expect("the calls can be read");
        calls.lines().map(Call::from_line).collect()
    }
}

// Files

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// Copies a file or a folder. A path that does not exist yet is left out.
fn copy(from: &Path, to: &Path) {
    if from.is_dir() {
        for entry in fs::read_dir(from).expect("the folder can be read") {
            let name = entry.expect("the entry can be read").file_name();
            copy(&from.join(&name), &to.join(&name));
        }
    } else if from.is_file() {
        let folder = to.parent().expect("a file is in a folder");
        fs::create_dir_all(folder).expect("the folder can be created");
        fs::copy(from, to).expect("the file can be copied");
    }
}

fn read_yaml(path: &Path) -> Value {
    let text = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("{} cannot be read: {error}", path.display()));
    serde_yaml_ng::from_str(&text)
        .unwrap_or_else(|error| panic!("{} is not valid YAML: {error}", path.display()))
}

fn assert_no_problems(subject: &str, problems: &[String]) {
    assert!(
        problems.is_empty(),
        "{subject} is not right:\n{}",
        problems.join("\n")
    );
}
