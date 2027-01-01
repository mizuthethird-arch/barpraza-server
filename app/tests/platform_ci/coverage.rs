//! `ci-coverage.sh`: one row for each crate, with the limits of the Makefile.
//! `make` is a stand-in that prints a planted table of llvm-cov.

use std::collections::BTreeSet;

use crate::planted::{Checked, Planted, Run, long_text, repo_crates, rows};

const SCRIPT: &str = "ci-coverage.sh";
const HEADER: &str = "| Crate | Lines | Limit | Result |";

/// The crates that handle logins, money and taxes.
const STRICT_CRATES: [&str; 4] = ["identity", "gateway", "payments", "fiscal"];

/// The percent of lines under which a crate is red.
pub fn limit_of(name: &str) -> &'static str {
    if STRICT_CRATES.contains(&name) {
        "95"
    } else {
        "75"
    }
}

/// Gives the answer for the crate behind m=.
const MAKE_STAND_IN: &str = r#"#!/bin/sh
echo "make $*" >> "$CALLS_FILE"
for word in "$@"; do
    case "$word" in m=*) name=${word#m=} ;; esac
done
cat "$ANSWERS/$name.txt"
exit "$(cat "$ANSWERS/$name.code")"
"#;

/// The table of llvm-cov. The column of the lines is the third one with a percent sign.
fn table(lines: &str) -> String {
    format!(
        "Filename   Regions  Missed Regions   Cover  Functions  Missed Functions  Executed  Lines  Missed Lines   Cover  Branches  Missed Branches  Cover\n\
         lib.rs         120              30  11.11%         12                 2    22.22%    200            22  33.33%         0                0      -\n\
         TOTAL          120              30  44.44%         12                 2    55.55%    200            22  {lines}%         0                0      -\n"
    )
}

/// What llvm-cov prints for a crate without a line to measure, such as one with only traits.
const NOTHING_TO_MEASURE: &str = "TOTAL 0 0 - 0 0 - 0 0 - 0 0 -\n";

/// The last line of make when a crate is under its limit: cargo llvm-cov ends with 1 then.
const UNDER_THE_LIMIT: &str = "make: *** [Makefile:46: coverage] Error 1\n";

/// What cargo writes behind a failing test.
const TEST_FAILED: &str = "error: test failed, to rerun pass `-p kernel --lib`\n";

/// A workspace whose crates have code and are covered well.
fn workspace(name: &str, crates: &[&str]) -> Checked<Planted> {
    let planted = Planted::new(name)?;
    for folder in crates {
        add_crate(&planted, folder, "pub fn start() {}\n")?;
    }
    planted.stand_in("make", MAKE_STAND_IN)?;
    Ok(planted)
}

fn add_crate(planted: &Planted, folder: &str, code: &str) -> Checked {
    planted.write(&format!("{folder}/Cargo.toml"), "")?;
    planted.write(&format!("{folder}/src/lib.rs"), code)?;
    let name = folder.rsplit('/').next().unwrap_or(folder);
    planted.answer(name, &table("98.76"), 0)
}

#[track_caller]
fn assert_row(text: &str, expected: [&str; 4]) {
    let mut found = rows(HEADER, text);
    found.retain(|row| row[0] == expected[0]);
    assert_eq!(found, [expected], "the rows of {} in:\n{text}", expected[0]);
}

/// The crates have the names of the real ones, so the script can leave out none of them.
#[test]
fn every_crate_has_a_row_with_its_limit() -> Checked {
    let crates = repo_crates()?;
    let folders: Vec<&str> = crates.iter().map(String::as_str).collect();
    let planted = workspace("coverage-rows", &folders)?;
    let run = planted.run_script(SCRIPT, &[])?;
    assert_eq!(run.code, Some(0), "{}", run.text);

    assert_eq!(
        rows(HEADER, &run.summary).len(),
        crates.len(),
        "the rows of all"
    );
    let calls: BTreeSet<String> = planted.calls()?.into_iter().collect();
    for folder in &crates {
        let name = folder.rsplit('/').next().unwrap_or(folder);
        assert_row(&run.summary, [name, "98.76", limit_of(name), "ok"]);
        let call = format!("make -f Makefile coverage m={name}");
        assert!(calls.contains(&call), "{call} is missing: {calls:?}");
    }
    assert_eq!(planted.calls()?.len(), crates.len(), "each crate once");
    Ok(())
}

#[test]
fn table_is_printed_without_a_summary() -> Checked {
    let planted = workspace("coverage-printed", &["app"])?;
    let run = planted.run_script_with(SCRIPT, &[], false)?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    assert_row(&run.text, ["app", "98.76", "75", "ok"]);
    Ok(())
}

/// One under, on and over each limit. make ends with 2 below 75 % or 95 %, and from 75 % up
/// to the target of 80 % the crate is green and gets a name of its own.
#[test]
fn crate_at_each_limit_has_its_result() -> Checked {
    let planted = workspace("coverage-limits", &["app", "modules/identity"])?;
    for (name, lines, result) in [
        ("app", "9.99", "FAIL"),
        ("app", "74.99", "FAIL"),
        ("app", "75.00", "under target"),
        ("app", "79.99", "under target"),
        ("app", "80.00", "ok"),
        ("app", "100.00", "ok"),
        ("identity", "75.00", "FAIL"),
        ("identity", "80.00", "FAIL"),
        ("identity", "94.99", "FAIL"),
        ("identity", "95.00", "ok"),
        ("identity", "100.00", "ok"),
    ] {
        let is_red = result == "FAIL";
        planted.answer(name, &table(lines), if is_red { 2 } else { 0 })?;
        let run = planted.run_script(SCRIPT, &[])?;
        let without = planted.run_script_with(SCRIPT, &[], false)?;
        for (run, table) in [(&run, &run.summary), (&without, &without.text)] {
            assert_row(table, [name, lines, limit_of(name), result]);
            assert_eq!(run.is_red(), is_red, "{name}, {lines} %: {}", run.text);
        }
        planted.answer(name, &table("98.76"), 0)?;
    }
    Ok(())
}

/// The first crate is red, and the others are measured all the same.
#[test]
fn crate_under_its_limit_is_red_at_the_end() -> Checked {
    let planted = workspace("coverage-fail", &["app", "crates/kernel", "modules/venue"])?;
    for (folder, name) in [("first", "app"), ("middle", "kernel"), ("last", "venue")] {
        planted.answer(name, &table("45.67"), 2)?;
        planted.forget_calls()?;
        let run = planted.run_script(SCRIPT, &[])?;
        assert!(run.is_red(), "the {folder} crate fails: {}", run.text);
        assert_eq!(planted.calls()?.len(), 3, "the {folder} crate fails");
        for other in ["app", "kernel", "venue"] {
            let (lines, result) = if other == name {
                ("45.67", "FAIL")
            } else {
                ("98.76", "ok")
            };
            assert_row(&run.summary, [other, lines, "75", result]);
        }
        planted.answer(name, &table("98.76"), 0)?;
    }
    Ok(())
}

/// A crate with code and no test is measured with 0 %, it is not a crate without code.
#[test]
fn crate_with_code_and_no_test_is_red() -> Checked {
    let code = [
        ("src/lib.rs", "impl Row {\n    fn first() {}\n}\n"),
        ("src/tables/prices.rs", "pub(crate) fn prices() {}\n"),
        ("src/tests/rows.rs", "pub async fn rows() {}\n"),
        ("src/a/b/c/deep.rs", "pub const fn deep() {}\n"),
        // The rule is the text `fn `, so a comment counts too.
        ("src/notes.rs", "// Here a fn is missing.\n"),
    ];
    for (index, (file, text)) in code.into_iter().enumerate() {
        let planted = workspace(&format!("coverage-no-test-{index}"), &["app"])?;
        add_crate(&planted, "modules/venue", "// Nothing yet.\n")?;
        let run = planted.run_script(SCRIPT, &[])?;
        assert!(run.is_green(), "without code: {}", run.text);
        assert_row(&run.summary, ["venue", "-", "75", "no code yet"]);

        planted.write(&format!("modules/venue/{file}"), text)?;
        planted.answer("venue", &table("0.00"), 2)?;
        let run = planted.run_script(SCRIPT, &[])?;
        assert!(run.is_red(), "code in {file}: {}", run.text);
        assert_row(&run.summary, ["venue", "0.00", "75", "FAIL"]);
    }
    Ok(())
}

/// llvm-cov ends with an error on a crate without code, so make is not called for it.
#[test]
fn crate_without_code_is_not_measured() -> Checked {
    let planted = workspace("coverage-no-code", &["app"])?;
    add_crate(&planted, "crates/empty", "pub mod rows;\n")?;
    planted.write("crates/empty/src/rows.rs", "pub struct Row;\n")?;
    add_crate(&planted, "modules/identity", "")?;
    // A crate without src/lib.rs has a row too.
    planted.write("modules/venue/Cargo.toml", "")?;
    planted.write("modules/venue/src/main.rs", "")?;
    // A crate without src/ has one too.
    planted.write("modules/gateway/Cargo.toml", "")?;
    // Code of a test is not code of the crate.
    planted.write("modules/identity/tests/smoke.rs", "fn main() {}\n")?;

    let run = planted.run_script(SCRIPT, &[])?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    assert_eq!(planted.calls()?, ["make -f Makefile coverage m=app"]);
    assert_row(&run.summary, ["app", "98.76", "75", "ok"]);
    assert_row(&run.summary, ["empty", "-", "75", "no code yet"]);
    assert_row(&run.summary, ["identity", "-", "95", "no code yet"]);
    assert_row(&run.summary, ["venue", "-", "75", "no code yet"]);
    assert_row(&run.summary, ["gateway", "-", "95", "no code yet"]);
    Ok(())
}

#[test]
fn run_that_measures_nothing_is_red() -> Checked {
    let planted = workspace("coverage-nothing", &[])?;
    add_crate(&planted, "app", "")?;
    add_crate(&planted, "crates/kernel", "")?;
    let run = planted.run_script(SCRIPT, &[])?;
    assert!(run.is_red(), "no crate is measured: {}", run.text);

    // make is called for these two, but they have no line to measure.
    add_trait_crate(&planted, "app")?;
    add_trait_crate(&planted, "crates/kernel")?;
    let run = planted.assert_red("a run with only traits", SCRIPT, &[])?;
    assert_row(&run.summary, ["app", "-", "75", "no code yet"]);
    assert_row(&run.summary, ["kernel", "-", "75", "no code yet"]);

    planted.answer("kernel", &table("98.76"), 0)?;
    planted.write("crates/kernel/src/lib.rs", "fn start() {}\n")?;
    let run = planted.run_script(SCRIPT, &[])?;
    assert!(run.is_green(), "one crate is measured: {}", run.text);
    Ok(())
}

/// `under target` is a measured crate too, so a run without any `ok` is green.
#[test]
fn run_with_every_crate_under_the_target_is_green() -> Checked {
    let planted = workspace("coverage-all-under-target", &["app", "crates/kernel"])?;
    planted.answer("app", &table("75.00"), 0)?;
    planted.answer("kernel", &table("79.99"), 0)?;
    let run = planted.run_script(SCRIPT, &[])?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    assert_row(&run.summary, ["app", "75.00", "75", "under target"]);
    assert_row(&run.summary, ["kernel", "79.99", "75", "under target"]);
    Ok(())
}

/// A green test wrote an empty row, and the last row is the one of llvm-cov.
#[test]
fn real_table_behind_an_empty_row_counts() -> Checked {
    let planted = workspace("coverage-real-behind", &["app"])?;
    let output = format!("{NOTHING_TO_MEASURE}{}", table("98.76"));
    planted.answer("app", &output, 0)?;
    let run = planted.run_script(SCRIPT, &[])?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    assert_row(&run.summary, ["app", "98.76", "75", "ok"]);
    Ok(())
}

/// A crate is only `ok` with a table and without an error, and the others are measured all
/// the same.
#[test]
fn crate_without_a_table_or_with_an_error_is_red() -> Checked {
    let planted = workspace("coverage-no-table", &["app", "crates/kernel"])?;
    let table = table("98.76");
    for (what, output, code) in [
        ("does not build", "error: could not compile\n", 2),
        ("has no table", "Nothing to show.\n", 0),
        ("has no percent", "TOTAL 0 0 - 0 0 - 7 7 - 0 0 -\n", 0),
        ("has a failing test", &table, 2),
        ("ends with another number", &table, 1),
        ("is killed", &table, 137),
    ] {
        planted.answer("app", &format!("{output}{}", long_text()), code)?;
        let run = planted.assert_red(&format!("app, which {what}"), SCRIPT, &[])?;
        let mut rows = rows(HEADER, &run.summary).into_iter();
        let is_named = rows.any(|row| row[0] == "app" && row.last().is_some_and(|r| r == "FAIL"));
        assert!(is_named, "app {what} is no FAIL: {}", run.summary);
        assert_row(&run.summary, ["kernel", "98.76", "75", "ok"]);
    }
    planted.assert_red_without("make", SCRIPT)
}

fn add_trait_crate(planted: &Planted, folder: &str) -> Checked {
    add_crate(
        planted,
        folder,
        "pub trait Clock {\n    fn now(&self);\n}\n",
    )?;
    let name = folder.rsplit('/').next().unwrap_or(folder);
    planted.answer(name, &format!("{NOTHING_TO_MEASURE}{UNDER_THE_LIMIT}"), 2)
}

#[test]
fn crate_without_a_line_to_measure_has_no_code_yet() -> Checked {
    let planted = workspace("coverage-traits", &["app"])?;
    add_trait_crate(&planted, "crates/kernel")?;
    add_trait_crate(&planted, "modules/identity")?;
    // Only the lines count, not the regions and the functions.
    let only_lines = "TOTAL 3 0 100.00% 1 0 100.00% 0 0 - 0 0 -\n";
    let long = format!("{}{NOTHING_TO_MEASURE}{}", long_text(), long_text());
    // cargo writes another sentence behind a failing test.
    let words = format!("the words error: test failed\n{NOTHING_TO_MEASURE}");
    let no_test = format!("test result: ok. 0 passed\n{NOTHING_TO_MEASURE}");
    // The first row comes from a test, and the last one from llvm-cov.
    let two_rows = format!("{NOTHING_TO_MEASURE}test result: ok. 1 passed\n{NOTHING_TO_MEASURE}");
    // The last line of make counts, also when a test printed another one.
    let two_errors = format!("make: *** [Makefile:46: coverage] Error 101\n{NOTHING_TO_MEASURE}");
    for output in [
        NOTHING_TO_MEASURE,
        only_lines,
        &long,
        &words,
        &no_test,
        &two_rows,
        &two_errors,
    ] {
        // Inside of another make it has a number, and a line stands behind the error.
        let inner = UNDER_THE_LIMIT.replace("make:", "make[1]:");
        let inner = format!("{inner}make[1]: Leaving directory '/work'\n");
        // A program left its last line unfinished.
        let unfinished = format!("x{UNDER_THE_LIMIT}");
        for error in [UNDER_THE_LIMIT, &inner, &unfinished] {
            planted.answer("kernel", &format!("{output}{error}"), 2)?;
            let run = planted.run_script(SCRIPT, &[])?;
            let printed = planted.run_script_with(SCRIPT, &[], false)?;
            for (run, table) in [(&run, &run.summary), (&printed, &printed.text)] {
                assert_eq!(run.code, Some(0), "{}", run.text);
                assert_row(table, ["app", "98.76", "75", "ok"]);
                assert_row(table, ["kernel", "-", "75", "no code yet"]);
                assert_row(table, ["identity", "-", "95", "no code yet"]);
            }
        }
    }
    Ok(())
}

/// Prints the line of its error in English only when the script asks for it.
const MAKE_WITH_LANGUAGES: &str = r#"#!/bin/sh
case "$*:$LC_ALL" in
*m=app:*) cat "$ANSWERS/app.txt"; exit 0 ;;
*:C) cat "$ANSWERS/kernel.txt" ;;
*) sed 's/Error/Fehler/' "$ANSWERS/kernel.txt" ;;
esac
exit 2
"#;

