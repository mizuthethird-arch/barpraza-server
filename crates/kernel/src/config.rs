use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::fs;
use std::net::IpAddr;

const NODE_ENVS: [&str; 3] = ["development", "test", "production"];
const LOG_LEVELS: [&str; 7] = ["fatal", "error", "warn", "info", "debug", "trace", "silent"];
const PAUSED_QUEUES: &str = "BUS_PAUSED_QUEUES";

/// The settings that every module shares.
/// It has no Debug: a printed struct would show the database password.
pub struct BaseConfig {
    pub service_name: String,
    pub node_env: String,
    pub port: u16,
    pub log_level: String,
    pub db_host: String,
    pub db_port: u16,
    pub db_name: String,
    pub db_user: String,
    pub db_password: String,
    pub db_connection_limit: u32,
    pub trust_proxy: TrustProxy,
    /// The queues whose worker takes nothing, for tests and repairs.
    pub bus_paused_queues: Vec<String>,
}

/// Who may set X-Forwarded-For: a number of hops, or a list of addresses and CIDR ranges.
#[derive(Debug, PartialEq)]
pub enum TrustProxy {
    Hops(u32),
    Addresses(Vec<String>),
}

/// Names the settings that are wrong, never their values.
#[derive(Debug)]
pub struct ConfigError {
    /// One `NAME (kind)` text for each wrong setting.
    problems: Vec<String>,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let problems = self.problems.join(", ");
        write!(formatter, "Invalid environment configuration: {problems}")
    }
}

impl Error for ConfigError {}

impl ConfigError {
    fn one(problem: String) -> Self {
        Self {
            problems: vec![problem],
        }
    }
}

/// Reads the shared settings from `source`.
pub fn load_config(source: &HashMap<String, String>) -> Result<BaseConfig, ConfigError> {
    let mut settings = Settings {
        source,
        problems: Vec::new(),
    };

    // A wrong setting gets a placeholder here. The config is then thrown away.
    let config = BaseConfig {
        service_name: settings.required("SERVICE_NAME"),
        node_env: settings.or_default("NODE_ENV", "development".to_string(), |text| {
            one_of(text, &NODE_ENVS)
        }),
        port: settings.or_default("PORT", 3000, port),
        log_level: settings.or_default("LOG_LEVEL", "info".to_string(), |text| {
            one_of(text, &LOG_LEVELS)
        }),
        db_host: settings.required("DB_HOST"),
        db_port: settings.or_default("DB_PORT", 3306, port),
        db_name: settings.required("DB_NAME"),
        db_user: settings.required("DB_USER"),
        db_password: settings.required("DB_PASSWORD"),
        db_connection_limit: settings.or_default("DB_CONNECTION_LIMIT", 10, connection_limit),
        trust_proxy: settings.or_default("TRUST_PROXY", TrustProxy::Hops(1), trust_proxy),
        bus_paused_queues: settings
            .or_default(PAUSED_QUEUES, Vec::new(), |text| Some(queue_names(text))),
    };
    if config.node_env == "production" && !config.bus_paused_queues.is_empty() {
        let found = problem(PAUSED_QUEUES, "not in production");
        settings.problems.push(found);
    }

    if settings.problems.is_empty() {
        Ok(config)
    } else {
        Err(ConfigError {
            problems: settings.problems,
        })
    }
}

/// Reads the shared settings from the environment of the process.
pub fn load_config_from_env() -> Result<BaseConfig, ConfigError> {
    // A name or a value that is not UTF-8 is left out, so it counts as not set.
    let source = std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .collect();
    load_config(&source)
}

/// Reads one setting that only this service has, from `<NAME>` or `<NAME>_FILE`.
pub fn own_value(source: &HashMap<String, String>, name: &str) -> Result<String, ConfigError> {
    match read(source, name) {
        Ok(Some(value)) => Ok(value),
        Ok(None) => Err(ConfigError::one(problem(name, "missing"))),
        Err(found) => Err(ConfigError::one(found)),
    }
}

/// Reads one setting of a module: `<MODULE>_<NAME>` first, then `<NAME>`, each also as `_FILE`.
/// The database password comes only from `<MODULE>_DB_PASSWORD_FILE`.
pub fn module_value(
    source: &HashMap<String, String>,
    module: &str,
    name: &str,
) -> Result<String, ConfigError> {
    let module_name = format!("{}_{name}", module.to_ascii_uppercase());
    if name == "DB_PASSWORD" {
        return module_password(source, &module_name).map_err(ConfigError::one);
    }
    match read(source, &module_name) {
        Ok(Some(value)) => Ok(value),
        Ok(None) => own_value(source, name),
        Err(found) => Err(ConfigError::one(found)),
    }
}

