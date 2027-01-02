//! `ci-tests.sh <kind>`: each kind of test runs in a step of its own, once with default
//! threads and once with one. `cargo` is a stand-in that runs a planted workspace.

use std::fs;
use std::os::unix::fs::symlink;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::planted::{Checked, Planted, Run, assert_no_orders, long_text, rows};

const HEADER: &str = "| Kind | Files | Tests | Result |";

const KINDS: [&str; 4] = ["unit", "integration", "smoke", "e2e"];

/// What the planted workspace tests, with the kind it belongs to. The first line of each file
/// is the number of its tests. `doc-tests` stands for the tests in the documentation of a crate.
const TESTS: [(&str, &str); 25] = [
    ("unit", "app/src/lib.rs"),
    ("unit", "app/src/main.rs"),
    ("unit", "crates/kernel/src/lib.rs"),
    ("unit", "modules/venue/src/lib.rs"),
    ("unit", "modules/bare/src/main.rs"),
    ("unit", "app/src/bin/tool.rs"),
    ("unit", "crates/kernel/src/bin/deep/main.rs"),
    ("unit", "crates/kernel/doc-tests"),
    ("unit", "crates/kernel/tests/unit_rules.rs"),
    ("unit", "modules/venue/tests/unit_prices/main.rs"),
    ("smoke", "app/tests/smoke.rs"),
    ("smoke", "crates/kernel/tests/smoke.rs"),
    ("smoke", "modules/venue/tests/smoke/main.rs"),
    ("e2e", "app/tests/e2e_order.rs"),
    ("e2e", "modules/venue/tests/e2e_bill/main.rs"),
    ("integration", "crates/kernel/tests/errors.rs"),
    ("integration", "modules/venue/tests/errors.rs"),
    ("integration", "modules/venue/tests/races/main.rs"),
    // Names that only look like another kind.
    ("integration", "app/tests/unit.rs"),
    ("integration", "app/tests/units.rs"),
    ("integration", "app/tests/my_unit_rules.rs"),
    ("integration", "app/tests/smoke_login.rs"),
    ("integration", "app/tests/my_smoke.rs"),
    ("integration", "app/tests/e2e.rs"),
    ("integration", "app/tests/my_e2e_order.rs"),
];

/// Shared code of the tests with its text. cargo does not run it.
const HELPERS: [(&str, &str); 5] = [
    ("crates/kernel/tests/common/mod.rs", ""),
    ("crates/kernel/tests/unit_data/mod.rs", "mod rows;\n"),
    ("crates/kernel/tests/unit_data/rows.rs", ""),
    ("app/tests/e2e_data/mod.rs", ""),
    ("modules/venue/tests/smoke_data/table.sql", ""),
];

/// The lines that name the shared code, each in a test file.
const MOD_LINES: [(&str, &str); 3] = [
    ("crates/kernel/tests/smoke.rs", "mod common;\n"),
    ("crates/kernel/tests/smoke.rs", "mod unit_data;\n"),
    ("app/tests/smoke.rs", "mod e2e_data;\n"),
];

/// Chooses the files as cargo does and writes down each one that runs. With one thread it
/// prints twice the number of tests, so the two runs can be told apart.
/// cargo prints the names of the files to stderr, and the tests print to stdout.
/// A test plants a fault with the answer `<threads>/<file>`: another result line, `did not
/// run`, `another file ran: <path>` or `error: ...`. Each answer is used only one time, so a
/// script that tries a red test again sees it green. A code below zero is a signal.
/// With `--no-run` it only builds, and the answer `<threads>/build` lets that fail.
/// With AT_ONCE and PROGRAMS the calls for one name with one thread meet each other: call number
/// n ends only after call n + AT_ONCE - 1 has started, so a free place has to be taken at once.
/// Each of them prints a line before it waits and many lines after it.
/// Such a call also takes the answer `1/sleeps/<name>`, the seconds that it needs, and
/// `1/kills-its-shell/<name>`: the shell that started it gets no chance to note how it ended.
const CARGO_STAND_IN: &str = r#"#!/bin/sh
threads=${RUST_TEST_THREADS-default}
echo "$threads: cargo $*" >> "$CALLS_FILE"
code=0
stop() { echo "error: $1" >&2; exit 101; }

# Only a line end parts two names.
IFS='
'
all=yes; build=; lib=; bins=; doc=; names=; found=
while [ $# -gt 0 ]; do
    case "$1" in
    test | --workspace | --locked | --no-fail-fast) ;;
    --no-run) build=yes ;;
    --lib) lib=yes; all= ;;
    --bins) bins=yes; all= ;;
    --doc) doc=yes; all= ;;
    --test) names="$names$IFS$2"; all=; shift ;;
    --test=*) names="$names$IFS${1#--test=}"; all= ;;
    *) stop "the stand-in for cargo does not know $1" ;;
    esac
    shift
done
[ -z "$doc" ] || [ -z "$lib$bins$names" ] || stop "Can't mix --doc with other target selecting options"

if [ -n "$build" ]; then
    if [ -f "$ANSWERS/$threads/build.txt" ]; then
        cat "$ANSWERS/$threads/build.txt" >&2
        code=$(cat "$ANSWERS/$threads/build.code")
        rm "$ANSWERS/$threads/build.txt" "$ANSWERS/$threads/build.code"
        exit "$code"
    fi
    echo "$threads built" >> "$CALLS_FILE"
    exit 0
fi

meet() { # <name of a test file>
    echo "$1: begins" >&2
    mkdir -p "$NUMBERS/running/$$"
    number=1
    while ! mkdir "$NUMBERS/started-$number" 2>/dev/null; do number=$((number + 1)); done
    last=$((number + AT_ONCE - 1))
    [ "$last" -le "$PROGRAMS" ] || last=$PROGRAMS
    tries=0
    while [ ! -d "$NUMBERS/started-$last" ] && [ ! -d "$NUMBERS/late" ]; do
        tries=$((tries + 1))
        if [ "$tries" -gt 400 ]; then
            mkdir "$NUMBERS/late"
            echo "$threads waited too long: $1" >> "$CALLS_FILE"
        fi
        sleep 0.05
    done
    # A call too many has time to start.
    sleep 0.2
    echo "$threads at once: $(ls "$NUMBERS/running" | wc -l)" >> "$CALLS_FILE"
    seq -f "$1: line %.0f" 20000
    rmdir "$NUMBERS/running/$$"
}
only_name=
case "$threads$names" in
"1$IFS"*"$IFS"*) ;;
"1$IFS"*) only_name=${names#"$IFS"} ;;
esac
if [ -n "$only_name" ]; then
    [ -z "$AT_ONCE" ] || meet "$only_name"
    sleeps="$ANSWERS/1/sleeps/$only_name.txt"
    [ ! -f "$sleeps" ] || { sleep "$(cat "$sleeps")"; rm "$sleeps"; }
fi

run() { # <what cargo prints> <file with the number of its tests>
    [ -f "$2" ] || return 0
    line=$1
    count=$(head -n 1 "$2")
    good="test result: ok. $count passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s"
    # With one thread: "ok. 3 passed" becomes "ok. 6 passed".
    [ "$threads" = default ] || good=$(echo "$good" | sed "s/ok. [0-9]*/ok. $((count * 2))/")
    text=$good
    planted="$ANSWERS/$threads/$2"
    if [ -f "$planted.txt" ]; then
        text=$(cat "$planted.txt")
        [ "$(cat "$planted.code")" = 0 ] || code=$(cat "$planted.code")
        rm "$planted.txt" "$planted.code"
    fi
    case "$text" in
    "did not run") return 0 ;;
    "another file ran: "*) line="  Running ${text#*: } (target/planted)"; text=$good ;;
    error*) echo "$text" >&2; return 0 ;;
    esac
    echo "$threads ran $2" >> "$CALLS_FILE"
    printf '%s\n' "   $line" >&2
    printf '\nrunning the tests\ntest counts_2_ignored_tests ... ok\n\n%s\n\n' "$text"
}
is_chosen() { # <name of a test file>
    [ -z "$all" ] || return 0
    # cargo compares a name such as unit_* itself, so the shell must not look for files.
    set -f
    for name in $names; do
        case "$1" in $name) set +f; found=yes; return 0 ;; esac
    done
    set +f
    return 1
}

