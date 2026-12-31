//! `ci-coverage.sh`: one row for each crate, with the limits of the Makefile.
//! `make` is a stand-in that prints a planted table of llvm-cov.

use std::collections::BTreeSet;

use crate::planted::{Checked, Planted, long_text, repo_crates};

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

/// The cells of the rows below the header, without the sign of percent and without backticks.
/// Without a summary the output of make may stand between two rows.
fn rows(text: &str) -> Vec<Vec<String>> {
    let cell = |cell: &str| cell.replace(['%', '`'], "").trim().to_string();
    text.lines()
        .skip_while(|line| *line != HEADER)
        .skip(1)
        .filter_map(|line| line.strip_prefix('|')?.strip_suffix('|'))
        // The line between the header and the rows has only dashes.
        .filter(|line| line.contains(char::is_alphanumeric))
        .map(|line| line.split('|').map(cell).collect())
        .collect()
}

#[track_caller]
fn assert_row(text: &str, expected: [&str; 4]) {
    let mut found = rows(text);
    found.retain(|row| row.first().is_some_and(|name| name == expected[0]));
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

    assert_eq!(rows(&run.summary).len(), crates.len(), "the rows of all");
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
    for (folder, name) in [("app", "app"), ("modules/identity", "identity")] {
        let planted = workspace(&format!("coverage-limits-{name}"), &[folder])?;
        let results = match name {
            "app" => [
                ("9.99", "FAIL"),
                ("74.99", "FAIL"),
                ("75.00", "under target"),
                ("79.99", "under target"),
                ("80.00", "ok"),
                ("100.00", "ok"),
            ],
            _ => [
                ("75.00", "FAIL"),
                ("79.99", "FAIL"),
                ("80.00", "FAIL"),
                ("94.99", "FAIL"),
                ("95.00", "ok"),
                ("100.00", "ok"),
            ],
        };
        for (lines, result) in results {
            let is_red = result == "FAIL";
            planted.answer(name, &table(lines), if is_red { 2 } else { 0 })?;
            for has_summary in [true, false] {
                let run = planted.run_script_with(SCRIPT, &[], has_summary)?;
                let table = if has_summary { &run.summary } else { &run.text };
                assert_row(table, [name, lines, limit_of(name), result]);
                assert_eq!(run.is_red(), is_red, "{name}, {lines} %: {}", run.text);
            }
        }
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

    planted.write("crates/kernel/src/lib.rs", "fn start() {}\n")?;
    let run = planted.run_script(SCRIPT, &[])?;
    assert!(run.is_green(), "one crate is measured: {}", run.text);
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
        ("has a failing test", &table, 2),
        ("ends with another number", &table, 1),
        ("is killed", &table, 137),
    ] {
        planted.answer("app", &format!("{output}{}", long_text()), code)?;
        let run = planted.assert_red(&format!("app, which {what}"), SCRIPT, &[])?;
        let rows = rows(&run.summary);
        let mut rows = rows.iter();
        let app = rows.find(|row| row.first().is_some_and(|name| name == "app"));
        let result = app.and_then(|row| row.last()).map(String::as_str);
        assert_eq!(result, Some("FAIL"), "app {what}: {}", run.summary);
        assert_row(&run.summary, ["kernel", "98.76", "75", "ok"]);
    }
    planted.assert_red_without("make", SCRIPT)
}
