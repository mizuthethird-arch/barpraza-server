//! Settings per module: two modules in one process can need different values for one name.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use kernel::config::module_value;

// prefix first, then the plain name
#[test]
fn module_value_wins_over_shared_value() {
    let ports = source(&[("PORT", "1"), ("VENUE_PORT", "2")]);
    assert_eq!(value(&ports, "venue", "PORT"), "2");
    assert_eq!(value(&ports, "catalog", "PORT"), "1");

    let shared_file = SecretFile::new("shared-value", "3\n");
    let venue_file = SecretFile::new("venue-value", "4\n");
    let port_files = source(&[
        ("PORT_FILE", &shared_file.path()),
        ("VENUE_PORT_FILE", &venue_file.path()),
    ]);
    assert_eq!(value(&port_files, "venue", "PORT"), "4");
    assert_eq!(value(&port_files, "catalog", "PORT"), "3");
}

// each module needs its own password file
#[test]
fn module_password_has_no_shared_fallback() {
    let shared_file = SecretFile::new("shared-password", "shared-password");
    let venue_file = SecretFile::new("venue-password", "venue-password\n");

    let with_venue_file = source(&[("VENUE_DB_PASSWORD_FILE", &venue_file.path())]);
    assert_eq!(
        value(&with_venue_file, "venue", "DB_PASSWORD"),
        "venue-password"
    );
    assert_eq!(
        error_text(&with_venue_file, "catalog", "DB_PASSWORD"),
        "Invalid environment configuration: CATALOG_DB_PASSWORD (missing)"
    );

    // None of these is a password file of the module venue.
    let rows = [
        source(&[]),
        source(&[("DB_PASSWORD", "shared-password")]),
        source(&[("DB_PASSWORD_FILE", &shared_file.path())]),
    ];
    for row in rows {
        assert_eq!(
            error_text(&row, "venue", "DB_PASSWORD"),
            "Invalid environment configuration: VENUE_DB_PASSWORD (missing)",
            "row {row:?}"
        );
    }

    let without_file = source(&[("VENUE_DB_PASSWORD", "venue-password")]);
    let message = error_text(&without_file, "venue", "DB_PASSWORD");
    assert!(message.contains("VENUE_DB_PASSWORD"), "{message}");
    assert!(!message.contains("venue-password"), "{message}");
}

// an empty module password is refused
#[test]
fn an_empty_module_password_is_refused() {
    for content in ["", "\n"] {
        let empty_file = SecretFile::new("empty-password", content);
        let source = source(&[("VENUE_DB_PASSWORD_FILE", &empty_file.path())]);

        let message = error_text(&source, "venue", "DB_PASSWORD");

        assert!(message.contains("VENUE_DB_PASSWORD"), "{message}");
    }
}

// an unreadable <MODULE>_<NAME>_FILE is an error and never falls back to the shared value
#[test]
fn an_unreadable_module_file_never_falls_back() {
    let missing_path = SecretFile::new("deleted", "").path();
    for name in ["PORT", "DB_PASSWORD"] {
        let module_file = format!("VENUE_{name}_FILE");
        let source = source(&[(name, "shared"), (&module_file, &missing_path)]);

        assert_eq!(
            error_text(&source, "venue", name),
            format!("Invalid environment configuration: {module_file} (unreadable)")
        );
    }
}

fn source(settings: &[(&str, &str)]) -> HashMap<String, String> {
    settings
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

fn value(source: &HashMap<String, String>, module: &str, name: &str) -> String {
    module_value(source, module, name).expect("the module has a value")
}

fn error_text(source: &HashMap<String, String>, module: &str, name: &str) -> String {
    let error = module_value(source, module, name).err();
    error.expect("the module has no value").to_string()
}

/// A secret file of one test. It is deleted when the test ends.
struct SecretFile {
    path: PathBuf,
}

impl SecretFile {
    fn new(name: &str, content: &str) -> Self {
        let file = format!("kernel-config-modules-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(file);
        fs::write(&path, content).expect("the file can be written");
        Self { path }
    }

    fn path(&self) -> String {
        self.path.to_string_lossy().into_owned()
    }
}

impl Drop for SecretFile {
    fn drop(&mut self) {
        // A file that stays behind must not hide why the test failed.
        let _ = fs::remove_file(&self.path);
    }
}
