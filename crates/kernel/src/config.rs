use std::collections::HashMap;
use std::error::Error;
use std::fmt;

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
}

/// Who may set X-Forwarded-For: a number of hops, or a list of addresses and CIDR ranges.
#[derive(Debug, PartialEq)]
pub enum TrustProxy {
    Hops(u32),
    Addresses(Vec<String>),
}

/// Names the settings that are wrong, never their values.
#[derive(Debug)]
pub struct ConfigError;

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "not built yet")
    }
}

impl Error for ConfigError {}

/// Reads the shared settings from `source`.
pub fn load_config(_source: &HashMap<String, String>) -> Result<BaseConfig, ConfigError> {
    Err(ConfigError)
}

/// Reads the shared settings from the environment of the process.
pub fn load_config_from_env() -> Result<BaseConfig, ConfigError> {
    Err(ConfigError)
}

/// Reads one setting that only this service has, from `<NAME>` or `<NAME>_FILE`.
pub fn own_value(_source: &HashMap<String, String>, _name: &str) -> Result<String, ConfigError> {
    Err(ConfigError)
}

/// Reads one setting of a module: `<MODULE>_<NAME>` first, then `<NAME>`, each also as `_FILE`.
/// The database password comes only from `<MODULE>_DB_PASSWORD_FILE`.
pub fn module_value(
    _source: &HashMap<String, String>,
    _module: &str,
    _name: &str,
) -> Result<String, ConfigError> {
    Err(ConfigError)
}
