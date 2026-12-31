//! The settings loader. The source of a test is a map, so no test changes the environment.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use kernel::config::{BaseConfig, TrustProxy, load_config, load_config_from_env, own_value};

const ERROR_START: &str = "Invalid environment configuration: ";

// loadConfig > reads the common variables and applies defaults
// Adapted: RABBITMQ_URL is not a setting any more.
#[test]
fn loadconfig_reads_the_common_variables_and_applies_defaults() {
    let config = loaded(&valid());

    assert_eq!(config.service_name, "bp-ordering");
    assert_eq!(config.node_env, "development");
    assert_eq!(config.port, 3000);
    assert_eq!(config.log_level, "info");
    assert_eq!(config.db_host, "db");
    assert_eq!(config.db_port, 3306);
    assert_eq!(config.db_connection_limit, 10);
}

// loadConfig > coerces numbers from strings
#[test]
fn loadconfig_coerces_numbers_from_strings() {
    let config = loaded(&valid_with(&[("PORT", "8080"), ("DB_PORT", "3307")]));

    assert_eq!(config.port, 8080);
    assert_eq!(config.db_port, 3307);
}

// loadConfig > adds the service own variables
#[test]
fn loadconfig_adds_the_service_own_variables() {
    let source = valid_with(&[("PANEL_URL", "http://panel.local")]);

    let panel_url = own_value(&source, "PANEL_URL").expect("PANEL_URL is set");

    assert_eq!(panel_url, "http://panel.local");
}

// loadConfig > lists only variable names when a value is missing
#[test]
fn loadconfig_lists_only_variable_names_when_a_value_is_missing() {
    let source = valid_without("DB_HOST");

    assert_eq!(
        error_text(&source),
        "Invalid environment configuration: DB_HOST (missing)"
    );
}

// loadConfig > never puts a value in the error message
// Adapted: TRUST_PROXY takes the place of RABBITMQ_URL, which is not a setting any more.
#[test]
fn loadconfig_never_puts_a_value_in_the_error_message() {
    let source = valid_with(&[
        ("PORT", "not-a-port"),
        ("DB_PASSWORD", ""),
        ("TRUST_PROXY", "not a url secret"),
    ]);

    let message = error_text(&source);

    let mut names = refused_names(&message);
    names.sort_unstable();
    assert_eq!(names, ["DB_PASSWORD", "PORT", "TRUST_PROXY"], "{message}");
    assert!(!message.contains("not-a-port"), "{message}");
    assert!(!message.contains("not a url"), "{message}");
    assert!(!message.contains("secret"), "{message}");
}

// loadConfig > rejects a port outside 1-65535
#[test]
fn loadconfig_rejects_a_port_outside_1_65535() {
    let message = error_text(&valid_with(&[("PORT", "70000")]));

    assert_eq!(refused_names(&message), ["PORT"], "{message}");
}

// loadConfig > reads process.env when no source is given
// The process of a test has none of the settings.
#[test]
fn loadconfig_reads_process_env_when_no_source_is_given() {
    let error = load_config_from_env().err().expect("no setting is set");

    let message = error.to_string();
    assert!(message.starts_with(ERROR_START), "{message}");
}

// loadConfig with <VAR>_FILE > reads DB_PASSWORD from DB_PASSWORD_FILE and drops a trailing newline
#[test]
fn loadconfig_with_var_file_reads_db_password_from_db_password_file_and_drops_a_trailing_newline() {
    let folder = SecretFolder::new("trailing-newline");
    let mut source = valid_without("DB_PASSWORD");
    source.insert(
        "DB_PASSWORD_FILE".to_string(),
        folder.write("db", "from-file\n"),
    );

    assert_eq!(loaded(&source).db_password, "from-file");
}

// loadConfig with <VAR>_FILE > reads the service own variables from files too
#[test]
fn loadconfig_with_var_file_reads_the_service_own_variables_from_files_too() {
    let folder = SecretFolder::new("own-variable");
    let source = valid_with(&[("JWT_ACTIVE_KID_FILE", &folder.write("kid", "kid-1"))]);

    let kid = own_value(&source, "JWT_ACTIVE_KID").expect("the file can be read");

    assert_eq!(kid, "kid-1");
}

// loadConfig with <VAR>_FILE > reports only the variable name when the file cannot be read
#[test]
fn loadconfig_with_var_file_reports_only_the_variable_name_when_the_file_cannot_be_read() {
    let folder = SecretFolder::new("unreadable");
    let mut source = valid_without("DB_PASSWORD");
    source.insert("DB_PASSWORD_FILE".to_string(), folder.path_of("missing"));

    let message = error_text(&source);

    assert_eq!(
        message,
        "Invalid environment configuration: DB_PASSWORD_FILE (unreadable)"
    );
    assert!(!message.contains(&text_of(&folder.path)), "{message}");
}