#[test]
fn make_answers_in_english_on_every_machine() -> Checked {
    let planted = workspace("coverage-language", &["app"])?;
    add_trait_crate(&planted, "crates/kernel")?;
    planted.stand_in("make", MAKE_WITH_LANGUAGES)?;
    for variables in [&[][..], &[("LC_ALL", "de_DE.UTF-8")]] {
        let run = planted.run_script(SCRIPT, variables)?;
        assert_eq!(run.code, Some(0), "{variables:?}: {}", run.text);
        assert_row(&run.summary, ["kernel", "-", "75", "no code yet"]);
    }
    Ok(())
}

/// It hides no red crate, before it or behind it.
#[test]
fn crate_without_a_line_to_measure_hides_no_red_one() -> Checked {
    let planted = workspace("coverage-traits-red", &["app", "modules/venue"])?;
    add_trait_crate(&planted, "crates/kernel")?;
    for (red, good) in [("app", "venue"), ("venue", "app")] {
        planted.answer(red, &table("45.67"), 2)?;
        planted.answer(good, &table("98.76"), 0)?;
        let run = planted.assert_red(&format!("{red} under its limit"), SCRIPT, &[])?;
        assert_row(&run.summary, [red, "45.67", "75", "FAIL"]);
        assert_row(&run.summary, ["kernel", "-", "75", "no code yet"]);
        assert_row(&run.summary, [good, "98.76", "75", "ok"]);
    }
    Ok(())
}

