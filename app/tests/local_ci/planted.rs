//! A planted machine: the repository `origin`, its clone `caller` with a branch, a home, a folder
//! for `mktemp` and the stand-ins. Nothing of it lies outside of one folder.

use std::error::Error;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Mutex, PoisonError};
use std::thread::sleep;
use std::time::Duration;

/// What a test and its helpers give back. The text says what is missing.
pub type Checked<T = ()> = Result<T, Box<dyn Error>>;

pub const SCRIPT: &str = "scripts/make/ci.sh";
pub const WORKFLOW: &str = ".github/workflows/ci.yml";
pub const HEADER: &str = "| Step | Result | Seconds |";
pub const COMMITTED_IMAGE: &str = "FROM committed\n";

/// The names of the planted steps with their words.
pub const STEPS: [(&str, &str); 3] = [
    ("The first", "one"),
    ("The second", "two"),
    ("The third", "three"),
];

/// Linux refuses to start a file that is open for writing. A program that another test starts
/// at the same moment would keep it open, so nothing starts while a program is written.
static PROGRAMS: Mutex<()> = Mutex::new(());

/// The stand-in for make. It gets no variable of the test, so the folder stands in its text.
/// It writes down what it sees, then it does what the test planted for its word.
const MAKE: &str = r#"#!/bin/sh
log='FOLDER/log'
[ "$#:$1:$2" = "3:-f:Makefile" ] || { echo "a wrong call: make $*"; exit 99; }
word=$3
echo "$word" >> "$log/calls"
pwd > "$log/$word.folder"
cat "/proc/$$/environ" > "$log/$word.environment"
cat "$GITHUB_STEP_SUMMARY" > "$log/$word.summary"
cat docker/workspace.Dockerfile > "$log/$word.image"
echo "output of $word"
if [ -f 'FOLDER/steps/'"$word" ]; then . 'FOLDER/steps/'"$word"; fi
"#;

/// How the script ended. `out` is the standard output alone, `text` is all that it printed.
#[derive(Debug)]
pub struct Run {
    pub code: Option<i32>,
    pub out: String,
    pub text: String,
}

impl Run {
    fn new(output: Output) -> Self {
        let out = String::from_utf8_lossy(&output.stdout).to_string();
        let errors = String::from_utf8_lossy(&output.stderr).to_string();
        Self {
            code: output.status.code(),
            text: format!("{out}{errors}"),
            out,
        }
    }

    pub fn last_line(&self) -> &str {
        self.out.lines().last().unwrap_or_default()
    }

    /// The name and the result of each step in the table. The seconds must be a number.
    pub fn rows(&self) -> Checked<Vec<(String, String)>> {
        let mut rows = Vec::new();
        let table = self.out.lines().skip_while(|line| *line != HEADER).skip(2);
        for line in table.take_while(|line| line.starts_with('|')) {
            let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
            let [name, result, seconds] = cells[..] else {
                return Err(format!("a row without three cells: {line}").into());
            };
            if seconds.parse::<u32>().is_err() {
                return Err(format!("no number of seconds: {line}").into());
            }
            rows.push((name.to_string(), result.to_string()));
        }
        Ok(rows)
    }
}

pub struct Planted {
    folder: PathBuf,
}

impl Planted {
    /// The caller stands on the branch `feature` with one commit more than dev.
    /// The name must be used by one test only, so the folders never meet.
    pub fn new(name: &str) -> Checked<Self> {
        let planted = Self::without_branch(name)?;
        planted.git("caller", &["switch", "--quiet", "--create", "feature"])?;
        planted.commit("caller", "branch.txt", "of the branch\n")?;
        Ok(planted)
    }