/// The password of a module, only from its own secret file.
fn module_password(source: &HashMap<String, String>, name: &str) -> Result<String, String> {
    let path = file_path(source, name).ok_or_else(|| problem(name, "missing"))?;
    let password = read_secret_file(name, path)?;
    if password.is_empty() {
        return Err(problem(name, "empty"));
    }
    Ok(password)
}

/// The source of the settings and the problems found so far.
struct Settings<'a> {
    source: &'a HashMap<String, String>,
    problems: Vec<String>,
}

impl Settings<'_> {
    /// A setting that must be there and must not be empty.
    fn required(&mut self, name: &str) -> String {
        match read(self.source, name) {
            Ok(Some(value)) if !value.is_empty() => return value,
            Ok(Some(_)) => self.problems.push(problem(name, "empty")),
            Ok(None) => self.problems.push(problem(name, "missing")),
            Err(found) => self.problems.push(found),
        }
        String::new()
    }

    /// A setting with a default. `parse` gives `None` for a text that is not allowed.
    fn or_default<T>(&mut self, name: &str, default: T, parse: impl Fn(&str) -> Option<T>) -> T {
        match read(self.source, name) {
            Ok(Some(text)) => match parse(&text) {
                Some(value) => return value,
                None => self.problems.push(problem(name, "invalid")),
            },
            Ok(None) => {}
            Err(found) => self.problems.push(found),
        }
        default
    }
}

fn problem(name: &str, kind: &str) -> String {
    format!("{name} ({kind})")
}

/// The value of `<NAME>` or the content of the file `<NAME>_FILE`. The error is a problem text.
fn read(source: &HashMap<String, String>, name: &str) -> Result<Option<String>, String> {
    match (source.get(name), file_path(source, name)) {
        (Some(_), Some(_)) => Err(problem(name, "set twice")),
        (Some(value), None) => Ok(Some(value.clone())),
        (None, Some(path)) => read_secret_file(name, path).map(Some),
        (None, None) => Ok(None),
    }
}

/// The path in `<NAME>_FILE`. An empty path counts as not set.
fn file_path<'a>(source: &'a HashMap<String, String>, name: &str) -> Option<&'a String> {
    source
        .get(&format!("{name}_FILE"))
        .filter(|path| !path.is_empty())
}

/// The content of a secret file without one trailing newline.
fn read_secret_file(name: &str, path: &str) -> Result<String, String> {
    let content =
        fs::read_to_string(path).map_err(|_| problem(&format!("{name}_FILE"), "unreadable"))?;
    let text = content
        .strip_suffix("\r\n")
        .or_else(|| content.strip_suffix('\n'))
        .unwrap_or(&content);
    Ok(text.to_string())
}

fn one_of(text: &str, allowed: &[&str]) -> Option<String> {
    allowed.contains(&text).then(|| text.to_string())
}

fn port(text: &str) -> Option<u16> {
    text.parse().ok().filter(|port| *port > 0)
}

fn connection_limit(text: &str) -> Option<u32> {
    text.parse().ok().filter(|limit| (1..=100).contains(limit))
}

/// Names with a comma between them. An empty text has none.
fn queue_names(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(String::from)
        .collect()
}

/// A hop count, or a comma-separated list of addresses and CIDR ranges.
fn trust_proxy(text: &str) -> Option<TrustProxy> {
    let text = text.trim();
    if is_digits(text) {
        return text.parse().ok().map(TrustProxy::Hops);
    }
    let entries: Vec<&str> = text.split(',').map(str::trim).collect();
    if !entries.iter().all(|entry| is_address_or_range(entry)) {
        return None;
    }
    let addresses = entries.into_iter().map(String::from).collect();
    Some(TrustProxy::Addresses(addresses))
}

fn is_address_or_range(entry: &str) -> bool {
    let (address, bits) = match entry.split_once('/') {
        Some((address, bits)) => (address, Some(bits)),
        None => (entry, None),
    };
    let Ok(address) = address.parse::<IpAddr>() else {
        return false;
    };
    let max_bits = if address.is_ipv4() { 32 } else { 128 };
    match bits {
        Some(bits) => is_digits(bits) && bits.parse::<u32>().is_ok_and(|bits| bits <= max_bits),
        None => true,
    }
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|letter| letter.is_ascii_digit())
}
