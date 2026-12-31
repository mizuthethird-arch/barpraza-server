//! Small planted repositories in a temp folder. The scripts of the CI run in them, with
//! stand-ins for cargo, docker and make in front of the PATH. git and gitleaks are real.
//! A helper never panics: it gives a text that says what is missing, and the test ends with it.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, PoisonError};

/// What a test and its helpers give back. The text says what is missing.
pub type Checked<T = ()> = Result<T, String>;

pub const SCRIPTS: &str = "scripts/make/ci";

/// An address that the check of the commits accepts.
pub const GOOD_ADDRESS: &str = "dev@users.noreply.github.com";

/// Linux refuses to start a file that is open for writing. A program that another test starts
/// at the same moment would keep it open, so nothing starts while a program is written.
static PROGRAMS: Mutex<()> = Mutex::new(());

/// How a script or a word of make ended, with all it printed.
#[derive(Debug)]
pub struct Run {
    pub code: Option<i32>,
    pub text: String,
}

impl Run {
    pub fn is_green(&self) -> bool {
        self.code == Some(0)
    }

    /// Ended by itself with another number than 0. A run that was killed is not red.
    pub fn is_red(&self) -> bool {
        self.code.is_some_and(|code| code != 0)
    }
}

/// A folder of its own for each test, with a repository, a home and stand-ins.
pub struct Planted {
    folder: PathBuf,
}

impl Planted {
    /// The name must be used by one test only, so the folders never meet.
    pub fn new(name: &str) -> Checked<Self> {
        let folder = temp_folder().join(name);
        if folder.exists() {
            fs::remove_dir_all(&folder).map_err(|error| cannot("remove", &folder, &error))?;
        }
        let planted = Self { folder };
        for name in ["repository", "home", "stand-ins", "answers"] {
            let path = planted.folder.join(name);
            fs::create_dir_all(&path).map_err(|error| cannot("create", &path, &error))?;
        }
        planted.forget_calls()?;
        Ok(planted)
    }

    /// The same with an empty git repository in it.
    pub fn with_git(name: &str) -> Checked<Self> {
        let planted = Self::new(name)?;
        planted.git(&["init", "--quiet", "--initial-branch=dev"])?;
        Ok(planted)
    }

    pub fn root(&self) -> PathBuf {
        self.folder.join("repository")
    }

    // Files

    pub fn write(&self, path: &str, content: impl AsRef<[u8]>) -> Checked {
        write_file(&self.root().join(path), content.as_ref())
    }

    /// Copies a file of this repository to the same place in the planted one.
    pub fn copy(&self, path: &str) -> Checked {
        self.write(path, read_repo_text(path)?)
    }

    pub fn write_program(&self, path: &str, text: &str) -> Checked {
        write_program(&self.root().join(path), text)
    }

    // git

    /// Runs the real git and gives what it printed.
    pub fn git(&self, arguments: &[&str]) -> Checked<String> {
        self.git_as(GOOD_ADDRESS, GOOD_ADDRESS, arguments)
    }

    /// Runs the real git with these addresses of the author and the committer.
    pub fn git_as(&self, author: &str, committer: &str, arguments: &[&str]) -> Checked<String> {
        let mut command = self.command("git");
        command
            .args(arguments)
            // Never a stand-in: only the script under test gets one.
            .env("PATH", old_path())
            .env("GIT_AUTHOR_NAME", "planted author")
            .env("GIT_AUTHOR_EMAIL", author)
            .env("GIT_COMMITTER_NAME", "planted committer")
            .env("GIT_COMMITTER_EMAIL", committer);
        let run = start(command).map_err(|error| format!("git is missing: {error}"))?;
        if run.is_green() {
            Ok(run.text)
        } else {
            Err(format!("git {arguments:?} failed: {}", run.text))
        }
    }

    /// Commits all files as they are and gives the 40 digits of the commit.
    pub fn commit(&self, message: &str) -> Checked<String> {
        self.commit_as(GOOD_ADDRESS, GOOD_ADDRESS, message)
    }

