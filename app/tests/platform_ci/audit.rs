//! `ci-audit.sh`: a known advisory is red, also when it is only a warning.

use crate::planted::{ANSWERS, Checked, Planted, long_text};

const SCRIPT: &str = "ci-audit.sh";
const SCAN: &str = "    Scanning Cargo.lock for vulnerabilities (173 crate dependencies)\n";

/// The call has no exception today. The exit code decides, whatever cargo prints.
pub fn check(name: &str) -> Checked {
    let planted = Planted::new(name)?;
    planted.stand_in("cargo", ANSWERS)?;
    for text in [SCAN.to_string(), format!("{SCAN}{}", long_text())] {
        planted.forget_calls()?;
        planted.answer("cargo", &text, 0)?;
        let run = planted.run_script(SCRIPT, &[])?;
        assert_eq!(run.code, Some(0), "no advisory: {}", run.text);
        assert_eq!(planted.calls()?, ["cargo audit --deny warnings"]);
    }

    let list = "error: couldn't fetch advisory database";
    for (what, before, text, code) in [
        ("a warning", SCAN, "error: 1 denied warning found!", 1),
        ("advisories", SCAN, "error: 3 vulnerabilities found!", 1),
        ("no list of advisories", "", list, 1),
        ("no list of advisories, late", SCAN, list, 2),
        ("a killed cargo", SCAN, "Killed", 137),
        // cargo ends with 0 and looked at nothing.
        ("no scan", "", "Nothing to do", 0),
        ("no scan and an error", "", list, 0),
        ("the scan of another file", "", "    Scanning other.lock", 0),
    ] {
        planted.answer("cargo", &format!("{before}{text}\n{}", long_text()), code)?;
        let run = planted.assert_red(what, SCRIPT, &[])?;
        assert!(run.text.contains(text), "{what} is not shown");
    }
    planted.assert_red_without("cargo", SCRIPT)
}