for crate in app crates/* modules/*; do
    [ -z "$all$lib" ] || run "  Running unittests src/lib.rs (target/planted)" "$crate/src/lib.rs"
    for file in "$crate"/src/main.rs "$crate"/src/bin/*.rs "$crate"/src/bin/*/main.rs; do
        [ -z "$all$bins" ] || run "  Running unittests ${file#"$crate/"} (target/planted)" "$file"
    done
    for file in "$crate"/tests/*.rs "$crate"/tests/*/main.rs; do
        [ -f "$file" ] || continue
        path=${file#"$crate/tests/"}
        name=${path%/main.rs}
        if is_chosen "${name%.rs}"; then
            run "  Running tests/$path (target/planted)" "$file"
        fi
    done
done
[ -z "$names" ] || [ -n "$found" ] || stop "no test target matches$names"
for crate in app crates/* modules/*; do
    [ -z "$all$doc" ] || run "Doc-tests ${crate##*/}" "$crate/doc-tests"
done
kills="$ANSWERS/1/kills-its-shell/$only_name.txt"
[ ! -f "$kills" ] || { rm "$kills"; kill -9 "$PPID"; }
[ "$code" -ge 0 ] || kill "$code" "$$"
exit "$code"
"#;

/// Prints everything that the real find prints. Then the search in FIND_FAILS ends with an
/// error: `links` is a search with `-type l`, and `files` is any other one. With `first` only the
/// first search for links fails.
const FIND_THAT_FAILS: &str = r#"#!/bin/sh
PATH=${PATH#*:}
case " $* " in
*" ! -type l "* | *" -not -type l "*) search=files ;;
*" -type l "*) search=links ;;
*) search=files ;;
esac
echo "find $search" >> "$CALLS_FILE"
find "$@" || exit
if [ "$FIND_FAILS:$search" = first:links ]; then
    [ "$(grep -c '^find links$' "$CALLS_FILE")" -ne 1 ]
    exit
fi
[ "$search" != "$FIND_FAILS" ]
"#;

/// Four crates without a test. One of them has no src/lib.rs.
fn empty_workspace(name: &str) -> Checked<Planted> {
    let planted = Planted::new(name)?;
    let members = "[workspace]\nmembers = [\"app\", \"crates/*\", \"modules/*\"]\n";
    planted.write("Cargo.toml", members)?;
    for folder in ["app", "crates/kernel", "modules/venue"] {
        add_crate(&planted, folder)?;
    }
    planted.write("app/src/main.rs", "0")?;
    planted.write("modules/bare/Cargo.toml", "")?;
    planted.write("modules/bare/src/main.rs", "0")?;
    for (file, text) in HELPERS {
        planted.write(file, text)?;
    }
    planted.stand_in("cargo", CARGO_STAND_IN)?;
    Ok(planted)
}

fn add_crate(planted: &Planted, folder: &str) -> Checked {
    planted.write(&format!("{folder}/Cargo.toml"), "")?;
    planted.write(&format!("{folder}/src/lib.rs"), "0")
}

/// The same crates with three tests in each place.
fn workspace(name: &str) -> Checked<Planted> {
    workspace_without(name, "")
}

fn workspace_without(name: &str, missing_kind: &str) -> Checked<Planted> {
    let planted = empty_workspace(name)?;
    for (kind, file) in TESTS {
        if kind != missing_kind {
            planted.write(file, test_file(file))?;
        }
    }
    Ok(planted)
}

/// Three tests and the lines that name the shared code.
fn test_file(file: &str) -> String {
    let its_lines = MOD_LINES.iter().filter(|(its_file, _)| *its_file == file);
    let lines: String = its_lines.map(|(_, line)| *line).collect();
    format!("3\n{lines}")
}

fn files_of(kind: &str) -> Vec<&'static str> {
    let of_kind = TESTS.iter().filter(|(its_kind, _)| *its_kind == kind);
    of_kind.map(|(_, file)| *file).collect()
}

/// Runs the script for one kind. The image sets RUST_TEST_THREADS.
fn run(planted: &Planted, kind: &str) -> Checked<Run> {
    planted.forget_calls()?;
    planted.run_script(
        &format!("ci-tests.sh {kind}"),
        &[("RUST_TEST_THREADS", "1")],
    )
}

/// The files that ran, such as `default ran app/tests/smoke.rs`.
fn files_that_ran(planted: &Planted) -> Checked<Vec<String>> {
    let mut calls = planted.calls()?;
    calls.retain(|call| call.contains(" ran "));
    calls.sort();
    Ok(calls)
}

/// Every file of this kind, once with each number of threads.
fn all_files_ran(kind: &str) -> Vec<String> {
    let mut all = Vec::new();
    for threads in ["1", "default"] {
        for file in files_of(kind) {
            all.push(format!("{threads} ran {file}"));
        }
    }
    all.sort();
    all
}

/// The cells of the only row of this kind below the header: files, tests and result.
fn row_of(kind: &str, text: &str) -> Checked<[String; 3]> {
    let mut rows = rows(HEADER, text);
    rows.retain(|row| row[0] == kind);
    match <[_; 1]>::try_from(rows).map(|[row]| <[String; 4]>::try_from(row)) {
        Ok(Ok([_, files, tests, result])) => Ok([files, tests, result]),
        _ => Err(format!("not one row of {kind} below {HEADER} in: {text}")),
    }
}

#[test]
fn each_file_runs_in_the_step_of_its_kind_and_in_no_other() -> Checked {
    let planted = workspace("tests-kinds")?;
    for kind in KINDS {
        let run = run(&planted, kind)?;
        assert_eq!(run.code, Some(0), "{kind}: {}", run.text);
        let ran = files_that_ran(&planted)?;
        assert_eq!(ran, all_files_ran(kind), "the files of {kind}");
    }
    Ok(())
}

/// The names of the files in `tests/` of this kind, each once.
fn names_of(kind: &str) -> Vec<&'static str> {
    let mut names: Vec<&str> = files_of(kind).into_iter().filter_map(name_of).collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// The name that cargo gives to a file in `tests/`.
fn name_of(file: &str) -> Option<&str> {
    let (_, path) = file.split_once("/tests/")?;
    Some(path.trim_end_matches(".rs").trim_end_matches("/main"))
}

/// A call with its options in a fixed order, each once. The build may take `--lib` and `--bins`
/// too, because it starts nothing.
fn sorted_call(call: &str) -> String {
    let call = call.replace("--test ", "--test=");
    let mut words: Vec<&str> = call.split(' ').collect();
    if words.contains(&"--no-run") {
        words.retain(|word| !["--lib", "--bins"].contains(word));
    }
    words.sort_unstable();
    words.dedup();
    words.join(" ")
}

/// With one thread cargo builds all programs first. Then each name has a call of its own, so
/// that they can run at the same time. With all threads one call runs them all, and only the
/// tests in the documentation have a call of their own.
#[test]
fn tests_run_with_default_threads_and_with_one() -> Checked {
    let planted = workspace("tests-calls")?;
    for kind in KINDS {
        let run = run(&planted, kind)?;
        assert_eq!(run.code, Some(0), "{kind}: {}", run.text);

        let names = names_of(kind);
        let all_names = format!(" --test {}", names.join(" --test "));
        let (in_src, doc) = match kind {
            "unit" => (" --lib --bins", vec![" --doc".to_string()]),
            _ => ("", Vec::new()),
        };
        let mut with_one = vec![format!(" --no-run{all_names}")];
        with_one.extend(names.iter().map(|name| format!(" --test {name}")));
        with_one.extend((kind == "unit").then(|| in_src.to_string()));
        with_one.extend(doc.clone());
        let with_all = [vec![format!("{in_src}{all_names}")], doc].concat();

        let calls = planted.calls()?;
        for (threads, options) in [("1", with_one), ("default", with_all)] {
            let start = format!("{threads}: cargo ");
            let made = calls.iter().filter(|call| call.starts_with(&start));
            let mut made: Vec<String> = made.map(|call| sorted_call(call)).collect();
            made.sort();
            let call = |options: &String| {
                let fixed = "test --workspace --locked --no-fail-fast";
                sorted_call(&format!("{start}{fixed}{options}"))
            };
            let mut expected: Vec<String> = options.iter().map(call).collect();
            expected.sort();
            assert_eq!(made, expected, "{kind}: the calls with threads {threads}");
        }
        let built = calls.iter().position(|call| call == "1 built");
        let first = calls
            .iter()
            .position(|call| call.starts_with("1: ") && is_for_a_name(call));
        assert!(built < first, "{kind}: a call before the build: {calls:?}");
    }
    Ok(())
}