// loadConfig with <VAR>_FILE > rejects a variable set both directly and by file
#[test]
fn loadconfig_with_var_file_rejects_a_variable_set_both_directly_and_by_file() {
    let folder = SecretFolder::new("set-twice");
    let source = valid_with(&[("DB_PASSWORD_FILE", &folder.write("db", "x"))]);

    assert_eq!(
        error_text(&source),
        "Invalid environment configuration: DB_PASSWORD (set twice)"
    );
}

// T037 TRUST_PROXY > defaults to one hop
#[test]
fn t037_trust_proxy_defaults_to_one_hop() {
    assert_eq!(loaded(&valid()).trust_proxy, TrustProxy::Hops(1));
}

// T037 TRUST_PROXY > reads a hop count
#[test]
fn t037_trust_proxy_reads_a_hop_count() {
    let source = valid_with(&[("TRUST_PROXY", "2")]);

    assert_eq!(loaded(&source).trust_proxy, TrustProxy::Hops(2));
}

// T037 TRUST_PROXY > reads a list of addresses and CIDR ranges
#[test]
fn t037_trust_proxy_reads_a_list_of_addresses_and_cidr_ranges() {
    let source = valid_with(&[("TRUST_PROXY", "10.0.0.0/8, 172.18.0.5,::1")]);

    let expected = ["10.0.0.0/8", "172.18.0.5", "::1"].map(String::from);
    assert_eq!(
        loaded(&source).trust_proxy,
        TrustProxy::Addresses(expected.to_vec())
    );
}

// T037 TRUST_PROXY > rejects %j
#[test]
fn t037_trust_proxy_rejects() {
    let rows = [
        "",
        "caddy",
        "10.0.0.0/33",
        "10.0.0.1/x",
        "::1/129",
        "10.0.0.0/8/1",
    ];
    for value in rows {
        let message = error_text(&valid_with(&[("TRUST_PROXY", value)]));

        assert_eq!(
            refused_names(&message),
            ["TRUST_PROXY"],
            "row {value:?}: {message}"
        );
    }
}

// NODE_ENV and LOG_LEVEL take their own words and refuse all others
#[test]
fn node_env_and_log_level_take_only_their_words() {
    for word in ["development", "test", "production"] {
        let config = loaded(&valid_with(&[("NODE_ENV", word)]));
        assert_eq!(config.node_env, word);
    }
    for word in ["fatal", "error", "warn", "info", "debug", "trace", "silent"] {
        let config = loaded(&valid_with(&[("LOG_LEVEL", word)]));
        assert_eq!(config.log_level, word);
    }

    let refused = [
        ("NODE_ENV", "staging"),
        ("NODE_ENV", "Production"),
        ("NODE_ENV", ""),
        ("LOG_LEVEL", "verbose"),
        ("LOG_LEVEL", "INFO"),
        ("LOG_LEVEL", ""),
    ];
    for (name, word) in refused {
        assert_refused(name, word);
    }
}

// DB_CONNECTION_LIMIT is 1 to 100
#[test]
fn db_connection_limit_is_1_to_100() {
    for (text, limit) in [("1", 1), ("100", 100)] {
        let config = loaded(&valid_with(&[("DB_CONNECTION_LIMIT", text)]));
        assert_eq!(config.db_connection_limit, limit);
    }
    for text in ["0", "101"] {
        assert_refused("DB_CONNECTION_LIMIT", text);
    }
}

// PORT and DB_PORT are 1 to 65535
#[test]
fn port_and_db_port_are_1_to_65535() {
    for (text, port) in [("1", 1), ("65535", 65535)] {
        let config = loaded(&valid_with(&[("PORT", text), ("DB_PORT", text)]));
        assert_eq!(config.port, port);
        assert_eq!(config.db_port, port);
    }
    for name in ["PORT", "DB_PORT"] {
        for text in ["0", "65536"] {
            assert_refused(name, text);
        }
    }
}

// a secret file loses exactly one line end
#[test]
fn a_secret_file_loses_exactly_one_line_end() {
    let folder = SecretFolder::new("line-end");
    let rows = [
        ("key", "key"),
        ("key\n", "key"),
        ("key\r\n", "key"),
        ("key\n\n", "key\n"),
        ("key\r\n\r\n", "key\r\n"),
    ];
    for (content, expected) in rows {
        let source = valid_with(&[("API_KEY_FILE", &folder.write("key", content))]);

        let key = own_value(&source, "API_KEY").expect("the file can be read");

        assert_eq!(key, expected, "row {content:?}");
    }
}