/// This crate is FAIL with this output of make, and app is measured all the same.
#[track_caller]
fn assert_fails(planted: &Planted, name: &str, output: &str, code: i32) -> Checked<Run> {
    planted.answer(name, output, code)?;
    let output: String = output.chars().take(200).collect();
    let run = planted.assert_red(&format!("{output:?} with {code}"), SCRIPT, &[])?;
    let mut rows = rows(HEADER, &run.summary);
    rows.retain(|row| row[0] == name);
    assert_eq!(rows.len(), 1, "{output:?}: {}", run.summary);
    assert_eq!(rows[0][3], "FAIL", "{output:?}: {}", run.summary);
    assert_row(&run.summary, ["app", "98.76", "75", "ok"]);
    Ok(run)
}

/// Only 0 lines and `-` in the last row TOTAL mean that there is nothing to measure, and only
/// when no test failed: a failing test can print such a row itself. The line of make is the
/// good one each time, so only the table or the failed test makes the crate red.
#[test]
fn table_that_only_looks_empty_is_red() -> Checked {
    let planted = workspace("coverage-looks-empty", &["app", "crates/kernel"])?;
    let failed = "test result: FAILED. 0 passed; 1 failed\n";
    let real_row_behind = format!("{NOTHING_TO_MEASURE}{}", table("45.67"));
    for output in [
        "",
        "lib.rs 0 0 - 0 0 - 0 0 - 0 0 -\n",
        "SUBTOTAL 0 0 - 0 0 - 0 0 - 0 0 -\n",
        "TOTAL\n",
        "TOTAL 0 0 - 0 0 - 0 0 0.00% 0 0 -\n",
        "TOTAL 0 0 - 0 0 - 7 7 - 0 0 -\n",
        "TOTAL 0 0 - 0 0 - 7 7 0.00% 0 0 -\n",
        "TOTAL 0 0 - 0 0 - 10 0 100.00% 0 0 -\n",
        &format!("{NOTHING_TO_MEASURE}{failed}"),
        &format!("{NOTHING_TO_MEASURE}{TEST_FAILED}"),
        &format!("{failed}{TEST_FAILED}{NOTHING_TO_MEASURE}{}", long_text()),
        &real_row_behind,
    ] {
        let output = format!("{output}{UNDER_THE_LIMIT}");
        assert_fails(&planted, "kernel", &output, 2)?;
    }
    Ok(())
}