    /// The same, but the caller stands on dev and has nothing of its own.
    pub fn without_branch(name: &str) -> Checked<Self> {
        let script = repo_file(SCRIPT);
        if !script.exists() {
            return Err(format!("{SCRIPT} is missing").into());
        }
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("local-ci")
            .join(name);
        if folder.exists() {
            fs::remove_dir_all(&folder)?;
        }
        for name in ["home", "tmp", "stand-ins", "log", "steps", "origin"] {
            fs::create_dir_all(folder.join(name))?;
        }
        let planted = Self { folder };
        let make = MAKE.replace("FOLDER", &planted.path("").to_string_lossy());
        planted.program("stand-ins/make", &make)?;
        planted.program("stand-ins/docker", "#!/bin/sh\n")?;

        planted.program(&format!("origin/{SCRIPT}"), &fs::read_to_string(script)?)?;
        planted.write("origin/.gitignore", "ignored.txt\n")?;
        planted.write("origin/shared.txt", "the same for all\n")?;
        planted.write("origin/docker/workspace.Dockerfile", COMMITTED_IMAGE)?;
        planted.git("origin", &["init", "--quiet", "--initial-branch=dev"])?;
        planted.commit("origin", WORKFLOW, &workflow(&STEPS))?;
        planted.git("", &["clone", "--quiet", "origin", "caller"])?;
        Ok(planted)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        // Without a name there must be no slash at the end.
        match name {
            "" => self.folder.clone(),
            _ => self.folder.join(name),
        }
    }

    pub fn write(&self, path: &str, text: &str) -> Checked {
        let file = self.path(path);
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        Ok(fs::write(file, text)?)
    }

    pub fn program(&self, path: &str, text: &str) -> Checked {
        let _nothing_starts = PROGRAMS.lock().unwrap_or_else(PoisonError::into_inner);
        self.write(path, text)?;
        let rights = fs::Permissions::from_mode(0o755);
        Ok(fs::set_permissions(self.path(path), rights)?)
    }

    /// What the stand-in for make does at this word, as lines of sh.
    pub fn step(&self, word: &str, lines: &str) -> Checked {
        self.write(&format!("steps/{word}"), lines)
    }

    // git