// load_config_from_env reads the environment
// The test starts itself again in a process of its own, so no other test sees the settings.
#[test]
fn load_config_from_env_reads_the_environment() {
    const IN_CHILD: &str = "KERNEL_CONFIG_TEST_CHILD";
    if std::env::var_os(IN_CHILD).is_some() {
        let config = load_config_from_env().expect("the environment has the settings");
        assert_eq!(config.service_name, "bp-ordering");
        assert_eq!(config.port, 8080);
        return;
    }

    let this_test_program = std::env::current_exe().expect("the program has a path");
    let output = Command::new(this_test_program)
        .args(["--exact", "load_config_from_env_reads_the_environment"])
        .env_clear()
        .envs(valid_with(&[("PORT", "8080"), (IN_CHILD, "1")]))
        .output()
        .expect("the test program can start");

    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{text}");
    assert!(text.contains("1 passed"), "{text}");
}

// db_user and db_name are not swapped
#[test]
fn db_user_and_db_name_are_not_swapped() {
    let config = loaded(&valid_with(&[("DB_NAME", "shop"), ("DB_USER", "writer")]));

    assert_eq!(config.db_name, "shop");
    assert_eq!(config.db_user, "writer");
}

// an empty <NAME>_FILE counts as not set
#[test]
fn an_empty_file_setting_counts_as_not_set() {
    let with_value = valid_with(&[("DB_PASSWORD_FILE", "")]);
    assert_eq!(loaded(&with_value).db_password, "super-secret-password");

    let mut without_value = valid_without("DB_PASSWORD");
    without_value.insert("DB_PASSWORD_FILE".to_string(), String::new());
    assert_eq!(
        error_text(&without_value),
        "Invalid environment configuration: DB_PASSWORD (missing)"
    );
}

// own_value names an unreadable file
#[test]
fn own_value_names_an_unreadable_file() {
    let folder = SecretFolder::new("own-unreadable");
    let source = valid_with(&[("API_KEY_FILE", &folder.path_of("missing"))]);

    let error = own_value(&source, "API_KEY").expect_err("there is no file");

    assert_eq!(
        error.to_string(),
        "Invalid environment configuration: API_KEY_FILE (unreadable)"
    );
}

// TRUST_PROXY accepts a range of one address: /32 for IPv4, /128 for IPv6
#[test]
fn trust_proxy_accepts_a_range_of_one_address() {
    for range in ["10.0.0.1/32", "::1/128"] {
        let config = loaded(&valid_with(&[("TRUST_PROXY", range)]));

        assert_eq!(
            config.trust_proxy,
            TrustProxy::Addresses(vec![range.to_string()])
        );
    }
}

/// A source with every setting that has no default.
fn valid() -> HashMap<String, String> {
    [
        ("SERVICE_NAME", "bp-ordering"),
        ("DB_HOST", "db"),
        ("DB_NAME", "ordering"),
        ("DB_USER", "ordering"),
        ("DB_PASSWORD", "super-secret-password"),
    ]
    .map(|(name, value)| (name.to_string(), value.to_string()))
    .into()
}

fn valid_with(settings: &[(&str, &str)]) -> HashMap<String, String> {
    let mut source = valid();
    for (name, value) in settings {
        source.insert(name.to_string(), value.to_string());
    }
    source
}

fn valid_without(name: &str) -> HashMap<String, String> {
    let mut source = valid();
    source.remove(name);
    source
}

fn loaded(source: &HashMap<String, String>) -> BaseConfig {
    load_config(source).expect("the settings are valid")
}

fn error_text(source: &HashMap<String, String>) -> String {
    let error = load_config(source).err();
    error.expect("the settings are refused").to_string()
}

/// Checks that this value, and nothing else in the source, is refused.
fn assert_refused(name: &str, value: &str) {
    let message = error_text(&valid_with(&[(name, value)]));
    assert_eq!(
        refused_names(&message),
        [name],
        "{name}={value:?}: {message}"
    );
}

/// The names in "Invalid environment configuration: NAME (kind), NAME (kind)".
/// A text of another form gives an empty list.
fn refused_names(message: &str) -> Vec<&str> {
    let Some(problems) = message.strip_prefix(ERROR_START) else {
        return Vec::new();
    };
    problems
        .split(", ")
        .filter_map(|problem| problem.strip_suffix(')')?.split_once(" ("))
        .map(|(name, _kind)| name)
        .collect()
}

fn text_of(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// A folder for the secret files of one test. It is deleted when the test ends.
struct SecretFolder {
    path: PathBuf,
}

impl SecretFolder {
    fn new(test: &str) -> Self {
        let name = format!("kernel-config-{}-{test}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).expect("the folder can be created");
        Self { path }
    }

    fn path_of(&self, name: &str) -> String {
        text_of(&self.path.join(name))
    }

    /// Writes a file and returns its path.
    fn write(&self, name: &str, content: &str) -> String {
        let path = self.path_of(name);
        fs::write(&path, content).expect("the file can be written");
        path
    }
}

impl Drop for SecretFolder {
    fn drop(&mut self) {
        // A folder that stays behind must not hide why the test failed.
        let _ = fs::remove_dir_all(&self.path);
    }
}
