//! `ci-audit.sh`: a known advisory is red, also when it is only a warning.

use crate::planted::{Checked, Planted};

const CARGO_STAND_IN: &str = r#"#!/bin/sh
echo "cargo $*" >> "$CALLS_FILE"
cat "$ANSWERS/cargo.txt"
exit "$(cat "$ANSWERS/cargo.code")"
"#;

/// The call has no exception today.
pub fn check(name: &str) -> Checked {
    let planted = Planted::new(name)?;
    planted.stand_in("cargo", CARGO_STAND_IN)?;

    planted.answer("cargo", "Scanning Cargo.lock\n", 0)?;
    let run = planted.run_script("ci-audit.sh", &[])?;
    assert_eq!(run.code, Some(0), "no advisory: {}", run.text);
    assert_eq!(planted.calls()?, ["cargo audit --deny warnings"]);

    planted.answer("cargo", "error: 1 denied warning found!\n", 1)?;
    let run = planted.run_script("ci-audit.sh", &[])?;
    assert!(run.is_red(), "an advisory: {}", run.text);
    assert!(
        run.text.contains("1 denied warning found!"),
        "the advisory is not shown: {}",
        run.text
    );
    Ok(())
}
