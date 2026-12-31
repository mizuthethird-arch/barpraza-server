//! Makes the secret files, the users of MySQL and the settings file of a new machine.

use std::path::Path;

/// All modules of the server.
pub const MODULES: &[&str] = &[];

/// The modules with a database, and bus.
pub const SCHEMAS: &[&str] = &[];

/// Writes secrets/, docker/mysql/01-databases.sql and env/dev.env below `root`.
pub fn generate_secrets(_root: &Path) -> Result<(), String> {
    Err("the generator is not built yet".to_string())
}
