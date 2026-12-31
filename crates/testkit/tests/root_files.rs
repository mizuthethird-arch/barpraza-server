//! The files in the root of the repository: the pinned toolchain and the ignore rules.

use std::fs;
use std::path::Path;

use toml::{Table, Value};

const IGNORED: [&str; 6] = [
    "target/",
    "temp-data/",
    "secrets/",
    ".env",
    "*.pem",
    "coverage/",
];

#[test]
fn toolchain_is_exact() {
    let file: Table = read_root_file("rust-toolchain.toml")
        .parse()
        .unwrap_or_else(|error| panic!("rust-toolchain.toml is not valid TOML: {error}"));

    let channel = file
        .get("toolchain")
        .and_then(|toolchain| toolchain.get("channel"))
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("rust-toolchain.toml has no channel under [toolchain]"));

    assert!(
        is_full_version(channel),
        "the channel is \"{channel}\", not one full version such as 1.x.y"
    );
}

#[test]
fn toolchain_has_its_components() {
    let file: Table = read_root_file("rust-toolchain.toml")
        .parse()
        .unwrap_or_else(|error| panic!("rust-toolchain.toml is not valid TOML: {error}"));
    let components = file
        .get("toolchain")
        .and_then(|toolchain| toolchain.get("components"))
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("rust-toolchain.toml has no components under [toolchain]"));

    for name in ["rustfmt", "clippy"] {
        assert!(
            components.contains(&Value::from(name)),
            "rust-toolchain.toml does not name the component {name}"
        );
    }
}

#[test]
fn git_ignores_builds_and_secrets() {
    let file = read_root_file(".gitignore");
    let lines: Vec<&str> = file.lines().map(str::trim_end).collect();

    let missing: Vec<&str> = IGNORED
        .into_iter()
        .filter(|rule| !lines.contains(rule))
        .collect();
    assert!(
        missing.is_empty(),
        ".gitignore has no line for: {}",
        missing.join(", ")
    );
}

/// Three numbers with dots between them, and nothing else.
fn is_full_version(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 3 && parts.iter().all(|part| is_number(part))
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|letter| letter.is_ascii_digit())
}

fn read_root_file(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(name);
    fs::read_to_string(path).unwrap_or_else(|error| panic!("{name} cannot be read: {error}"))
}
