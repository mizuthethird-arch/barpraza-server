use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use sqlx::mysql::{MySqlConnection, MySqlExecutor};
use sqlx::{AssertSqlSafe, Connection, raw_sql};

use crate::db::DbPool;
use crate::error::AppError;

/// The length of the column `name` in the ledger, in characters.
const LONGEST_NAME: usize = 190;

const MYSQL_NO_SUCH_TABLE: u16 = 1146;

/// Codes whose text quotes the file and not the rows of a table: a name that is there or is not, and
/// a syntax error. 1064 shows the file from the fault on, so a migration file holds no password.
/// The text of any other code can hold values of a row.
const CODES_WITH_TEXT: [u16; 8] = [1050, 1051, 1054, 1060, 1061, 1064, 1091, 1146];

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
    /// `cause` has the code of MySQL, and its text only when that quotes the file and not a row.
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
        match self {
            Self::Changed(file) => write!(
                formatter,
                "applied migration {file} has changed since it ran; \
                 restore the file or add a new migration"
            ),
            Self::MissingDown(file) => {
                write!(formatter, "migration {file} has no down script in down/")
            }
            Self::Busy => write!(
                formatter,
                "another migration is running on this database; try again when it is done"
            ),
            Self::Read { path, source } => {
                write!(formatter, "cannot read {}: {source}", path.display())
            }
            // MySQL cannot take back a CREATE TABLE.
            Self::Statement {
                file,
                number,
                cause,
            } => write!(
                formatter,
                "statement {number} of {file} failed: {cause}; the statements before it are done \
                 and stay: finish the file or take them back by hand"
            ),
            Self::Database(error) => write!(formatter, "the database failed: {}", cause_of(error)),
        }
    }
}

impl Error for MigrateError {}

impl From<sqlx::Error> for MigrateError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error.into())
    }
}

/// A file that was read and checked, and waits for its turn.
struct NewFile {
    name: String,
    text: String,
    checksum: String,
}

/// Applies each new `*.sql` file of the folder in name order. Gives the names of these files.
pub async fn run_migrations(pool: &DbPool, folder: &Path) -> Result<Vec<String>, MigrateError> {
    let mut connection = connect_with_lock(pool).await?;
    let result = apply_new_files(&mut connection, folder).await;
    close(connection).await;
    result
}

/// Takes back the newest `steps` migrations, the newest first. Gives their names.
/// Without a ledger nothing is applied.
pub async fn migrate_down(
    pool: &DbPool,
    steps: usize,
    folder: &Path,
) -> Result<Vec<String>, MigrateError> {
    let mut connection = connect_with_lock(pool).await?;
    let result = revert_newest(&mut connection, steps, folder).await;
    close(connection).await;
    result
}

/// Each migration file of the folder with its state. It only reads the database.
pub async fn migrate_status(
    pool: &DbPool,
    folder: &Path,
) -> Result<Vec<MigrationStatus>, MigrateError> {
    let ledger = read_ledger(pool).await?;
    let mut statuses = Vec::new();
    for name in sql_files(folder)? {
        let state = match ledger.get(&name) {
            None => MigrationState::Pending,
            Some(recorded) if *recorded == checksum_of(&read(&folder.join(&name))?) => {
                MigrationState::Applied
            }
            Some(_) => MigrationState::Changed,
        };
        statuses.push(MigrationStatus { name, state });
    }
    Ok(statuses)
}

/// A connection of its own that holds the lock of this database. Two servers that start at the
/// same time do not apply a file twice.
///
/// The lock ends with the connection, also after a panic or a dropped run. But MySQL first ends
/// the running statement: until then a dropped run keeps the lock.
async fn connect_with_lock(pool: &DbPool) -> Result<MySqlConnection, MigrateError> {
    let mut connection = pool.acquire().await?.detach();
    // A lock belongs to the whole MySQL, so its name has the database in it. It has room for 64
    // characters: the hash always fits.
    let answer: Option<i64> =
        sqlx::query_scalar("SELECT GET_LOCK(SHA2(CONCAT('migrate ', DATABASE()), 256), 10)")
            .fetch_one(&mut connection)
            .await?;
    // 0 is a wait that was too long, NULL an error.
    if answer == Some(1) {
        Ok(connection)
    } else {
        Err(MigrateError::Busy)
    }
}