/// Starts a program of `tests/`.
fn is_for_a_name(call: &str) -> bool {
    call.contains(" --test ") && !call.contains(" --no-run")
}

/// As many as nproc says and no more, and a place that gets free is taken at once. The output
/// of each call stays in one piece, also when it is long and another one prints meanwhile, and
/// the pieces stand in the order of the names.
#[test]
fn programs_run_at_the_same_time_with_one_thread() -> Checked {
    let planted = workspace("tests-at-once")?;
    let logs = planted.root().join("logs");
    fs::create_dir(&logs).map_err(|error| error.to_string())?;
    for (kind, cores) in [
        ("integration", 1),
        ("integration", 3),
        ("integration", 64),
        ("unit", 2),
    ] {
        let what = format!("{kind} with {cores} cores");
        let names = names_of(kind);
        planted.stand_in("nproc", &format!("#!/bin/sh\necho {cores}\n"))?;
        planted.forget_calls()?;
        let variables = [
            ("AT_ONCE", &*cores.to_string()),
            ("PROGRAMS", &*names.len().to_string()),
            ("TMPDIR", &*logs.to_string_lossy()),
        ];
        let run = planted.run_script(&format!("ci-tests.sh {kind}"), &variables)?;
        assert_eq!(run.code, Some(0), "{what}: {}", row_or_all(&run));

        let calls = planted.calls()?;
        let at_once = calls.iter().filter_map(|call| call.split_once("at once: "));
        let at_once: Vec<usize> = at_once
            .filter_map(|(_, count)| count.parse().ok())
            .collect();
        let met = at_once.len();
        assert_eq!(
            met,
            names.len(),
            "{what}: calls for one name with one thread"
        );
        let late = calls.iter().find(|call| call.contains("waited too long"));
        assert_eq!(late, None, "{what}: a free place was not taken");
        let most = at_once.into_iter().max();
        assert!(most <= Some(cores), "{what}: {most:?} ran at the same time");
        assert_eq!(files_that_ran(&planted)?, all_files_ran(kind), "{what}");

        // The two passes do not overlap.
        let mut passes: Vec<&str> = calls
            .iter()
            .filter_map(|call| call.split([':', ' ']).next())
            .collect();
        passes.dedup();
        assert_eq!(passes.len(), 2, "{what}: the passes overlap: {passes:?}");

        // Who printed each line: one that begins and 20,000 more.
        let lines = run.text.lines();
        let printed = lines.filter_map(|line| {
            let many = || line.split_once(": line ").map(|(name, _)| name);
            line.strip_suffix(": begins").or_else(many)
        });
        let mut printed: Vec<&str> = printed.collect();
        assert_eq!(printed.len(), names.len() * 20_001, "{what}: whole lines");
        printed.dedup();
        assert_eq!(
            printed, names,
            "{what}: the output of each call in one piece"
        );

        let left = fs::read_dir(&logs).map_err(|error| error.to_string())?;
        assert_eq!(left.count(), 0, "{what}: logs that are left behind");
    }
    Ok(())
}

/// The whole text is long here.
fn row_or_all(run: &Run) -> &str {
    if run.summary.is_empty() {
        &run.text
    } else {
        &run.summary
    }
}

/// The pass with one thread starts no program of `tests/` behind it and does not ask for the
/// build a second time. The pass with all threads still runs.
#[test]
fn failing_build_is_red_and_starts_no_program() -> Checked {
    let planted = workspace("tests-build-fails")?;
    let no_build = "error: could not compile";
    for kind in KINDS {
        for code in [101, 137] {
            let what = format!("{kind}, the build ends with {code}");
            planted.answer("1/build", no_build, code)?;
            let run = run(&planted, kind)?;
            assert_eq!(run.code, Some(1), "{what}: {}", run.text);
            assert_eq!(row_of(kind, &run.summary)?[2], "FAIL", "{what}");
            assert!(run.text.contains(no_build), "{what}: {}", run.text);
            let mut calls = planted.calls()?;
            calls.retain(|call| call.starts_with("1: "));
            let builds = calls.iter().filter(|call| call.contains(" --no-run"));
            assert_eq!(builds.count(), 1, "{what}: {calls:?}");
            let started = calls.iter().find(|call| is_for_a_name(call));
            assert_eq!(started, None, "{what}: a program started");
        }
    }
    Ok(())
}

/// The lines `<kind> tests: <name> ended with <code>`, without the kind, each with its place.
fn ended<'a>(kind: &str, text: &'a str) -> Vec<(usize, &'a str)> {
    let start = format!("{kind} tests: ");
    let end = |line: &'a str| {
        let end = line.strip_prefix(&start)?;
        let (_, code) = end.split_once(" ended with ")?;
        code.parse::<u8>().is_ok().then_some(end)
    };
    let lines = text.lines().enumerate();
    lines
        .filter_map(|(place, line)| Some((place, end(line)?)))
        .collect()
}

