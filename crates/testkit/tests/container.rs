//! The workspace image and the Makefile.
//! The make tests run in a small copy of the repository. In it `docker` and `cargo` are
//! scripts that only write down how they were called, so no container and no build starts.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const DOCKERFILE: &str = "docker/workspace.Dockerfile";

const TARGETS: [&str; 7] = [
    "shell",
    "build",
    "unit",
    "integration",
    "coverage",
    "fmt",
    "lint",
];

/// The files that a make test copies. A local .env never leaves its place.
const COPIED_FILES: [&str; 3] = ["Makefile", "rust-toolchain.toml", "Cargo.toml"];

/// Parts of words that name a secret, in lower case.
const SECRET_WORDS: [&str; 8] = [
    "password",
    "passwd",
    "_pwd",
    "secret",
    "token",
    "_key",
    "apikey",
    "-----begin",
];

/// The settings of cargo that move target/ to another folder.
const TARGET_SETTINGS: [&str; 3] = ["CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR", "target-dir"];

/// Prints the variables that the last rule of the Makefile hands over.
const HELLO_SCRIPT: &str = r#"#!/bin/sh
echo "m=$m f=$f s=$s n=$n only=$only url=$url"
"#;

#[test]
fn workspace_image_is_pinned() {
    let dockerfile = read_text(DOCKERFILE);
    let commands = join_continued_lines(&dockerfile);
    let mut problems = Vec::new();

    let images = base_images(&commands);
    if images.is_empty() {
        problems.push("there is no FROM line".to_string());
    }
    for image in images {
        if !is_pinned(&image) {
            problems.push(format!(
                "{image} has no full version tag with a sha256 digest"
            ));
        }
    }

    match final_user(&commands) {
        None => problems.push("the last stage has no USER line".to_string()),
        Some(user) if user == "root" || user == "0" => {
            problems.push(format!("the image runs as {user}"));
        }
        Some(_) => {}
    }

    for (index, line) in dockerfile.lines().enumerate() {
        let line = line.to_lowercase();
        if SECRET_WORDS.iter().any(|word| line.contains(word)) {
            problems.push(format!("line {} names a password or a key", index + 1));
        }
    }

    if !commands.iter().any(|line| installs_libraries(line)) {
        problems.push("no apt-get install line names pkg-config and libssl-dev".to_string());
    }
    assert_no_problems(DOCKERFILE, &problems);
}

#[test]
fn make_targets_run_in_the_container() {
    let copy = RepoCopy::new("targets");
    // A target may look for the test files of the crate before it starts the container.
    copy.write("modules/identity/tests/unit_sample.rs", "");
    copy.write("modules/identity/tests/sample.rs", "");

    let mut problems = Vec::new();
    for target in TARGETS {
        copy.forget_calls();
        let output = copy.make(&[target, "m=identity"]);
        let calls = copy.calls();

        if !calls.iter().any(|call| runs_in_workspace(call)) {
            problems.push(format!(
                "make {target} does not call docker compose run --rm workspace. Calls: {calls:?}. Output: {}",
                text_of(&output).trim()
            ));
        }
        if calls.iter().any(|call| call.starts_with("cargo")) {
            problems.push(format!("make {target} calls cargo on the host: {calls:?}"));
        }
    }
    assert_no_problems("Makefile", &problems);
}

#[test]
fn each_worktree_has_its_own_target() {
    let mut problems = Vec::new();
    for name in [DOCKERFILE, "Makefile"] {
        let commands = join_continued_lines(&read_text(name));
        for line in commands.iter().filter(|line| mounts_a_folder(line)) {
            check_mount(name, line, &mut problems);
        }
        check_settings(name, &commands, &mut problems);
    }
    for name in compose_files() {
        let lines = join_continued_lines(&read_text(&name));
        for line in &lines {
            check_mount(&name, line, &mut problems);
        }
        check_settings(&name, &lines, &mut problems);
    }
    let cargo_config = ".cargo/config.toml";
    if repo_root().join(cargo_config).is_file() {
        let lines = join_continued_lines(&read_text(cargo_config));
        check_settings(cargo_config, &lines, &mut problems);
    }
    assert_no_problems("target/", &problems);
}