/// The work is over and its result stands. Without a good end the connection closes all the same.
async fn close(connection: MySqlConnection) {
    let _ = connection.close().await;
}

async fn apply_new_files(
    connection: &mut MySqlConnection,
    folder: &Path,
) -> Result<Vec<String>, MigrateError> {
    create_ledger(connection).await?;
    let ledger = read_ledger(&mut *connection).await?;
    // All files are read and checked before the first statement runs.
    let files = new_files(folder, &ledger)?;

    let mut applied = Vec::new();
    for file in files {
        run_file(connection, &file.name, &file.text).await?;
        sqlx::query("INSERT INTO schema_migrations (name, checksum) VALUES (?, ?)")
            .bind(&file.name)
            .bind(&file.checksum)
            .execute(&mut *connection)
            .await?;
        applied.push(file.name);
    }
    Ok(applied)
}

async fn revert_newest(
    connection: &mut MySqlConnection,
    steps: usize,
    folder: &Path,
) -> Result<Vec<String>, MigrateError> {
    let ledger = read_ledger(&mut *connection).await?;
    let names: Vec<String> = ledger.into_keys().rev().take(steps).collect();
    // All down scripts are read before the first statement runs.
    let scripts = names
        .iter()
        .map(|name| read_down_script(folder, name))
        .collect::<Result<Vec<_>, _>>()?;

    for (name, script) in names.iter().zip(&scripts) {
        run_file(connection, &down_name(name), script).await?;
        sqlx::query("DELETE FROM schema_migrations WHERE name = ?")
            .bind(name)
            .execute(&mut *connection)
            .await?;
    }
    Ok(names)
}

async fn create_ledger(connection: &mut MySqlConnection) -> Result<(), MigrateError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
           name       VARCHAR(190) NOT NULL,
           applied_at DATETIME(3)  NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
           checksum   CHAR(64)     NOT NULL,
           PRIMARY KEY (name)
         ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    )
    .execute(connection)
    .await?;
    Ok(())
}

/// The applied files in name order, each with the checksum of the file that ran.
/// Without a ledger there are none.
async fn read_ledger(
    database: impl MySqlExecutor<'_>,
) -> Result<BTreeMap<String, String>, MigrateError> {
    let rows: Result<Vec<(String, String)>, AppError> =
        sqlx::query_as("SELECT name, checksum FROM schema_migrations")
            .fetch_all(database)
            .await
            .map_err(AppError::from);
    match rows {
        Ok(rows) => Ok(rows.into_iter().collect()),
        Err(error) if error.mysql_code() == Some(MYSQL_NO_SUCH_TABLE) => Ok(BTreeMap::new()),
        Err(error) => Err(MigrateError::Database(error)),
    }
}

/// The files that the ledger does not know, in name order.
/// Refuses when an applied file is not the one that ran.
fn new_files(
    folder: &Path,
    ledger: &BTreeMap<String, String>,
) -> Result<Vec<NewFile>, MigrateError> {
    let mut files = Vec::new();
    for name in sql_files(folder)? {
        let path = folder.join(&name);
        let bytes = read(&path)?;
        let checksum = checksum_of(&bytes);
        match ledger.get(&name) {
            None => {
                check_length(&name, &path)?;
                let text = utf8(bytes, &path)?;
                files.push(NewFile {
                    name,
                    text,
                    checksum,
                });
            }
            Some(recorded) if *recorded != checksum => return Err(MigrateError::Changed(name)),
            Some(_) => {}
        }
    }
    Ok(files)
}

