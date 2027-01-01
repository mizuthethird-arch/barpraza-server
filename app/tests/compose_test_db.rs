//! The MySQL of the tests: compose.test.yaml and `make test-db`.
//! The make test runs in two small copies of the repository. In them `docker` is a script
//! that only writes down how it was called, so no container starts.

use saphyr::{LoadableYamlNode, YamlOwned};
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const COMPOSE_FILE: &str = "compose.test.yaml";
const PROJECT: &str = "barpraza-test";

/// The network of the tests has one name in both compose files.
const NETWORK: &str = "barpraza-test";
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
/// The first FAILED_STARTS calls of `up` fail, as when another worktree starts at the same moment.
const DOCKER_STAND_IN: &str = r#"#!/bin/sh
IFS='	'
echo "$PWD	$COMPOSE_PROJECT_NAME	$COMPOSE_FILE	$*" >> "$CALLS_FILE"
case "	$*	" in *"	up	"*) ;; *) exit 0 ;; esac
start=$(grep -c '	up	' "$CALLS_FILE")
if [ "$start" -le "$FAILED_STARTS" ]; then
    echo "start $start: the container name is already in use" >&2
    exit 1
fi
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
    let mysql = at(&compose, &["services", SERVICE]);
    let mut problems = Vec::new();

    if text_at(&compose, &["name"]) != Some(PROJECT) {
        problems.push(format!("the project name is not {PROJECT}"));
    }
    let services = at(&compose, &["services"]).and_then(YamlOwned::as_mapping);
    if services.map_or(0, |list| list.len()) != 1 || is_empty(mysql) {
        problems.push(format!("{SERVICE} is not the one service"));
    }
    if text_at(&compose, &["services", SERVICE, "image"]) != Some(IMAGE) {
        problems.push(format!("the image is not {IMAGE}"));
    }

    if !texts(get(mysql, "tmpfs"))
        .iter()
        .any(|entry| is_data_in_memory(entry))
    {
        problems.push(format!("tmpfs has no {DATA_FOLDER} of 8 GB"));
    }

    // MySQL reads max_connections and max-connections as the same name.
    let options: Vec<String> = texts(get(mysql, "command"))
        .iter()
        .flat_map(|part| part.split_whitespace())
        .map(|option| option.replace('_', "-"))
        .collect();
    for option in OPTIONS {
        if !options.iter().any(|found| found == option) {
            problems.push(format!("the option {option} is missing"));
        }
    }

    let ports = texts(get(mysql, "ports"));
    if ports.is_empty() {
        problems.push("no port is published as text".to_string());
    }
    for port in ports {
        if !port.starts_with("127.0.0.1:") || !port.ends_with(":3306") {
            problems.push(format!("the port {port} is not 127.0.0.1:<port>:3306"));
        }
    }
    if !is_empty(get(mysql, "network_mode")) {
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

#[test]
fn data_folder_has_no_volume() {
    let compose = read_repo_yaml(COMPOSE_FILE);
    let mysql = at(&compose, &["services", SERVICE]);
    assert!(
        mysql.is_some_and(YamlOwned::is_mapping),
        "{COMPOSE_FILE} has no {SERVICE}"
    );
    let volumes = get(mysql, "volumes").and_then(YamlOwned::as_sequence);
    for volume in volumes.into_iter().flatten() {
        let folder = folder_of(volume);
        assert!(
            !Path::new(folder).starts_with(DATA_FOLDER),
            "{folder} is on a disk: {volume:?}"
        );
    }
}

#[test]
fn workspace_reaches_the_test_database() {
    let compose = read_repo_yaml("compose.yaml");
    let test_compose = read_repo_yaml(COMPOSE_FILE);
    let workspace = at(&compose, &["services", "workspace"]);
    let mysql = at(&test_compose, &["services", SERVICE]);

    let password = get(get(mysql, "environment"), "MYSQL_ROOT_PASSWORD")
        .and_then(YamlOwned::as_str)
        .expect("mysql-test has a root password");
    let expected = format!("mysql://root:{password}@{SERVICE}:3306");
    let url = get(get(workspace, "environment"), "BP_TEST_MYSQL_URL").and_then(YamlOwned::as_str);
    assert_eq!(url, Some(expected.as_str()), "BP_TEST_MYSQL_URL");

    for (name, service) in [("workspace", workspace), (SERVICE, mysql)] {
        assert!(
            texts(get(service, "networks")).contains(&"test"),
            "{name} is not on the network test"
        );
    }
    for (file, compose) in [("compose.yaml", &compose), (COMPOSE_FILE, &test_compose)] {
        let network = text_at(compose, &["networks", "test", "name"]);
        assert_eq!(network, Some(NETWORK), "the network test of {file}");
    }
}

#[test]
fn start_waits_until_mysql_answers() {
    let calls = Worktree::new("worktree-waits").make_test_db("make test-db");
    let starts = starts_of(&calls);
    assert!(!starts.is_empty(), "nothing is started: {calls:?}");
    for start in starts {
        assert!(start.has("--wait"), "it does not wait: {start:?}");
    }

    // The first start of MySQL has a temporary server, which answers on the socket only.
    let compose = read_repo_yaml(COMPOSE_FILE);
    let check = texts(at(&compose, &["services", SERVICE, "healthcheck", "test"])).join(" ");
    assert!(
        check.contains("127.0.0.1"),
        "the health check does not ask 127.0.0.1: {check}"
    );
}

#[test]
fn start_keeps_the_running_container() {
    let calls = Worktree::new("worktree-keeps").make_test_db("make test-db");
    let starts = starts_of(&calls);
    assert!(!starts.is_empty(), "nothing is started: {calls:?}");
    for start in starts {
        assert!(
            start.has("--no-recreate"),
            "another compose.test.yaml would empty the database: {start:?}"
        );
    }
}

#[test]
fn start_ignores_the_project_name_of_the_shell() {
    let worktree = Worktree::new("worktree-shell");
    let (output, calls) = worktree.run(&[("COMPOSE_PROJECT_NAME", "other")]);
    assert!(output.status.success(), "{}", text_of(&output));
    let containers: Vec<String> = calls.iter().filter_map(started_container).collect();
    assert_eq!(containers, [PROJECT]);
}

#[test]
fn start_tries_again_when_another_worktree_was_faster() {
    let worktree = Worktree::new("worktree-second");
    let (output, calls) = worktree.run(&[("FAILED_STARTS", "1")]);
    assert!(
        output.status.success(),
        "one failed start is the end: {}",
        text_of(&output)
    );
    assert_eq!(starts_of(&calls).len(), 2, "{calls:?}");
}

#[test]
fn start_gives_up_after_three_tries() {
    let worktree = Worktree::new("worktree-gives-up");
    let (output, calls) = worktree.run(&[("FAILED_STARTS", "100")]);
    let text = text_of(&output);
    assert_eq!(starts_of(&calls).len(), 3, "the number of tries: {text}");
    assert!(!output.status.success(), "the failure is hidden: {text}");
    assert!(
        text.contains("start 3: the container name is already in use"),
        "the error of the last try is missing: {text}"
    );
}

// compose.test.yaml

fn is_data_in_memory(entry: &str) -> bool {
    let Some((folder, options)) = entry.split_once(':') else {
        return false;
    };
    folder == DATA_FOLDER && options.split(',').any(|option| SIZES.contains(&option))
}

/// The folder in the container, of `source:/folder`, `/folder` or `target: /folder`.
fn folder_of(volume: &YamlOwned) -> &str {
    let text = volume.as_str().or(text_at(volume, &["target"]));
    let text = text.unwrap_or_else(|| panic!("the volume {volume:?} has no folder"));
    match text.split(':').collect::<Vec<_>>()[..] {
        [_, folder, ..] => folder,
        _ => text,
    }
}

/// Compose takes one text or a list of texts.
fn texts(value: Option<&YamlOwned>) -> Vec<&str> {
    match value {
        Some(YamlOwned::Sequence(list)) => list.iter().filter_map(YamlOwned::as_str).collect(),
        Some(value) => value.as_str().into_iter().collect(),
        None => Vec::new(),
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

    fn has(&self, word: &str) -> bool {
        self.arguments.iter().any(|argument| argument == word)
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
    if call.has("run") || call.has("create") {
        return Some(format!("a new one of {:?}", call.arguments));
    }
    (call.has("compose") && call.has("up")).then(|| project_of(call))
}

fn starts_of(calls: &[Call]) -> Vec<&Call> {
    let is_start = |call: &&Call| started_container(call).is_some();
    calls.iter().filter(is_start).collect()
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
    text_at(&compose, &["name"]).map(str::to_string)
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
        let (output, calls) = self.run(&[]);
        assert!(
            output.status.success(),
            "{run} ends with {}:\n{}",
            output.status,
            text_of(&output)
        );
        calls
    }

    /// Runs make test-db with these variables of the shell.
    fn run(&self, variables: &[(&str, &str)]) -> (Output, Vec<Call>) {
        let calls_file = self.root.join("calls.txt");
        fs::write(&calls_file, "").expect("the calls can be cleared");
        let old_path = std::env::var("PATH").expect("PATH is set");
        let stand_ins = self.root.join("stand-ins");

        let output = Command::new("make")
            .arg("test-db")
            .current_dir(&self.root)
            .env("PATH", format!("{}:{old_path}", stand_ins.display()))
            .env("CALLS_FILE", &calls_file)
            .env("FAILED_STARTS", "0")
            .env_remove("COMPOSE_PROJECT_NAME")
            .env_remove("COMPOSE_FILE")
            // The test itself can be started by make, and that make hands down its options.
            .env_remove("MAKEFLAGS")
            .env_remove("MAKELEVEL")
            .envs(variables.iter().copied())
            .stdin(Stdio::null())
            .output()
            .unwrap_or_else(|error| panic!("make does not start: {error}"));

        let calls = fs::read_to_string(&calls_file).expect("the calls can be read");
        (output, calls.lines().map(Call::from_line).collect())
    }
}

fn text_of(output: &Output) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    format!("{stdout}{stderr}")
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

fn read_repo_yaml(name: &str) -> YamlOwned {
    read_yaml(&repo_root().join(name))
}

fn read_yaml(path: &Path) -> YamlOwned {
    let text = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("{} cannot be read: {error}", path.display()));
    let documents = YamlOwned::load_from_str(&text)
        .unwrap_or_else(|error| panic!("{} is not valid YAML: {error}", path.display()));
    match <[YamlOwned; 1]>::try_from(documents) {
        Ok([document]) => document,
        Err(_) => panic!("{} is not one YAML document", path.display()),
    }
}

/// The value behind one key.
fn get<'a>(value: Option<&'a YamlOwned>, key: &str) -> Option<&'a YamlOwned> {
    value.and_then(|value| value.as_mapping_get(key))
}

/// The value behind several keys, one inside the other.
fn at<'a>(value: &'a YamlOwned, keys: &[&str]) -> Option<&'a YamlOwned> {
    keys.iter()
        .try_fold(value, |value, key| value.as_mapping_get(key))
}

fn text_at<'a>(value: &'a YamlOwned, keys: &[&str]) -> Option<&'a str> {
    at(value, keys).and_then(YamlOwned::as_str)
}

/// True when the key is missing or has no value.
fn is_empty(value: Option<&YamlOwned>) -> bool {
    value.is_none_or(YamlOwned::is_null)
}

fn assert_no_problems(subject: &str, problems: &[String]) {
    assert!(
        problems.is_empty(),
        "{subject} is not right:\n{}",
        problems.join("\n")
    );
}
