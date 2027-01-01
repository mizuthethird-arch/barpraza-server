//! The logger starts in a real process and writes to its standard output.

use std::process::Command;
use std::{env, io};

use kernel::logging::create_logger;
use serde_json::Value;

const TEST_NAME: &str = "the_logger_starts_and_writes_one_json_line";
const IS_SERVICE: &str = "SMOKE_TEST_IS_SERVICE";

// The test starts itself a second time. The second process plays the service.
#[test]
fn the_logger_starts_and_writes_one_json_line() {
    if env::var_os(IS_SERVICE).is_some() {
        return start_and_log();
    }

    let program = env::current_exe().expect("the test has a path");
    let service = Command::new(program)
        .args([TEST_NAME, "--exact", "--nocapture"])
        .env(IS_SERVICE, "yes")
        .output()
        .expect("the process starts");

    assert!(service.status.success(), "{service:?}");
    let output = String::from_utf8(service.stdout).expect("the output is UTF-8");
    // The other lines are from the test program itself.
    let lines: Vec<&str> = output.lines().filter(|line| line.contains("{")).collect();
    assert_eq!(lines.len(), 1, "{output}");
    let line: Value = serde_json::from_str(lines[0]).expect("the line is JSON");
    assert_eq!(line["msg"], "service started");
    assert_eq!(line["level"], 30);
    assert_eq!(line["port"], 3000);
    assert_eq!(line["password"], "[REDACTED]");
}

fn start_and_log() {
    let logger = create_logger("info", io::stdout);
    tracing::dispatcher::set_global_default(logger).expect("there is no other logger");
    // The test program has begun a line with the name of the test.
    println!();
    tracing::debug!("below the level");
    tracing::info!(port = 3000, password = "leak-me", "service started");
}