fn check_length(name: &str, path: &Path) -> Result<(), MigrateError> {
    if name.chars().count() > LONGEST_NAME {
        let text = format!("the name has more than {LONGEST_NAME} characters");
        let source = io::Error::new(io::ErrorKind::InvalidInput, text);
        return Err(read_error(path, source));
    }
    Ok(())
}

fn read_down_script(folder: &Path, name: &str) -> Result<String, MigrateError> {
    let path = folder.join("down").join(down_name(name));
    match read(&path) {
        Ok(bytes) => utf8(bytes, &path),
        Err(MigrateError::Read { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
            Err(MigrateError::MissingDown(name.to_string()))
        }
        Err(error) => Err(error),
    }
}

/// The down script of a migration: `0001_a.down.sql` for `0001_a.sql`.
pub(crate) fn down_name(name: &str) -> String {
    let stem = name.strip_suffix(".sql").unwrap_or(name);
    format!("{stem}.down.sql")
}

/// The names of the `*.sql` files of a folder in their order.
pub(crate) fn sql_files(folder: &Path) -> Result<Vec<String>, MigrateError> {
    let mut names = Vec::new();
    for entry in fs::read_dir(folder).map_err(|source| read_error(folder, source))? {
        let entry = entry.map_err(|source| read_error(folder, source))?;
        // A name that is not UTF-8 is changed here. Its file is then not found: an error, no gap.
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".sql") {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

fn read(path: &Path) -> Result<Vec<u8>, MigrateError> {
    fs::read(path).map_err(|source| read_error(path, source))
}

fn utf8(bytes: Vec<u8>, path: &Path) -> Result<String, MigrateError> {
    String::from_utf8(bytes).map_err(|_| {
        read_error(
            path,
            io::Error::new(io::ErrorKind::InvalidData, "not UTF-8"),
        )
    })
}

fn read_error(path: &Path, source: io::Error) -> MigrateError {
    MigrateError::Read {
        path: path.to_path_buf(),
        source,
    }
}

fn checksum_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Runs the statements of a file in their order. The first error ends it.
async fn run_file(
    connection: &mut MySqlConnection,
    file: &str,
    text: &str,
) -> Result<(), MigrateError> {
    for (number, statement) in (1..).zip(statements_of(text)) {
        // The text is a file of our own repository. As plain text, because MySQL cannot prepare
        // every statement, for example CREATE TRIGGER.
        raw_sql(AssertSqlSafe(statement))
            .execute(&mut *connection)
            .await
            .map_err(|error| MigrateError::Statement {
                file: file.to_string(),
                number,
                cause: statement_cause(error),
            })?;
    }
    Ok(())
}

/// Cuts a file at each `;`. Lines that begin with `--` fall out first.
///
/// Not supported: a `;` inside a text, in a comment behind a statement or in the body of a trigger,
/// and a line of a text that begins with `--`. Also a file that begins with a byte order mark.
/// Also a file with `START TRANSACTION` and no COMMIT: when it is the last one, the run names it as
/// applied, but its rows and its line in the ledger are lost, and the next run applies it again.
fn statements_of(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text
        .split('\n')
        .filter(|line| !line.trim_start().starts_with("--"))
        .collect();
    lines
        .join("\n")
        .split(';')
        .map(str::trim)
        .filter(|statement| !statement.is_empty())
        .map(str::to_string)
        .collect()
}

/// The code of MySQL, with its text when that cannot hold values of a row.
fn statement_cause(error: sqlx::Error) -> String {
    let text = error
        .as_database_error()
        .map(|error| error.message().to_string());
    let error = AppError::from(error);
    let cause = cause_of(&error);
    match (error.mysql_code(), text) {
        (Some(code), Some(text)) if CODES_WITH_TEXT.contains(&code) => format!("{cause}: {text}"),
        _ => cause,
    }
}

/// What the log would read, for example `mysql 1045`.
fn cause_of(error: &AppError) -> String {
    match error.cause() {
        Some(cause) => cause.to_string(),
        None => error.message.clone(),
    }
}