/// A test can print the empty row itself. So the row counts only when make ends with 2 and says
/// that the crate is under its limit, when no test failed, and when it stands behind all tests.
/// Each answer breaks one of these four.
#[test]
fn empty_table_of_a_run_that_failed_is_red() -> Checked {
    let planted = workspace("coverage-failed-empty", &["app", "crates/kernel"])?;
    let row = NOTHING_TO_MEASURE;
    let make = "make: *** [Makefile:46: coverage]";
    let failed = "test result: FAILED. 0 passed; 1 failed\n";
    let passed = "test result: ok. 1 passed\n";
    let good = format!("{row}{UNDER_THE_LIMIT}");
    for (output, code) in [
        // 1. Every command that fails ends make with 2, so make itself was killed or is wrong.
        (good.clone(), 0),
        (good.clone(), 1),
        (good.clone(), 101),
        (good, 137),
        // 2. The last line of make has another error, or there is none.
        (format!("{row}{make} Error 101\n"), 2),
        (format!("{row}{make} Error 137\n"), 2),
        (format!("{row}{make} Error 2\n"), 2),
        (format!("{row}{make} Killed\n"), 2),
        (format!("{row}{make} Terminated\n"), 2),
        (format!("{row}make: *** [Makefile:30: db] Error 1\n"), 2),
        (format!("{UNDER_THE_LIMIT}{row}{make} Error 101\n"), 2),
        (format!("{UNDER_THE_LIMIT}{row}x{make} Error 101\n"), 2),
        // The only answer that breaks two: no line of make, and make ends with 0.
        (row.to_string(), 0),
        (row.to_string(), 2),
        // 3. A test failed, and its program ended with 1. It left its last line unfinished.
        (format!("x{TEST_FAILED}{row}{UNDER_THE_LIMIT}"), 2),
        // The same without the sentence of cargo.
        (format!("{failed}{row}{UNDER_THE_LIMIT}"), 2),
        (format!("x{failed}{row}{UNDER_THE_LIMIT}"), 2),
        // 4. A green test wrote the row, and llvm-cov ended without a table.
        (format!("{row}{passed}{UNDER_THE_LIMIT}"), 2),
        (format!("{row}x{passed}{UNDER_THE_LIMIT}"), 2),
        (format!("{passed}{row}{passed}{UNDER_THE_LIMIT}"), 2),
        (
            format!("{row}test result: ok. 0 passed\n{UNDER_THE_LIMIT}"),
            2,
        ),
    ] {
        assert_fails(&planted, "kernel", &output, code)?;
    }
    Ok(())
}

/// Half a good answer is FAIL, also when the crate before it had the other half.
#[test]
fn nothing_is_kept_from_the_crate_before() -> Checked {
    let planted = workspace("coverage-crate-before", &["app", "modules/venue"])?;
    add_trait_crate(&planted, "crates/kernel")?;
    for half in [NOTHING_TO_MEASURE, UNDER_THE_LIMIT] {
        let run = assert_fails(&planted, "venue", half, 2)?;
        assert_row(&run.summary, ["kernel", "-", "75", "no code yet"]);
    }
    Ok(())
}