    /// Runs the real git in this folder of the machine and gives what it printed.
    pub fn git(&self, folder: &str, arguments: &[&str]) -> Checked<String> {
        let mut command = Command::new("git");
        command
            .args(["-c", "user.name=planted"])
            .args(["-c", "user.email=planted@users.noreply.github.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(arguments)
            .current_dir(self.path(folder))
            .env("HOME", self.path(""))
            .env("GIT_CONFIG_NOSYSTEM", "1");
        let output = start(&mut command)?.wait_with_output()?;
        let run = Run::new(output);
        if run.code == Some(0) {
            Ok(run.out)
        } else {
            Err(format!("git {arguments:?} failed: {}", run.text).into())
        }
    }

    /// Writes a file, commits everything and gives the 40 digits of the commit.
    pub fn commit(&self, folder: &str, file: &str, text: &str) -> Checked<String> {
        self.write(&format!("{folder}/{file}"), text)?;
        self.git(folder, &["add", "--all"])?;
        self.git(folder, &["commit", "--quiet", "--message", file])?;
        self.head(folder)
    }

    pub fn head(&self, folder: &str) -> Checked<String> {
        let head = self.git(folder, &["rev-parse", "HEAD"])?;
        Ok(head.trim().to_string())
    }

    // Runs

    /// Any program as the caller starts it: in the root of the repository, with the stand-ins
    /// in front of the PATH and no other variable of this machine.
    fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(self.path("caller"))
            .env_clear()
            .env("PATH", self.search_path())
            .env("HOME", self.path("home"))
            .env("TMPDIR", self.path("tmp"));
        command
    }

    pub fn search_path(&self) -> String {
        let old = std::env::var("PATH").unwrap_or_default();
        format!("{}:{old}", self.path("stand-ins").display())
    }

    pub fn script(&self) -> Command {
        self.command(self.path("caller").join(SCRIPT))
    }

    pub fn run(&self) -> Checked<Run> {
        self.run_as(&mut self.script())
    }

    pub fn run_with(&self, variables: &[(&str, &str)]) -> Checked<Run> {
        self.run_as(self.script().envs(variables.iter().copied()))
    }

    pub fn run_as(&self, command: &mut Command) -> Checked<Run> {
        self.write("log/calls", "")?;
        Ok(Run::new(start(command)?.wait_with_output()?))
    }

    /// Sends Ctrl-C to the script and its steps as soon as a step has written `log/waits`.
    pub fn interrupt(&self) -> Checked<Run> {
        // A test that was started in the background ignores Ctrl-C and would hand that on.
        let mut command = self.command("env");
        command
            .arg("--default-signal=INT")
            .arg(self.path("caller").join(SCRIPT))
            .process_group(0);
        let child = start(&mut command)?;
        for _ in 0..300 {
            if self.path("log/waits").exists() {
                break;
            }
            sleep(Duration::from_millis(100));
        }
        let waits = self.path("log/waits").exists();
        // The image of the workspace has no program `kill`, but every shell has the word.
        let order = format!("kill -INT -- -{}", child.id());
        Command::new("bash").args(["-c", &order]).status()?;
        let run = Run::new(child.wait_with_output()?);
        if waits {
            Ok(run)
        } else {
            Err(format!("the step that waits never started: {}", run.text).into())
        }
    }

    // What the stand-ins saw

    /// The words of make in the order of their calls.
    pub fn calls(&self) -> Checked<Vec<String>> {
        let calls = fs::read_to_string(self.path("log/calls"))?;
        Ok(calls.lines().map(str::to_string).collect())
    }

    /// What the step of this word wrote down, such as `folder` or `image`.
    pub fn seen(&self, word: &str, what: &str) -> Checked<String> {
        let file = self.path(&format!("log/{word}.{what}"));
        fs::read_to_string(&file).map_err(|error| format!("{}: {error}", file.display()).into())
    }

    /// What lies in the folder in which `mktemp -d` makes its folders.
    pub fn left_over(&self) -> Checked<Vec<PathBuf>> {
        let entries = fs::read_dir(self.path("tmp"))?;
        Ok(entries.flatten().map(|entry| entry.path()).collect())
    }

    /// What is wrong with a run that had to stop before its first step.
    pub fn problems_of_stop(&self, run: &Run, code: i32, message: &str) -> Checked<Vec<String>> {
        let mut problems = Vec::new();
        if run.code != Some(code) {
            problems.push(format!(
                "ends with {:?}, not {code}: {}",
                run.code, run.text
            ));
        }
        if !run.text.contains(message) {
            problems.push(format!("does not say {message:?}: {}", run.text));
        }
        let calls = self.calls()?;
        if !calls.is_empty() {
            problems.push(format!("started the steps {calls:?}"));
        }
        Ok(problems)
    }
}

fn start(command: &mut Command) -> io::Result<Child> {
    let _nothing_is_written = PROGRAMS.lock().unwrap_or_else(PoisonError::into_inner);
    command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

pub fn repo_file(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(path)
}

/// A workflow in the form of the real one, with these names and words.
pub fn workflow(steps: &[(&str, &str)]) -> String {
    let lines =
        |(name, word): &(&str, &str)| step_of(name, &format!("run: make -f Makefile {word}"));
    workflow_of(&steps.iter().map(lines).collect::<String>())
}

/// One step, with this line as its last one.
pub fn step_of(name: &str, line: &str) -> String {
    format!("\n      - name: {name}\n        if: ${{{{ !cancelled() }}}}\n        {line}\n")
}

/// The checkout and behind it these steps.
pub fn workflow_of(steps: &str) -> String {
    format!(
        "name: ci\n\non:\n  pull_request:\n    branches: [dev, main]\n\njobs:\n  ci:\n    \
         name: ci\n    runs-on: ubuntu-24.04\n    defaults:\n      run:\n        shell: bash\n    \
         steps:\n      - name: Checkout\n        \
         uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1\n        \
         with:\n          fetch-depth: 0\n{steps}"
    )
}

#[track_caller]
pub fn assert_no_problems(problems: &[String]) {
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
