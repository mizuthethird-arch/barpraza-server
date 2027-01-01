use std::error::Error;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use crate::db::DbPool;
use crate::error::{AppError, ErrorCode};

/// A migration file and what the ledger says about it.
#[derive(Debug, PartialEq, Eq)]
pub struct MigrationStatus {
    pub name: String,
    pub state: MigrationState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MigrationState {
    Applied,
    Pending,
    Changed,
}

#[derive(Debug)]
pub enum MigrateError {
    /// This applied file is not the one that ran.
    Changed(String),
    /// This migration has no down script.
    MissingDown(String),
    /// Another runner holds the lock of this database.
    Busy,
    /// A file or the folder cannot be read, or a file is not UTF-8,
    /// or its name has more than 190 characters.
    Read { path: PathBuf, source: io::Error },
    /// A statement of a file failed. The first one has the number 1.
    /// `cause` has the code of MySQL, and its text only for codes that speak about the statement.
    Statement {
        file: String,
        number: usize,
        cause: String,
    },
    /// The database failed outside of a file.
    Database(AppError),
}

impl fmt::Display for MigrateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "not built yet")
    }
}

impl Error for MigrateError {}

/// Applies each new `*.sql` file of the folder in name order. Gives the names of these files.
pub async fn run_migrations(_pool: &DbPool, _folder: &Path) -> Result<Vec<String>, MigrateError> {
    Err(not_built())
}

/// Takes back the newest `steps` migrations, the newest first. Gives their names.
/// Without a ledger nothing is applied.
pub async fn migrate_down(
    _pool: &DbPool,
    _steps: usize,
    _folder: &Path,
) -> Result<Vec<String>, MigrateError> {
    Err(not_built())
}

/// Each migration file of the folder with its state. It only reads the database.
pub async fn migrate_status(
    _pool: &DbPool,
    _folder: &Path,
) -> Result<Vec<MigrationStatus>, MigrateError> {
    Err(not_built())
}

fn not_built() -> MigrateError {
    MigrateError::Database(AppError::new(ErrorCode::BadRequest, "not built yet"))
}
