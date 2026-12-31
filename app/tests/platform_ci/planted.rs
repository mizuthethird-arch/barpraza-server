//! Small planted repositories in a temp folder. The scripts of the CI run in them, with
//! stand-ins for cargo, docker and make in front of the PATH. git and gitleaks are real.
//! A helper never panics: it gives a text that says what is missing, and the test ends with it.

use std::fs;
use std::io;
use std::os::unix::fs::{PermissionsExt, symlink};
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

/// What GitHub tells every step. No check may ask where it runs, so nothing changes with them.
const VARIABLES_OF_GITHUB: [(&str, &str); 8] = [
    ("CI", "true"),
    ("GITHUB_ACTIONS", "true"),
    ("GITHUB_EVENT_NAME", "pull_request"),
    ("GITHUB_REF", "refs/pull/7/merge"),
    ("GITHUB_WORKFLOW", "ci"),
    ("RUNNER_ENVIRONMENT", "github-hosted"),
    ("RUNNER_OS", "Linux"),
    ("LANG", "C.UTF-8"),
];

/// Files with which one step changes all later ones. No check may write to them.
const FILES_OF_GITHUB: [&str; 3] = ["GITHUB_ENV", "GITHUB_PATH", "GITHUB_OUTPUT"];

/// A step before this one wrote it, and it has to stay.
const SUMMARY_BEFORE: &str = "The summary of an earlier step.\n";