/// A program that hangs is the one without its line. With one core the lines show that the
/// programs start in the order of their names.
#[test]
fn end_of_each_program_is_named_before_the_first_log() -> Checked {
    let planted = workspace("tests-ended")?;
    planted.stand_in("nproc", "#!/bin/sh\necho 1\n")?;
    let good = "test result: ok. 3 passed; 0 failed; 0 ignored;";
    let mut faults = Vec::new();
    for (file, code) in [
        ("crates/kernel/tests/unit_rules.rs", 0),
        ("modules/venue/tests/unit_prices/main.rs", 101),
        // Two crates have this name, and one call starts both.
        ("app/tests/smoke.rs", 0),
        ("modules/venue/tests/smoke/main.rs", 101),
        ("app/tests/e2e_order.rs", -9),
        ("app/tests/e2e.rs", 101),
        ("app/tests/my_smoke.rs", 0),
        ("app/tests/my_smoke.rs", -9),
        ("app/tests/units.rs", 101),
    ] {
        planted.answer(&format!("1/{file}"), good, code)?;
        let kind = kind_of(file)?;
        let run = run(&planted, kind)?;
        // The shell adds 128 to the signal that killed cargo.
        let printed = if code == -9 { 137 } else { code };
        let end = |name: &&str| {
            let is_planted = name_of(file) == Some(*name);
            format!("{name} ended with {}", if is_planted { printed } else { 0 })
        };
        let expected: Vec<String> = names_of(kind).iter().map(end).collect();
        let (places, ends): (Vec<usize>, Vec<&str>) = ended(kind, &run.text).into_iter().unzip();
        if ends != expected {
            faults.push(format!("{file} ({code}): {ends:?} and not {expected:?}"));
        }
        let first_log = run
            .text
            .lines()
            .position(|line| line.contains("Running tests/"));
        if places.last().copied() > first_log {
            faults.push(format!("{file} ({code}): a log before the last end"));
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
    Ok(())
}

/// Such a shell leaves no code behind. Behind the last one only the missing code is left to see.
#[test]
fn call_whose_shell_is_killed_is_red() -> Checked {
    let planted = workspace("tests-lost-call")?;
    planted.stand_in("nproc", "#!/bin/sh\necho 1\n")?;
    for name in ["e2e", "my_smoke", "units"] {
        planted.answer(&format!("1/kills-its-shell/{name}"), "", 0)?;
        let what = format!("the shell of {name} was killed");
        assert_red_and_all_ran(&planted, "integration", &what)?;
    }
    Ok(())
}

/// The seconds at the end of the lines of the script: `smoke tests: ... 12 s`.
fn seconds(kind: &str, text: &str) -> Vec<u64> {
    let start = format!("{kind} tests: ");
    let number = |line: &str| {
        let words = line.strip_prefix(&start)?.strip_suffix(" s")?;
        words.rsplit(' ').next()?.parse().ok()
    };
    text.lines().filter_map(number).collect()
}

#[test]
fn time_of_the_pass_with_one_thread_is_printed() -> Checked {
    let planted = workspace("tests-time")?;
    for kind in KINDS {
        let run = run(&planted, kind)?;
        let has_time = !seconds(kind, &run.text).is_empty();
        assert!(
            has_time,
            "no line of {kind} ends with the seconds: {}",
            run.text
        );
    }
    Ok(())
}

/// The first search takes 3 s and does not belong to the pass. The first program takes 2 s, and
/// the others end before it.
#[test]
fn time_is_the_one_of_the_pass_with_one_thread() -> Checked {
    let planted = workspace("tests-true-time")?;
    planted.stand_in("nproc", "#!/bin/sh\necho 64\n")?;
    planted.stand_in(
        "find",
        r#"#!/bin/sh
PATH=${PATH#*:}
if mkdir "$NUMBERS/searched" 2>/dev/null; then
    sleep 3
    date +%s >> "$CALLS_FILE"
fi
find "$@"
"#,
    )?;
    planted.answer("1/sleeps/e2e", "2", 0)?;
    let run = run(&planted, "integration")?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_err(|error| error.to_string())?.as_secs();
    assert_eq!(run.code, Some(0), "{}", run.text);

    let calls = planted.calls()?;
    let searched = calls.first().and_then(|line| line.parse::<u64>().ok());
    let since_search = now - searched.ok_or("nothing was searched")?;
    let seconds = seconds("integration", &run.text);
    let of_pass = seconds.first().ok_or("no line with the seconds")?;
    assert!(
        (2..=since_search).contains(of_pass),
        "the pass took from 2 to {since_search} s, and the line says {of_pass}"
    );

    // Each line comes when its program ends, not when all have ended.
    let ends = ended("integration", &run.text);
    let first = ends.first().ok_or("no line says how a program ended")?.1;
    assert_ne!(first, "e2e ended with 0", "the slow one is named first");
    Ok(())
}

/// The name goes to cargo as it is, and the shell never reads it.
#[test]
fn name_with_a_sign_of_the_shell_is_only_a_name() -> Checked {
    let planted = workspace("tests-odd-names")?;
    let odd = [
        "$(touch${IFS}hacked)",
        "`touch${IFS}hacked`",
        "a;touch${IFS}hacked;",
        "a&b|c>hacked",
        "$HOME",
        "#rules",
        "it's",
        "\"vat\"",
    ];
    let mut all = all_files_ran("integration");
    let mut add = |name: &str| -> Checked<Vec<String>> {
        planted.write(&format!("app/tests/{name}.rs"), "3")?;
        for threads in ["1", "default"] {
            all.push(format!("{threads} ran app/tests/{name}.rs"));
        }
        all.sort();
        Ok(all.clone())
    };
    let mut expected = Vec::new();
    for name in odd {
        expected = add(name)?;
    }
    let green = run(&planted, "integration")?;
    assert_eq!(green.code, Some(0), "odd names: {}", green.text);
    assert_eq!(files_that_ran(&planted)?, expected, "odd names");

    // The line of cargo for it cannot be read, so it is red. It runs all the same.
    let expected = add("old bill")?;
    let red = run(&planted, "integration")?;
    assert_eq!(red.code, Some(1), "a space: {}", red.text);
    assert!(red.text.contains("\n- tests/old bill.rs\n"), "{}", red.text);
    assert_eq!(files_that_ran(&planted)?, expected, "a space");
    assert!(!planted.root().join("hacked").exists(), "a name was run");
    Ok(())
}

#[test]
fn row_of_each_kind_counts_its_files_and_tests() -> Checked {
    let planted = workspace("tests-rows")?;
    for kind in KINDS {
        let run = run(&planted, kind)?;
        assert_eq!(run.code, Some(0), "{kind}: {}", run.text);
        let printed = planted.run_script_with(&format!("ci-tests.sh {kind}"), &[], false)?;
        for text in [run.summary, printed.text] {
            let [files, tests, result] = row_of(kind, &text)?;
            // The tests inside src/ and the doc tests count only as tests.
            let all = files_of(kind);
            let in_tests = all.iter().filter(|file| file.contains("/tests/")).count();
            assert_eq!(files, in_tests.to_string(), "the files in: {text}");
            assert_eq!(tests, (3 * all.len()).to_string(), "the tests in: {text}");
            assert_eq!(result, "ok", "the result in: {text}");
        }
    }
    Ok(())
}

/// Each fault stands once in the run with default threads and once in the other one. It is
/// gone when the script tries again: a second try would hide a race. All other files still run,
/// and each file runs once in each pass.
#[test]
fn faults_of_a_run_are_red() -> Checked {
    let failed = "test result: FAILED. 2 passed; 1 failed; 0 ignored;";
    let good = "test result: ok. 3 passed; 0 failed; 0 ignored;";
    let no_build = "error: could not compile";
    let ignored = "test result: ok. 2 passed; 0 failed; 1 ignored;";
    let ignored_10 = "test result: ok. 2 passed; 0 failed; 10 ignored;";
    let long_ignored = &*format!("{ignored}\n{}", long_text());
    let did_not_run = "did not run";
    let no_result = "";
    let faults = [
        (failed, 101, "app/src/lib.rs"),
        (failed, 101, "crates/kernel/doc-tests"),
        (failed, 101, "app/tests/smoke.rs"),
        (failed, 101, "app/tests/e2e_order.rs"),
        (failed, 101, "modules/venue/tests/errors.rs"),
        (good, 101, "app/tests/smoke.rs"),
        // cargo was killed.
        (good, 137, "app/src/lib.rs"),
        (good, 137, "app/tests/smoke.rs"),
        // Of the programs that run at the same time: the first, two in the middle, and the last
        // one of the kind unit.
        (good, 101, "app/tests/e2e.rs"),
        (failed, 101, "app/tests/my_smoke.rs"),
        (good, 137, "app/tests/my_smoke.rs"),
        (good, -9, "app/tests/my_smoke.rs"),
        (good, 101, "modules/venue/tests/races/main.rs"),
        (good, 101, "crates/kernel/tests/unit_rules.rs"),
        (ignored, 0, "app/tests/e2e.rs"),
        (did_not_run, 0, "app/tests/e2e.rs"),
        (no_result, 0, "app/tests/e2e.rs"),
        // Only the doc tests do not build.
        (no_build, 101, "crates/kernel/doc-tests"),
        (ignored, 0, "app/src/main.rs"),
        (ignored, 0, "crates/kernel/doc-tests"),
        (ignored, 0, "modules/venue/tests/races/main.rs"),
        (ignored_10, 0, "app/tests/e2e_order.rs"),
        (long_ignored, 0, "app/tests/smoke.rs"),
        (did_not_run, 0, "modules/bare/src/main.rs"),
        (did_not_run, 0, "app/src/bin/tool.rs"),
        (did_not_run, 0, "crates/kernel/src/bin/deep/main.rs"),
        (did_not_run, 0, "crates/kernel/tests/unit_rules.rs"),
        (did_not_run, 0, "modules/venue/tests/races/main.rs"),
        (did_not_run, 0, "modules/venue/tests/e2e_bill/main.rs"),
        // Another crate has a file with the same path.
        (did_not_run, 0, "modules/venue/src/lib.rs"),
        (did_not_run, 0, "app/tests/smoke.rs"),
        (did_not_run, 0, "modules/venue/tests/errors.rs"),
        // Cargo.toml can give the name of a test to a file at another path.
        (
            "another file ran: tests/extra.rs",
            0,
            "app/tests/my_smoke.rs",
        ),
        (
            "another file ran: tests/old/my_smoke.rs",
            0,
            "app/tests/my_smoke.rs",
        ),
        (no_result, 0, "app/src/main.rs"),
        (no_result, 0, "crates/kernel/tests/errors.rs"),
        (no_result, 0, "app/tests/e2e_order.rs"),
        // The next result belongs to the documentation.
        (no_result, 0, "modules/venue/tests/unit_prices/main.rs"),
    ];

    let planted = workspace("tests-faults")?;
    for kind in KINDS {
        let green = run(&planted, kind)?;
        assert!(green.is_green(), "{kind} without a fault: {}", green.text);
    }
    for (text, code, file) in faults {
        for threads in ["default", "1"] {
            planted.answer(&format!("{threads}/{file}"), text, code)?;
            let kind = kind_of(file)?;
            let red = run(&planted, kind)?;
            let what = text.lines().next().unwrap_or("no result");
            let place = format!("{what} ({code}): {file}, threads {threads}");
            assert!(red.is_red(), "{place}: {}", red.text);
            assert_eq!(row_of(kind, &red.summary)?[2], "FAIL", "{place}");
            if text.starts_with("test result:") {
                let is_shown = red.text.contains(text);
                assert!(is_shown, "{place}: the output of cargo is missing");
            }
            let mut expected = all_files_ran(kind);
            if text == did_not_run || text == no_build {
                expected.retain(|ran| *ran != format!("{threads} ran {file}"));
            }
            assert_eq!(files_that_ran(&planted)?, expected, "{place}: the files");
        }
    }
    Ok(())
}

/// With one core all others stand behind the first program. The code 255 and a signal are here
/// because a script that used xargs would stop at them.
#[test]
fn red_program_does_not_stop_the_ones_behind_it() -> Checked {
    let planted = workspace("tests-red-first")?;
    planted.stand_in("nproc", "#!/bin/sh\necho 1\n")?;
    let good = "test result: ok. 3 passed; 0 failed; 0 ignored;";
    for code in [101, 255, -9] {
        for file in ["app/tests/e2e.rs", "crates/kernel/tests/errors.rs"] {
            planted.answer(&format!("1/{file}"), good, code)?;
            assert_red_and_all_ran(&planted, "integration", &format!("{file} ends with {code}"))?;
        }
    }
    Ok(())
}

fn kind_of(file: &str) -> Checked<&'static str> {
    let kind = TESTS.iter().find(|(_, name)| *name == file);
    Ok(kind.ok_or("a file without a kind")?.0)
}

#[test]
fn missing_cargo_is_red() -> Checked {
    let planted = workspace("tests-no-cargo")?;
    for kind in KINDS {
        planted.assert_red_without("cargo", &format!("ci-tests.sh {kind}"))?;
    }
    Ok(())
}

/// cargo does not print the path of a file that never ran, so the script has to.
#[test]
fn files_that_did_not_run_are_named() -> Checked {
    let planted = workspace("tests-named")?;
    let integration = ["app/tests/units.rs", "modules/venue/tests/races/main.rs"];
    let unit = ["app/src/bin/tool.rs", "crates/kernel/src/bin/deep/main.rs"];
    for (kind, files) in [("integration", integration), ("unit", unit)] {
        for file in files {
            for threads in ["default", "1"] {
                planted.answer(&format!("{threads}/{file}"), "did not run", 0)?;
            }
        }
        let run = run(&planted, kind)?;
        assert!(run.is_red(), "two files did not run: {}", run.text);
        for file in files {
            // The path inside the crate, with or without the crate before it.
            let path = &file[file.find("tests/").or(file.find("src/")).unwrap_or(0)..];
            assert!(run.text.contains(path), "{path} is not named: {}", run.text);
        }
    }
    Ok(())
}

/// A file in each kind of folder is looked for.
#[test]
fn test_files_of_every_crate_are_looked_for() -> Checked {
    let planted = workspace("tests-every-crate")?;
    add_crate(&planted, "crates/added")?;
    add_crate(&planted, "modules/added")?;
    for file in [
        "modules/added/src/main.rs",
        "crates/added/src/bin/added.rs",
        "app/tests/added.rs",
        "app/tests/added/main.rs",
        "crates/added/tests/added.rs",
        "modules/added/tests/added.rs",
        "modules/venue/tests/added/main.rs",
    ] {
        planted.write(file, "3")?;
        planted.answer(&format!("default/{file}"), "did not run", 0)?;
        let kind = if file.contains("/src/") {
            "unit"
        } else {
            "integration"
        };
        let without = run(&planted, kind)?;
        assert!(without.is_red(), "{file} did not run: {}", without.text);

        let with = run(&planted, kind)?;
        assert!(with.is_green(), "{file} ran: {}", with.text);
        std::fs::remove_file(planted.root().join(file)).map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// The other kinds have tests, and none of them may run in this step.
#[test]
fn kind_without_a_test_is_green_and_says_so() -> Checked {
    for (kind, first_file) in [
        ("unit", "app/src/lib.rs"),
        ("unit", "crates/kernel/doc-tests"),
        ("unit", "crates/kernel/tests/unit_rules.rs"),
        ("integration", "crates/kernel/tests/errors.rs"),
        ("smoke", "app/tests/smoke.rs"),
        ("e2e", "app/tests/e2e_order.rs"),
    ] {
        let planted = workspace_without("tests-none", kind)?;
        let none = run(&planted, kind)?;
        assert_eq!(none.code, Some(0), "no test of {kind}: {}", none.text);
        assert_eq!(row_of(kind, &none.summary)?[2], "no test yet", "{kind}");
        let mut others = files_that_ran(&planted)?;
        if kind == "unit" {
            // cargo has to look into src/ to see that there is no test.
            others.retain(|file| !file.contains("/src/"));
        }
        assert!(others.is_empty(), "the step of {kind} ran {others:?}");

        planted.write(first_file, "3")?;
        let one = run(&planted, kind)?;
        assert_eq!(one.code, Some(0), "{first_file}: {}", one.text);
        let [_, tests, result] = row_of(kind, &one.summary)?;
        assert_eq!([tests, result], ["3", "ok"], "{first_file}");
    }
    Ok(())
}

/// No passed test is not the same as no test.
#[test]
fn fault_is_not_taken_for_a_kind_without_a_test() -> Checked {
    let planted = empty_workspace("tests-none-faults")?;
    let nothing_passed = "test result: ok. 0 passed; 0 failed; 1 ignored;";
    for (what, text, code) in [
        ("a build error", "error: could not compile", 101),
        ("only an ignored test", nothing_passed, 0),
    ] {
        for threads in ["default", "1"] {
            planted.answer(&format!("{threads}/app/src/lib.rs"), text, code)?;
        }
        let run = run(&planted, "unit")?;
        assert!(run.is_red(), "{what}: {}", run.text);
        assert!(run.text.contains(text), "{what} is not shown: {}", run.text);
        assert_eq!(row_of("unit", &run.summary)?[2], "FAIL", "{what}");
    }
    // Every src/lib.rs has a line of its own, also when it holds no test.
    planted.stand_in("cargo", "#!/bin/sh\nexit 0\n")?;
    planted.assert_red("cargo that ran nothing", "ci-tests.sh unit", &[])?;
    Ok(())
}

#[test]
fn unknown_kind_is_red() -> Checked {
    let planted = workspace("tests-unknown")?;
    let known = run(&planted, "unit")?;
    assert_eq!(known.code, Some(0), "unit is known: {}", known.text);
    for kind in [
        "",
        "all",
        "Unit",
        "units",
        "doc",
        "unit_rules",
        "unit smoke",
        "smoke all",
    ] {
        let run = run(&planted, kind)?;
        assert!(run.is_red(), "the kind {kind:?} is known: {}", run.text);
    }
    Ok(())
}

// Files that no mod line names

/// Red with exit code 1, and cargo ran all files all the same.
#[track_caller]
fn assert_red_and_all_ran(planted: &Planted, kind: &str, what: &str) -> Checked<Run> {
    let run = run(planted, kind)?;
    assert_eq!(run.code, Some(1), "{what}: {}", run.text);
    assert_eq!(row_of(kind, &run.summary)?[2], "FAIL", "{what}");
    let ran = files_that_ran(planted)?;
    assert_eq!(ran, all_files_ran(kind), "{what}: the files that ran");
    Ok(run)
}

/// Each of these files is named once, and no name is an order to GitHub.
#[track_caller]
fn assert_lost(planted: &Planted, kind: &str, lost: &[&str], what: &str) -> Checked {
    let run = assert_red_and_all_ran(planted, kind, what)?;
    assert_no_orders(what, &run.text);
    let title = format!("{kind} tests: no mod line names these files:");
    let titles = run.text.lines().filter(|line| *line == title).count();
    assert_eq!(titles, 1, "{what}: one line {title:?} in: {}", run.text);
    let named = run.text.lines().filter_map(|line| line.strip_prefix("- "));
    let mut named: Vec<&str> = named.collect();
    named.sort_unstable();
    assert_eq!(named, lost, "{what}: the files that are named");
    Ok(())
}

#[track_caller]
fn assert_green(planted: &Planted, kind: &str, what: &str) -> Checked {
    let run = run(planted, kind)?;
    assert_eq!(run.code, Some(0), "{what}: {}", run.text);
    assert_eq!(row_of(kind, &run.summary)?[2], "ok", "{what}");
    Ok(())
}

/// The name that a mod line gives to this file: `rules` for `rules/mod.rs` and `rules.rs`.
fn module_name(file: &str) -> &str {
    let path = file.strip_suffix("/mod.rs").unwrap_or(file);
    let name = path.rsplit('/').next().unwrap_or(path);
    name.strip_suffix(".rs").unwrap_or(name)
}

/// In each row a file is named by the next one, up to a file that cargo builds by itself.
/// Without one of these lines only the file that it names is lost, not the ones below it.
#[test]
fn each_place_of_a_mod_line_counts() -> Checked {
    let places: [(&str, &[&str]); 11] = [
        (
            "integration",
            &[
                "modules/venue/tests/races/track.rs",
                "modules/venue/tests/races/main.rs",
            ],
        ),
        // Any file of tests/ may name a folder with a mod.rs.
        (
            "integration",
            &[
                "app/tests/rules/vat.rs",
                "app/tests/rules/mod.rs",
                "app/tests/units.rs",
            ],
        ),
        (
            "integration",
            &[
                "modules/venue/tests/races/deep/low/vat.rs",
                "modules/venue/tests/races/deep/low/mod.rs",
                "modules/venue/tests/races/deep.rs",
                "modules/venue/tests/races/main.rs",
            ],
        ),
        ("unit", &["app/src/vat.rs", "app/src/lib.rs"]),
        ("unit", &["app/src/vat.rs", "app/src/main.rs"]),
        (
            "unit",
            &[
                "crates/kernel/src/rules/vat.rs",
                "crates/kernel/src/rules.rs",
                "crates/kernel/src/lib.rs",
            ],
        ),
        (
            "unit",
            &[
                "modules/venue/src/rules/low/vat.rs",
                "modules/venue/src/rules/low/mod.rs",
                "modules/venue/src/rules/mod.rs",
                "modules/venue/src/lib.rs",
            ],
        ),
        (
            "unit",
            &[
                "crates/kernel/src/bin/deep/vat.rs",
                "crates/kernel/src/bin/deep/main.rs",
            ],
        ),
        (
            "unit",
            &[
                "crates/kernel/src/bin/deep/rules/mod.rs",
                "crates/kernel/src/bin/deep/main.rs",
            ],
        ),
        // A folder of src/ may have the name tests.
        (
            "unit",
            &["app/src/tests/vat.rs", "app/src/tests.rs", "app/src/lib.rs"],
        ),
        (
            "unit",
            &[
                "app/src/tests/rules/a.rs",
                "app/src/tests/rules.rs",
                "app/src/tests.rs",
                "app/src/lib.rs",
            ],
        ),
    ];
    for (kind, files) in places {
        let planted = workspace("tests-mod-places")?;
        planted.write(files[0], "")?;
        for pair in files.windows(2) {
            planted.write(pair[1], format!("3\nmod {};\n", module_name(pair[0])))?;
        }
        assert_green(&planted, kind, &format!("all lines of {files:?}"))?;

        for pair in files.windows(2) {
            let (file, parent) = (pair[0], pair[1]);
            planted.write(parent, "3\n")?;
            let what = format!("{parent} without its line");
            assert_lost(&planted, kind, &[file], &what)?;
            planted.write(parent, format!("3\nmod {};\n", module_name(file)))?;
        }
    }
    Ok(())
}

#[test]
fn mod_line_in_another_place_does_not_count() -> Checked {
    for (kind, file, wrong_place) in [
        // Only a mod.rs right below tests/ may be named by any file of tests/.
        (
            "integration",
            "app/tests/bills/vat.rs",
            "app/tests/units.rs",
        ),
        (
            "integration",
            "app/tests/a/vat/mod.rs",
            "app/tests/units.rs",
        ),
        (
            "integration",
            "modules/venue/tests/vat/mod.rs",
            "modules/venue/tests/races/main.rs",
        ),
        ("unit", "app/src/vat/mod.rs", "app/src/bin/tool.rs"),
        ("unit", "app/src/bills/vat.rs", "app/src/lib.rs"),
        // cargo builds the file beside the folder by itself, so its `mod vat;` means another file.
        (
            "integration",
            "app/tests/units/vat.rs",
            "app/tests/units.rs",
        ),
        (
            "integration",
            "app/tests/units/vat/mod.rs",
            "app/tests/units.rs",
        ),
        ("unit", "app/src/bin/tool/vat.rs", "app/src/bin/tool.rs"),
        ("unit", "app/src/bin/tool/vat/mod.rs", "app/src/bin/tool.rs"),
        // Another crate.
        (
            "integration",
            "modules/venue/tests/vat/mod.rs",
            "app/tests/units.rs",
        ),
        ("unit", "modules/venue/src/vat.rs", "app/src/lib.rs"),
        // Only tests/ itself has the rule of any file, not a folder src/tests/.
        ("unit", "app/src/tests/vat.rs", "app/tests/units.rs"),
        ("unit", "app/src/tests/vat/mod.rs", "app/tests/units.rs"),
        // A dot stands for any sign in a search, but this is another name.
        ("unit", "app/src/v.t.rs", "app/src/lib.rs"),
        // The file itself.
        (
            "integration",
            "app/tests/vat/mod.rs",
            "app/tests/vat/mod.rs",
        ),
        ("unit", "app/src/vat.rs", "app/src/vat.rs"),
    ] {
        let planted = workspace("tests-mod-wrong-places")?;
        planted.write(file, "")?;
        planted.write(wrong_place, "3\nmod vat;\n")?;
        let what = format!("{file} is named in {wrong_place}");
        assert_lost(&planted, kind, &[file], &what)?;
    }

    // `mod vat;` in src/other.rs means src/other/vat.rs, not the folder beside it.
    let planted = workspace("tests-mod-beside")?;
    planted.write("app/src/vat/mod.rs", "")?;
    planted.write("app/src/other.rs", "mod vat;\n")?;
    planted.write("app/src/lib.rs", "3\nmod other;\n")?;
    let what = "a folder that the file beside it names";
    assert_lost(&planted, "unit", &["app/src/vat/mod.rs"], what)
}

#[test]
fn each_spelling_of_a_mod_line_counts() -> Checked {
    let planted = workspace("tests-mod-spellings")?;
    planted.write("app/src/vat.rs", "")?;
    for line in [
        "mod vat;",
        "    mod vat;",
        "\tmod vat;",
        "pub mod vat;",
        "  pub mod vat;",
        "pub(crate) mod vat;",
        "pub(in crate::bills) mod vat;",
        "mod r#vat;",
        "pub(super) mod r#vat;",
        "mod vat; // the rules of the tax",
        "mod vat; mod other;",
        "#[cfg(test)]\nmod vat;",
        // A search that stops at its hit must not fail at the rest of the file.
        &format!("mod vat;\n{}", long_text()),
    ] {
        let what = line.lines().next().unwrap_or_default();
        planted.write("app/src/lib.rs", format!("3\n{line}\n"))?;
        assert_green(&planted, "unit", what)?;
    }
    planted.write("app/src/lib.rs", "3\nmod vat;")?;
    assert_green(&planted, "unit", "a last line without a line end")
}

#[test]
fn line_that_only_looks_like_a_mod_line_does_not_count() -> Checked {
    let planted = workspace("tests-mod-looks-like")?;
    planted.write("app/src/vat.rs", "")?;
    for line in [
        "// mod vat;",
        "//mod vat;",
        "    // mod vat;",
        "/// mod vat;",
        "//! mod vat;",
        "// pub mod vat;",
        "mod vat {}",
        "mod vats;",
        "mod my_vat;",
        "mod va;",
        "mod r#vats;",
        "modvat;",
        "use vat;",
        "// see\nuse crate::mod_vat; // mod vat;",
        "pub mod other; // mod vat;",
        "pub fn start() {} // mod vat;",
        "const TEXT: &str = \"mod vat;\";",
        // Reached in another way: it gets a plain line.
        "#[path = \"vat.rs\"]\nmod other;",
        "include!(\"vat.rs\");",
    ] {
        planted.write("app/src/lib.rs", format!("3\n{line}\n"))?;
        assert_lost(&planted, "unit", &["app/src/vat.rs"], line)?;
    }

    let planted = workspace("tests-mod-inline")?;
    planted.write("app/src/bills/vat.rs", "")?;
    planted.write("app/src/lib.rs", "3\nmod bills {\n    mod vat;\n}\n")?;
    let what = "a file below an inline module";
    assert_lost(&planted, "unit", &["app/src/bills/vat.rs"], what)
}

/// It does not matter what the file holds, and only some places need no line.
#[test]
fn every_lost_file_is_found() -> Checked {
    let red_test = "#[test]\nfn red() {\n    panic!();\n}\n";
    for (kind, file, text) in [
        ("integration", "app/tests/bills/vat.rs", red_test),
        (
            "integration",
            "app/tests/bills/vat.rs",
            "pub fn total() {}\n",
        ),
        ("unit", "app/src/lost.rs", red_test),
        ("unit", "app/src/lost.rs", "pub fn total() {}\n"),
        // The folder has the name of another kind.
        ("integration", "crates/kernel/tests/unit_data/lost.rs", ""),
        ("integration", "modules/venue/tests/e2e_bill/lost.rs", ""),
        // Almost a place that needs no line.
        ("integration", "app/tests/bills/lib.rs", ""),
        ("integration", "app/tests/bills/deep/main.rs", ""),
        ("unit", "modules/venue/src/deep/main.rs", ""),
        ("unit", "crates/kernel/src/bin/deep/low/main.rs", ""),
        ("unit", "crates/kernel/src/bin/deep/lost.rs", ""),
        ("unit", "app/src/tests/lost.rs", ""),
        // Names that are no name of a module.
        ("integration", "app/tests/old bills/vat.rs", ""),
        ("integration", "app/tests/.old/vat.rs", ""),
        ("integration", "app/tests/.vat.rs", ""),
        ("unit", "app/src/mod.rs", ""),
        // This crate has no src/lib.rs.
        ("unit", "modules/bare/src/vat-rules.rs", ""),
    ] {
        let planted = workspace("tests-lost")?;
        planted.write(file, text)?;
        assert_lost(&planted, kind, &[file], &format!("{file} with {text:?}"))?;
    }

    let planted = workspace("tests-not-rust")?;
    planted.write("app/tests/bills/vat.rs.old", red_test)?;
    planted.write("app/src/notes_rs", red_test)?;
    assert_green(&planted, "integration", "no .rs file in tests/")?;
    assert_green(&planted, "unit", "no .rs file in src/")
}

#[test]
fn lost_file_with_an_odd_name_is_no_order() -> Checked {
    let planted = workspace("tests-lost-order")?;
    planted.write("app/tests/a\n::error::x/vat.rs", "")?;
    let lost = ["app/tests/a ::error::x/vat.rs"];
    assert_lost(&planted, "integration", &lost, "a line end in a path")
}

/// The list of the files can be cut off then. A script that does not use find is not asked.
#[test]
fn failing_find_is_red() -> Checked {
    let planted = workspace("tests-find-fails")?;
    planted.stand_in("find", FIND_THAT_FAILS)?;
    for kind in ["unit", "integration"] {
        planted.forget_calls()?;
        let script = format!("ci-tests.sh {kind}");
        let run = planted.run_script(&script, &[("FIND_FAILS", "files")])?;
        let is_called = planted.calls()?.contains(&"find files".to_string());
        assert!(!is_called || run.is_red(), "{kind}: {}", run.text);
    }
    Ok(())
}

/// src/ belongs to unit and tests/ to integration. The other two kinds do not look.
#[test]
fn lost_files_are_named_once_in_the_step_of_their_folder() -> Checked {
    let in_src = ["app/src/lost.rs", "modules/venue/src/lost.rs"];
    let in_tests = [
        "app/tests/bills/vat.rs",
        "crates/kernel/tests/bills/rows.rs",
        "crates/kernel/tests/bills/vat.rs",
    ];
    let planted = workspace("tests-lost-kinds")?;
    for file in in_src {
        planted.write(file, "")?;
    }
    assert_lost(&planted, "unit", &in_src, "two lost files in src/")?;
    assert_green(&planted, "integration", "lost files only in src/")?;

    for file in in_tests {
        planted.write(file, "")?;
    }
    assert_lost(&planted, "integration", &in_tests, "lost files in tests/")?;
    assert_lost(&planted, "unit", &in_src, "lost files in both folders")?;
    assert_green(&planted, "smoke", "lost files in both folders")?;
    assert_green(&planted, "e2e", "lost files in both folders")?;
    Ok(())
}

// Links

fn link(planted: &Planted, path: &str, target: &str) -> Checked {
    let link = planted.root().join(path);
    let failed = |error: std::io::Error| format!("cannot make the link {path}: {error}");
    if let Some(folder) = link.parent() {
        fs::create_dir_all(folder).map_err(failed)?;
    }
    symlink(target, link).map_err(failed)
}

/// Moves a folder of the workspace to `moved` and puts a link in its place.
fn move_behind_a_link(planted: &Planted, folder: &str, target: &str) -> Checked {
    let old = planted.root().join(folder);
    fs::rename(old, planted.root().join("moved")).map_err(|error| error.to_string())?;
    link(planted, folder, target)
}

/// The step is red, names exactly these links, each once, and makes no other search. A
/// stand-in for find shows that in the calls.
#[track_caller]
fn assert_links(planted: &Planted, kind: &str, links: &[&str], what: &str) -> Checked {
    let run = run(planted, kind)?;
    assert_eq!(run.code, Some(1), "{what}: {}", run.text);
    assert_eq!(row_of(kind, &run.summary)?[2], "FAIL", "{what}");
    assert_no_orders(what, &run.text);

    let title = format!("{kind} tests: a link is not allowed here:");
    let titles = run.text.lines().filter(|line| *line == title).count();
    assert_eq!(titles, 1, "{what}: one line {title:?} in: {}", run.text);
    let behind = run.text.lines().skip_while(|line| *line != title).skip(1);
    let mut named: Vec<&str> = behind.map_while(|line| line.strip_prefix("- ")).collect();
    named.sort_unstable();
    assert_eq!(named, links, "{what}: the links that are named");

    for other in ["no mod line names", "own test target"] {
        assert!(!run.text.contains(other), "{what}: {other}: {}", run.text);
    }
    let calls = planted.calls()?;
    let looks_for_files = calls.iter().any(|call| call == "find files");
    assert!(!looks_for_files, "{what}: a search for files: {calls:?}");
    Ok(())
}

/// It does not matter where a link points to. cargo runs all the same.
#[test]
fn link_in_a_crate_is_red() -> Checked {
    for (path, target) in [
        ("app/tests/bills/vat.rs", "../units.rs"),
        ("app/src/vat.rs", "lib.rs"),
        ("app/notes", "nowhere"),
        ("app/.hidden", "src"),
        ("crates/kernel/tests/old", ".."),
        ("crates/notes.md", "kernel/Cargo.toml"),
        ("modules/venue/a/b/c/deep", "nowhere"),
        ("modules/old\r\n::error::x", "nowhere"),
        // This folder holds a link and a lost file, and nobody may look into it.
        ("app/src/outside", "../../outside"),
    ] {
        let planted = workspace("tests-links")?;
        planted.write("outside/src/lost.rs", "")?;
        link(&planted, "outside/inner", "nowhere")?;
        link(&planted, path, target)?;
        let name = path.replace(char::is_control, " ");
        for kind in ["unit", "integration"] {
            assert_links(&planted, kind, &[&name], path)?;
            let ran = files_that_ran(&planted)?;
            assert_eq!(ran, all_files_ran(kind), "{path}: the files that ran");
        }
    }
    Ok(())
}

#[test]
fn folder_of_crates_that_is_a_link_is_red() -> Checked {
    for (folder, target) in [
        ("app", "moved"),
        ("crates", "moved"),
        ("modules", "moved"),
        ("modules", "nowhere"),
        ("crates/kernel", "../moved"),
    ] {
        let planted = workspace("tests-linked-folders")?;
        move_behind_a_link(&planted, folder, target)?;
        link(&planted, "moved/inner", "nowhere")?;
        for kind in ["unit", "integration"] {
            let what = format!("{folder} is a link to {target}");
            assert_links(&planted, kind, &[folder], &what)?;
        }
    }
    Ok(())
}

/// With a link the other two searches are left out, and without it they are back. The steps
/// smoke and e2e look for nothing.
#[test]
fn links_are_named_alone() -> Checked {
    let planted = workspace("tests-links-first")?;
    planted.stand_in("find", FIND_THAT_FAILS)?;
    planted.write("app/src/lost.rs", "")?;
    planted.write("app/tests/bills/vat.rs", "")?;
    planted.write("app/Cargo.toml", "[[test]]\n")?;
    let links = ["app/linked", "crates/linked", "modules/venue/src/linked"];
    for path in links {
        link(&planted, path, "nowhere")?;
    }
    for kind in ["unit", "integration"] {
        assert_links(&planted, kind, &links, "three links")?;
    }
    for kind in ["smoke", "e2e"] {
        assert_green(&planted, kind, "this kind does not look for links")?;
    }

    for path in links {
        fs::remove_file(planted.root().join(path)).map_err(|error| error.to_string())?;
    }
    assert_lost(&planted, "unit", &["app/src/lost.rs"], "no link")?;
    let lost = ["app/tests/bills/vat.rs"];
    assert_lost(&planted, "integration", &lost, "no link")?;
    let run = run(&planted, "integration")?;
    assert_eq!(own_targets(&run).len(), 1, "no link: {}", run.text);
    Ok(())
}

/// A link in another folder is no fault, and neither is a folder that does not exist.
#[test]
fn workspace_without_a_link_or_a_folder_is_green() -> Checked {
    for folder in ["app", "crates", "modules"] {
        let planted = workspace("tests-no-folder")?;
        link(&planted, "blueprint/linked", "nowhere")?;
        link(&planted, "linked", "app")?;
        for kind in ["unit", "integration"] {
            assert_green(&planted, kind, "links beside the crates")?;
        }
        fs::remove_dir_all(planted.root().join(folder)).map_err(|error| error.to_string())?;
        for kind in ["unit", "integration"] {
            assert_green(&planted, kind, &format!("no folder {folder}"))?;
        }
    }
    Ok(())
}

/// cargo has nothing to run then, but the step must not say `no test yet`.
#[test]
fn link_without_an_integration_test_is_red() -> Checked {
    let planted = workspace_without("tests-link-alone", "integration")?;
    link(&planted, "app/linked", "nowhere")?;
    assert_links(&planted, "integration", &["app/linked"], "only a link")
}

/// Nobody knows then where a search would lead, so the two other ones are left out. cargo runs
/// all the same.
#[test]
fn failing_search_for_links_is_red() -> Checked {
    let planted = workspace("tests-link-search-fails")?;
    planted.stand_in("find", FIND_THAT_FAILS)?;
    for (kind, lost) in [
        ("unit", "app/src/lost.d/vat.rs"),
        ("integration", "app/tests/lost.d/vat.rs"),
    ] {
        let script = format!("ci-tests.sh {kind}");
        let run = planted.run_script(&script, &[("FIND_FAILS", "nothing")])?;
        assert_eq!(run.code, Some(0), "{kind}, find works: {}", run.text);

        planted.write(lost, "")?;
        planted.write("app/Cargo.toml", "[[test]]\n")?;
        for search in ["links", "first"] {
            let what = format!("{kind}, {search} fails");
            planted.forget_calls()?;
            let run = planted.run_script(&script, &[("FIND_FAILS", search)])?;
            assert_eq!(run.code, Some(1), "{what}: {}", run.text);
            assert_eq!(row_of(kind, &run.summary)?[2], "FAIL", "{what}");
            let sentence = format!("{kind} tests: the search for links failed");
            let lines = run.text.lines().filter(|line| *line == sentence).count();
            assert_eq!(lines, 1, "{what}: one {sentence:?} in: {}", run.text);
            for other in ["no mod line names", "own test target"] {
                assert!(!run.text.contains(other), "{what}: {other}: {}", run.text);
            }
            let ran = files_that_ran(&planted)?;
            assert_eq!(ran, all_files_ran(kind), "{what}: the files that ran");
        }
        planted.write("app/Cargo.toml", "")?;
    }
    Ok(())
}

// Test targets of their own

/// The lines about a test target of its own.
fn own_targets(run: &Run) -> Vec<&str> {
    let mut lines: Vec<&str> = run.text.lines().collect();
    lines.retain(|line| line.contains("own test target"));
    lines
}

#[test]
fn own_test_target_is_red_in_each_spelling() -> Checked {
    let planted = workspace("tests-own-target")?;
    for line in [
        "[[test]]",
        "  [[test]]",
        "\t[[test]]",
        "[[ test ]]",
        "[[test]]  ",
        "[[\"test\"]]",
        "[['test']]",
        " [[ \"test\" ]] ",
        "[[test]] # the old tests",
        "[[test]]# the old tests",
        &format!("[[test]]\n{}", long_text()),
    ] {
        let what = line.lines().next().unwrap_or_default();
        let text = format!("[package]\nname = \"kernel\"\n\n{line}\npath = \"old/vat.rs\"\n");
        planted.write("crates/kernel/Cargo.toml", text)?;
        let run = assert_red_and_all_ran(&planted, "integration", what)?;
        let expected = ["integration tests: own test target: crates/kernel/Cargo.toml"];
        assert_eq!(own_targets(&run), expected, "{what}");
    }
    Ok(())
}

#[test]
fn other_lines_of_cargo_toml_are_green() -> Checked {
    let planted = workspace("tests-no-own-target")?;
    for line in [
        "# [[test]]",
        "[[bin]]",
        "[[bench]]",
        "[[example]]",
        "[[tests]]",
        "[[my_test]]",
        "[[package.metadata.test]]",
        "[profile.test]",
        "description = \"[[test]]\"",
        "edition = \"2024\" # not [[test]]",
    ] {
        planted.write("app/Cargo.toml", format!("{line}\n"))?;
        let run = run(&planted, "integration")?;
        assert_eq!(run.code, Some(0), "{line}: {}", run.text);
        assert!(own_targets(&run).is_empty(), "{line}: {}", run.text);
    }
    Ok(())
}

#[test]
fn own_test_target_with_an_odd_path_is_no_order() -> Checked {
    let planted = workspace("tests-own-target-order")?;
    planted.write("crates/a\n::error::x/Cargo.toml", "[[test]]\n")?;
    let run = assert_red_and_all_ran(&planted, "integration", "a line end in a path")?;
    assert_no_orders("a line end in a path", &run.text);
    let expected = ["integration tests: own test target: crates/a ::error::x/Cargo.toml"];
    assert_eq!(own_targets(&run), expected);
    Ok(())
}

/// A crate with two targets is named once. A lost file is named beside them.
#[test]
fn own_test_targets_of_every_crate_are_named() -> Checked {
    let planted = workspace("tests-own-targets")?;
    planted.write("modules/venue/Cargo.toml", "[[test]]\n\n[[test]]\n")?;
    planted.write("app/Cargo.toml", "[[test]]\n")?;
    for kind in ["unit", "smoke", "e2e"] {
        assert_green(&planted, kind, "this kind does not look at Cargo.toml")?;
    }
    let script = "ci-tests.sh integration";
    let expected = [
        "integration tests: own test target: app/Cargo.toml",
        "integration tests: own test target: modules/venue/Cargo.toml",
    ];
    let run = planted.assert_red("an own test target", script, &[])?;
    let mut named = own_targets(&run);
    named.sort_unstable();
    assert_eq!(named, expected, "two Cargo.toml");

    planted.write("app/tests/bills/vat.rs", "")?;
    let lost = ["app/tests/bills/vat.rs"];
    assert_lost(&planted, "integration", &lost, "a lost file beside them")?;
    let both = planted.run_script(script, &[])?;
    let mut named = own_targets(&both);
    named.sort_unstable();
    assert_eq!(named, expected, "two Cargo.toml and a lost file");
    Ok(())
}

/// cargo has nothing to run then, but the step must not say `no test yet`.
#[test]
fn faults_without_an_integration_test_are_red() -> Checked {
    for (file, text) in [
        ("app/tests/bills/vat.rs", ""),
        ("crates/kernel/Cargo.toml", "[[test]]\n"),
        // This crate has neither tests/ nor src/lib.rs.
        ("modules/bare/Cargo.toml", "[[test]]\n"),
        ("modules/bare/tests/bills/vat.rs", ""),
    ] {
        let planted = workspace_without("tests-lost-alone", "integration")?;
        planted.write(file, text)?;
        let run = run(&planted, "integration")?;
        assert_eq!(run.code, Some(1), "{file}: {}", run.text);
        assert_eq!(row_of("integration", &run.summary)?[2], "FAIL", "{file}");
        assert!(run.text.contains(file), "{file}: {}", run.text);
    }
    Ok(())
}