#[test]
fn make_runs_added_scripts() {
    let copy = RepoCopy::new("scripts");
    copy.write_script("scripts/make/hello.sh", HELLO_SCRIPT);
    copy.write_script("scripts/make/greetings/welcome.sh", HELLO_SCRIPT);
    copy.write_script("scripts/make/twin.sh", "#!/bin/sh\necho twin was started\n");
    copy.write_script(
        "scripts/make/greetings/twin.sh",
        "#!/bin/sh\necho twin was started\n",
    );
    let mut problems = Vec::new();

    for word in ["hello", "welcome"] {
        let output = copy.make(&[word, "m=x", "f=a", "s=b", "n=3", "only=c", "url=d"]);
        let text = text_of(&output);
        let has_variables = text
            .lines()
            .any(|line| line == "m=x f=a s=b n=3 only=c url=d");
        if !output.status.success() || !has_variables {
            problems.push(format!(
                "make {word} does not run its script with the variables: {text}"
            ));
        }
    }

    let unknown = copy.make(&["nothing"]);
    let text = text_of(&unknown);
    if unknown.status.code() != Some(2) {
        problems.push(format!("make nothing ends with {}, not 2", unknown.status));
    }
    let printed: Vec<&str> = text.split_whitespace().collect();
    for word in TARGETS.iter().chain(&["hello", "welcome", "twin"]) {
        if !printed.contains(word) {
            problems.push(format!("make nothing does not print the word {word}"));
        }
    }

    let twin = copy.make(&["twin"]);
    let text = text_of(&twin);
    if twin.status.code() != Some(2) || text.contains("twin was started") {
        problems.push("make twin runs, although two scripts have this name".to_string());
    }
    for path in ["scripts/make/twin.sh", "scripts/make/greetings/twin.sh"] {
        if !text.contains(path) {
            problems.push(format!("make twin does not print {path}"));
        }
    }
    assert_no_problems("Makefile", &problems);
}

// Dockerfile

/// The images from outside. A FROM line can also name an earlier stage of the same file.
fn base_images(commands: &[String]) -> Vec<String> {
    let mut stages: Vec<&str> = Vec::new();
    let mut images = Vec::new();
    for command in commands {
        let words: Vec<&str> = command
            .split_whitespace()
            .filter(|word| !word.starts_with("--"))
            .collect();
        if let ["FROM", image, rest @ ..] = words.as_slice() {
            if !stages.contains(image) {
                images.push(image.to_string());
            }
            stages.extend(rest.last());
        }
    }
    images
}

/// True for name:1.2.3@sha256:<64 hex digits>. More text may follow the version, as in 1.2.3-slim.
fn is_pinned(image: &str) -> bool {
    let Some((name_and_tag, digest)) = image.split_once("@sha256:") else {
        return false;
    };
    let last_part = name_and_tag.rsplit('/').next().unwrap_or(name_and_tag);
    let Some((_, tag)) = last_part.split_once(':') else {
        return false;
    };
    let version = tag.split('-').next().unwrap_or(tag);
    let numbers: Vec<&str> = version.split('.').collect();

    numbers.len() == 3
        && numbers.iter().all(|number| number.parse::<u32>().is_ok())
        && digest.len() == 64
        && digest.chars().all(|letter| letter.is_ascii_hexdigit())
}

/// The user of the last USER line in the last stage, without the group.
fn final_user(commands: &[String]) -> Option<&str> {
    commands
        .iter()
        .rev()
        .take_while(|command| !command.starts_with("FROM "))
        .find_map(|command| command.strip_prefix("USER "))
        .and_then(|user| user.trim().split(':').next())
}

fn installs_libraries(command: &str) -> bool {
    command.split(['&', ';']).any(|step| {
        // A package can carry a version, as in libssl-dev=3.0.
        let words: Vec<&str> = step
            .split_whitespace()
            .filter_map(|word| word.split('=').next())
            .collect();
        ["apt-get", "install", "pkg-config", "libssl-dev"]
            .iter()
            .all(|word| words.contains(word))
    })
}

// target/

fn mounts_a_folder(line: &str) -> bool {
    ["VOLUME", "--volume", "--mount", " -v"]
        .iter()
        .any(|word| line.contains(word))
}

fn check_mount(file: &str, line: &str, problems: &mut Vec<String>) {
    // `target: /some/path` is a word of compose, so only a path that ends in /target counts.
    let separators = [' ', ':', '=', ',', '"', '\'', '[', ']'];
    let is_target = |part: &str| part.trim_end_matches('/').ends_with("/target");
    if line.split(separators).any(is_target) {
        problems.push(format!("{file} mounts target/: {}", line.trim()));
    }
}

