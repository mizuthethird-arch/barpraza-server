//! The program starts and ends well.

use std::process::{Command, Stdio};

#[test]
fn program_starts_and_ends_with_0() {
    let output = Command::new(env!("CARGO_BIN_EXE_barpraza-server"))
        .stdin(Stdio::null())
        .output()
        .expect("the program starts");
    assert_eq!(
        output.status.code(),
        Some(0),
        "the program ends with {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}