/// Prints the planted answer and ends with its code, under the name of any program.
pub const ANSWERS: &str = r#"#!/bin/sh
name=${0##*/}
echo "$name $*" >> "$CALLS_FILE"
cat "$ANSWERS/$name.txt" >&2
exit "$(cat "$ANSWERS/$name.code")"
"#;

/// Writes down each call and ends as the real git, but the call with the number in GIT_FAILS
/// fails after it printed everything. A folder can be made only once, so two calls at the same
/// moment never get the same number.
const GIT_THAT_FAILS_ONCE: &str = r#"#!/bin/sh
PATH=${PATH#*:}
printf '%s\n' "$(echo "git $*" | tr '\n' ' ')" >> "$CALLS_FILE"
number=1
while ! mkdir "$NUMBERS/$number" 2>/dev/null; do number=$((number + 1)); done
git "$@"
code=$?
[ "$number" != "$GIT_FAILS" ] || { echo "fatal: a planted git error" >&2; exit 128; }
exit "$code"
"#;

/// How a script or a word of make ended, with all it printed and what it added to the summary.
#[derive(Debug)]
pub struct Run {
    pub code: Option<i32>,
    pub text: String,
    pub summary: String,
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
        let planted = Self {
            folder: temp_folder().join(name),
        };
        planted.empty_folder("")?;
        for name in ["repository", "home", "stand-ins", "answers"] {
            planted.empty_folder(name)?;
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

    fn empty_folder(&self, name: &str) -> Checked<PathBuf> {
        let folder = self.folder.join(name);
        if folder.exists() {
            fs::remove_dir_all(&folder).map_err(|error| cannot("remove", &folder, &error))?;
        }
        fs::create_dir_all(&folder).map_err(|error| cannot("create", &folder, &error))?;
        Ok(folder)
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
    pub fn commit(&self, message: impl AsRef<[u8]>) -> Checked<String> {
        self.commit_as(GOOD_ADDRESS, GOOD_ADDRESS, message)
    }

    /// The message comes from a file, so it may be long and may hold any byte.
    pub fn commit_as(
        &self,
        author: &str,
        committer: &str,
        message: impl AsRef<[u8]>,
    ) -> Checked<String> {
        self.git(&["add", "--all"])?;
        let file = self.folder.join("message.txt");
        write_file(&file, message.as_ref())?;
        let file = format!("--file={}", file.display());
        let as_it_is = [
            "--cleanup=verbatim",
            "--allow-empty-message",
            "--allow-empty",
        ];
        let commit = [&["commit", "--quiet", &file], &as_it_is[..]].concat();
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

    /// Runs a script of the CI as GitHub does it, with a file for the summary.
    /// More words may follow its name, such as `ci-tests.sh unit`.
    pub fn run_script(&self, script: &str, variables: &[(&str, &str)]) -> Checked<Run> {
        self.run_script_with(script, variables, true)
    }

    /// Runs a script by its full path in the planted repository, with or without a summary.
    pub fn run_script_with(
        &self,
        script: &str,
        variables: &[(&str, &str)],
        has_summary: bool,
    ) -> Checked<Run> {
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
        self.run(command, script, has_summary)
    }

    /// Runs `make -f Makefile` with these words in the planted repository.
    pub fn make(
        &self,
        words: &[&str],
        variables: &[(&str, &str)],
        has_summary: bool,
    ) -> Checked<Run> {
        let mut command = self.command("make");
        command
            .args(["-f", "Makefile"])
            .args(words)
            .envs(variables.iter().copied());
        self.run(command, &format!("make {}", words.join(" ")), has_summary)
    }

    fn run(&self, mut command: Command, what: &str, has_summary: bool) -> Checked<Run> {
        let summary = self.summary_file();
        write_file(&summary, SUMMARY_BEFORE.as_bytes())?;
        if has_summary {
            command.env("GITHUB_STEP_SUMMARY", &summary);
        }
        for name in FILES_OF_GITHUB {
            write_file(&self.folder.join(name), b"")?;
            command.env(name, self.folder.join(name));
        }
        // The calls of a stand-in are counted from 1 in each run.
        self.empty_folder("numbers")?;
        let mut run = start(command).map_err(|error| format!("{what} does not start: {error}"))?;

        for name in FILES_OF_GITHUB {
            let text = read_text(&self.folder.join(name))?;
            if !text.is_empty() {
                return Err(format!("{what} writes to {name}: {text}"));
            }
        }
        let text = read_text(&summary)?;
        run.summary = text
            .strip_prefix(SUMMARY_BEFORE)
            .ok_or_else(|| format!("{what} removes the summary of the steps before: {text}"))?
            .to_string();
        Ok(run)
    }

    /// The file that GitHub gives to a step for its summary. It lies outside the repository.
    pub fn summary_file(&self) -> PathBuf {
        self.folder.join("summary.md")
    }

    /// The PATH of a machine without this tool: a folder with a link to every other program.
    pub fn path_without(&self, tool: &str) -> Checked<String> {
        let folder = self.empty_folder(&format!("without-{tool}"))?;
        let mut places = vec![self.folder.join("stand-ins")];
        places.extend(std::env::split_paths(&old_path()));
        for place in places {
            for program in fs::read_dir(place).into_iter().flatten().flatten() {
                let link = folder.join(program.file_name());
                // The first program of a name wins, as in the PATH.
                if program.file_name() != tool && link.symlink_metadata().is_err() {
                    symlink(program.path(), &link)
                        .map_err(|error| cannot("link", &link, &error))?;
                }
            }
        }
        Ok(folder.to_string_lossy().to_string())
    }

    // Checks

    /// Red with a summary and without one. Gives the run with it.
    #[track_caller]
    pub fn assert_red(&self, what: &str, script: &str, variables: &[(&str, &str)]) -> Checked<Run> {
        let run = self.run_script(script, variables)?;
        assert!(run.is_red(), "{what} is not red: {}", run.text);
        let without = self.run_script_with(script, variables, false)?;
        assert!(
            without.is_red(),
            "{what} is not red without a summary: {}",
            without.text
        );
        Ok(run)
    }

    #[track_caller]
    pub fn assert_red_without(&self, tool: &str, script: &str) -> Checked {
        let path = self.path_without(tool)?;
        self.assert_red(
            &format!("{tool} is missing, and {script}"),
            script,
            &[("PATH", &path)],
        )?;
        Ok(())
    }

    /// Lets each single call of git fail, one after the other. The script has to be green
    /// before that, so it gets to its last call.
    #[track_caller]
    pub fn assert_each_call_of_git_counts(&self, script: &str, start: &str) -> Checked {
        self.stand_in("git", GIT_THAT_FAILS_ONCE)?;
        self.forget_calls()?;
        let run = self.run_script(script, &[("CI_START", start), ("GIT_FAILS", "0")])?;
        assert!(
            run.is_green(),
            "git works and {script} is red: {}",
            run.text
        );
        let calls = self.calls()?;
        assert!(!calls.is_empty(), "{script} does not call git");
        for (index, call) in calls.iter().enumerate() {
            let number = (index + 1).to_string();
            let what = format!("call {number} of git failed ({call}), and {script}");
            let variables = [("CI_START", start), ("GIT_FAILS", &number)];
            self.assert_red(&what, script, &variables)?;
        }
        Ok(())
    }

    /// A command in the planted repository that knows nothing of the machine but its PATH.
    fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let stand_ins = self.folder.join("stand-ins");
        let mut command = Command::new(program);
        command
            .current_dir(self.root())
            .env_clear()
            .env("PATH", format!("{}:{}", stand_ins.display(), old_path()))
            .envs(VARIABLES_OF_GITHUB)
            .env("HOME", self.folder.join("home"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            // A planted folder without git must not find the repository around it.
            .env("GIT_CEILING_DIRECTORIES", &self.folder)
            .env("CALLS_FILE", self.calls_file())
            .env("ANSWERS", self.folder.join("answers"))
            .env("NUMBERS", self.folder.join("numbers"));
        command
    }
}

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
        summary: String::new(),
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

// Texts and checks

/// More text than a pipe holds. A search that ends at its hit loses the hit in it:
/// `printf "$text" | grep -q` fails, because printf cannot write the rest.
pub fn long_text() -> String {
    "one more line of the output\n".repeat(12_000)
}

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