    pub fn commit_as(&self, author: &str, committer: &str, message: &str) -> Checked<String> {
        self.git(&["add", "--all"])?;
        let commit = ["commit", "--quiet", "--allow-empty", "--message", message];
        self.git_as(author, committer, &commit)?;
        self.head()
    }

    /// Merges a branch with a merge commit of its own.
    pub fn merge(&self, branch: &str, message: &str) -> Checked<String> {
        self.git(&["merge", "--quiet", "--no-ff", "--message", message, branch])?;
        self.head()
    }

    pub fn head(&self) -> Checked<String> {
        Ok(self.git(&["rev-parse", "HEAD"])?.trim().to_string())
    }

    // Stand-ins

    /// Puts a program with this name in front of the PATH.
    pub fn stand_in(&self, program: &str, text: &str) -> Checked {
        write_program(&self.folder.join("stand-ins").join(program), text)
    }

    /// What a stand-in prints and how it ends when it is asked for this key.
    pub fn answer(&self, key: &str, text: &str, code: i32) -> Checked {
        let answers = self.folder.join("answers");
        write_file(&answers.join(format!("{key}.txt")), text.as_bytes())?;
        write_file(
            &answers.join(format!("{key}.code")),
            code.to_string().as_bytes(),
        )
    }

    /// Takes a planted answer away again.
    pub fn forget_answer(&self, key: &str) -> Checked {
        for end in ["txt", "code"] {
            let file = self.folder.join("answers").join(format!("{key}.{end}"));
            fs::remove_file(&file).map_err(|error| cannot("remove", &file, &error))?;
        }
        Ok(())
    }

    /// One line for each call of a stand-in.
    pub fn calls(&self) -> Checked<Vec<String>> {
        let text = read_text(&self.calls_file())?;
        Ok(text.lines().map(str::to_string).collect())
    }

    pub fn forget_calls(&self) -> Checked {
        write_file(&self.calls_file(), b"")
    }

    fn calls_file(&self) -> PathBuf {
        self.folder.join("calls.txt")
    }

    // Runs

    /// Runs a script of the CI by its full path in the planted repository.
    /// More words may follow its name, such as `ci-tests.sh unit`.
    pub fn run_script(&self, script: &str, variables: &[(&str, &str)]) -> Checked<Run> {
        let (name, words) = script.split_once(' ').unwrap_or((script, ""));
        let path = format!("{SCRIPTS}/{name}");
        read_repo_text(&path)?;
        // All of them, because one script may read another one that lies beside it.
        for name in repo_scripts()? {
            let path = format!("{SCRIPTS}/{name}");
            self.write_program(&path, &read_repo_text(&path)?)?;
        }
        let mut command = self.command(self.root().join(&path));
        command
            .args(words.split_whitespace())
            .envs(variables.iter().copied());
        start(command).map_err(|error| format!("{path} does not start: {error}"))
    }

    /// Runs a script that writes to the summary, and gives the run and the new summary.
    /// The summary has a line already, because a step before this one wrote it.
    pub fn run_with_summary(
        &self,
        name: &str,
        variables: &[(&str, &str)],
    ) -> Checked<(Run, String)> {
        let file = self.new_summary()?;
        let path = file.to_string_lossy();
        let mut variables = variables.to_vec();
        variables.push(("GITHUB_STEP_SUMMARY", &path));
        let run = self.run_script(name, &variables)?;

        let text = read_text(&file)?;
        let Some(added) = text.strip_prefix(SUMMARY_BEFORE) else {
            return Err(format!(
                "{name} removes the summary of the steps before: {text}"
            ));
        };
        Ok((run, added.to_string()))
    }

    /// The file that GitHub gives to a step for its summary. It lies outside the repository.
    pub fn new_summary(&self) -> Checked<PathBuf> {
        let file = self.folder.join("summary.md");
        write_file(&file, SUMMARY_BEFORE.as_bytes())?;
        Ok(file)
    }

    /// Runs `make -f Makefile` with these words in the planted repository.
    pub fn make(&self, words: &[&str], variables: &[(&str, &str)]) -> Checked<Run> {
        let mut command = self.command("make");
        command
            .args(["-f", "Makefile"])
            .args(words)
            .envs(variables.iter().copied());
        start(command).map_err(|error| format!("make is missing: {error}"))
    }