fn check_settings(file: &str, lines: &[String], problems: &mut Vec<String>) {
    for setting in TARGET_SETTINGS {
        if lines.iter().any(|line| line.contains(setting)) {
            problems.push(format!("{file} moves target/ with {setting}"));
        }
    }
}

fn compose_files() -> Vec<String> {
    let mut files = Vec::new();
    for folder in ["", "docker/"] {
        let entries = fs::read_dir(repo_root().join(folder)).into_iter().flatten();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let is_yaml = name.ends_with(".yaml") || name.ends_with(".yml");
            if name.contains("compose") && is_yaml {
                files.push(format!("{folder}{name}"));
            }
        }
    }
    files
}

// Makefile

fn runs_in_workspace(call: &str) -> bool {
    let words: Vec<&str> = call.split_whitespace().collect();
    let Some(run) = words.iter().position(|word| *word == "run") else {
        return false;
    };
    words.starts_with(&["docker", "compose"])
        && words[run..].contains(&"--rm")
        && words[run..].contains(&"workspace")
}

/// A folder with the Makefile and the files it may read, and with stand-ins for docker and cargo.
struct RepoCopy {
    root: PathBuf,
}

impl RepoCopy {
    /// Fails when the Makefile is missing. Each test uses its own name, so the copies never meet.
    fn new(name: &str) -> Self {
        read_text("Makefile");

        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        if root.exists() {
            fs::remove_dir_all(&root).expect("the old copy can be removed");
        }
        let copy = Self { root };
        for file in COPIED_FILES {
            if repo_root().join(file).is_file() {
                copy.write(file, &read_text(file));
            }
        }
        for program in ["docker", "cargo"] {
            let script = format!("#!/bin/sh\necho \"{program} $*\" >> \"$CALLS_FILE\"\n");
            copy.write_script(&format!("stand-ins/{program}"), &script);
        }
        copy.forget_calls();
        copy
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.root.join(path);
        let folder = path.parent().expect("a file is in a folder");
        fs::create_dir_all(folder).expect("the folder can be created");
        fs::write(path, text).expect("the file can be written");
    }

    fn write_script(&self, path: &str, text: &str) {
        self.write(path, text);
        fs::set_permissions(self.root.join(path), fs::Permissions::from_mode(0o755))
            .expect("the script can be made executable");
    }

    fn make(&self, arguments: &[&str]) -> Output {
        let old_path = std::env::var("PATH").expect("PATH is set");
        let stand_ins = self.root.join("stand-ins");
        Command::new("make")
            .args(arguments)
            .current_dir(&self.root)
            .env("PATH", format!("{}:{old_path}", stand_ins.display()))
            .env("CALLS_FILE", self.calls_file())
            // The test itself can be started by make, and that make hands down its options.
            .env_remove("MAKEFLAGS")
            .env_remove("MAKELEVEL")
            .stdin(Stdio::null())
            .output()
            .unwrap_or_else(|error| panic!("make does not start: {error}"))
    }

    fn calls_file(&self) -> PathBuf {
        self.root.join("calls.txt")
    }

    fn calls(&self) -> Vec<String> {
        let text = fs::read_to_string(self.calls_file()).expect("the calls can be read");
        text.lines().map(str::to_string).collect()
    }

    fn forget_calls(&self) {
        fs::write(self.calls_file(), "").expect("the calls can be cleared");
    }
}

fn text_of(output: &Output) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    format!("{stdout}{stderr}")
}

// Files

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read_text(path: &str) -> String {
    fs::read_to_string(repo_root().join(path))
        .unwrap_or_else(|error| panic!("{path} cannot be read: {error}"))
}

/// The lines without comments. A line that ends with \ and the next one become one line.
fn join_continued_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for line in text.lines() {
        if line.trim_start().starts_with('#') {
            continue;
        }
        match line.trim_end().strip_suffix('\\') {
            Some(start) => current.push_str(start),
            None => {
                current.push_str(line);
                lines.push(std::mem::take(&mut current));
            }
        }
    }
    lines
}

fn assert_no_problems(subject: &str, problems: &[String]) {
    assert!(
        problems.is_empty(),
        "{subject} is not right:\n{}",
        problems.join("\n")
    );
}