    /// A command in the planted repository that knows nothing of the machine but its PATH.
    fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let stand_ins = self.folder.join("stand-ins");
        let mut command = Command::new(program);
        command
            .current_dir(self.root())
            .env_clear()
            .env("PATH", format!("{}:{}", stand_ins.display(), old_path()))
            .env("HOME", self.folder.join("home"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            // A planted folder without git must not find the repository around it.
            .env("GIT_CEILING_DIRECTORIES", &self.folder)
            .env("CALLS_FILE", self.calls_file())
            .env("ANSWERS", self.folder.join("answers"));
        command
    }
}

const SUMMARY_BEFORE: &str = "The summary of an earlier step.\n";

/// Fails when a tool that is used for real is not on this machine.
pub fn need_tool(name: &str, argument: &str) -> Checked {
    let mut command = Command::new(name);
    command.arg(argument);
    match start(command) {
        Ok(run) if run.is_green() => Ok(()),
        Ok(run) => Err(format!("{name} {argument} failed: {}", run.text)),
        Err(error) => Err(format!("{name} is missing: {error}")),
    }
}

fn start(mut command: Command) -> io::Result<Run> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = {
        let _nothing_is_written = PROGRAMS.lock().unwrap_or_else(PoisonError::into_inner);
        command.spawn()?
    };
    let output = child.wait_with_output()?;
    Ok(Run {
        code: output.status.code(),
        text: text_of(&output),
    })
}

fn text_of(output: &Output) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    format!("{stdout}{stderr}")
}

fn old_path() -> String {
    std::env::var("PATH").unwrap_or_default()
}

// Files

pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The folders of all crates of this repository.
pub fn repo_crates() -> Checked<Vec<String>> {
    let mut folders = vec!["app".to_string()];
    for parent in ["crates", "modules"] {
        let entries = fs::read_dir(repo_root().join(parent))
            .map_err(|error| cannot("read", Path::new(parent), &error))?;
        for entry in entries.flatten() {
            folders.push(format!("{parent}/{}", entry.file_name().to_string_lossy()));
        }
    }
    Ok(folders)
}

/// The names of all scripts of the CI, also of those that a later task adds.
pub fn repo_scripts() -> Checked<Vec<String>> {
    let entries =
        fs::read_dir(repo_root().join(SCRIPTS)).map_err(|_| format!("{SCRIPTS} is missing"))?;
    let names = entries.flatten().map(|entry| entry.file_name());
    Ok(names
        .map(|name| name.to_string_lossy().to_string())
        .collect())
}

fn temp_folder() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join("platform-ci")
}

/// Reads a file of this repository.
pub fn read_repo_text(path: &str) -> Checked<String> {
    let file = repo_root().join(path);
    if !file.exists() {
        return Err(format!("{path} is missing"));
    }
    read_text(&file)
}

fn read_text(path: &Path) -> Checked<String> {
    fs::read_to_string(path).map_err(|error| cannot("read", path, &error))
}

fn write_file(path: &Path, content: &[u8]) -> Checked {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(|error| cannot("create", folder, &error))?;
    }
    fs::write(path, content).map_err(|error| cannot("write", path, &error))
}

fn write_program(path: &Path, text: &str) -> Checked {
    let _nothing_starts = PROGRAMS.lock().unwrap_or_else(PoisonError::into_inner);
    write_file(path, text.as_bytes())?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
        .map_err(|error| cannot("make executable", path, &error))
}

fn cannot(what: &str, path: &Path, error: &io::Error) -> String {
    format!("cannot {what} {}: {error}", path.display())
}

// Checks

/// A line of the output that starts with `::` is an order to GitHub.
#[track_caller]
pub fn assert_no_orders(what: &str, text: &str) {
    let order = text
        .lines()
        .find(|line| line.trim_start().starts_with("::"));
    assert_eq!(order, None, "{what}: the output holds an order to GitHub");
}

#[track_caller]
pub fn assert_no_problems(subject: &str, problems: &[String]) {
    assert!(
        problems.is_empty(),
        "{subject} is not right:\n{}",
        problems.join("\n")
    );
}
