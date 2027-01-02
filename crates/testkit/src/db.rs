//! Test databases on the MySQL that BP_TEST_MYSQL_URL names.
//!
//! The name of a database comes from the test file, so a second run of the same tests meets the same
//! names and leaves no further database behind. The first use in a run makes the database again, and
//! so does the first one after `TestDb::drop`.
//!
//! Not supported: two processes that run the same test file at once, and a migration that sets the
//! first number of an AUTO_INCREMENT.
//!
//! Also not supported: a migration that writes rows into a table with a trigger on INSERT, because
//! the trigger fires again when the rows come back, and then its own rows are there twice or
//! `file_database` panics with a duplicate key.

use std::collections::{BTreeMap, HashMap};
use std::panic::Location;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kernel::config::{BaseConfig, load_config};
use kernel::db::{DbPool, create_bus_pool, create_pool};
use kernel::error::AppError;
use kernel::migrate::{migrate_down, run_migrations};
use kernel::workers::lock;
use sha2::{Digest, Sha256};
use sqlx::mysql::{MySqlConnectOptions, MySqlConnection};
use sqlx::{AssertSqlSafe, Row, raw_sql};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};
use tokio::time::timeout;

const WORKTREE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const BUS_MIGRATIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../kernel/migrations_bus");

/// How long a test waits for the test before it in the same file.
const WAIT_FOR_DATABASE: Duration = Duration::from_secs(120);

const MYSQL_LOCK_WAIT_TIMEOUT: u16 = 1205;

/// The keys that the hourly clean-up of the relay needs.
const CLEAN_UP_KEYS: [(&str, &str); 2] =
    [("inbox", "received_at"), ("idempotency_keys", "expires_at")];

/// A database with the tables and the rows of its migrations. Until this is dropped, nobody else in
/// this process gets the database of this name.
pub struct TestDb {
    pub name: String,
    pub pool: DbPool,
    /// True when this run has made the database of a file and has kept its rows.
    is_made: OwnedMutexGuard<bool>,
}

impl TestDb {
    /// Waits until the database is free. It may not exist yet.
    async fn open(name: String, open_pool: fn(&BaseConfig) -> DbPool) -> Self {
        Self {
            is_made: wait_for_database(&name).await,
            pool: open_pool(&config_of(&name)),
            name,
        }
    }

    /// Makes the database again, without a table.
    async fn make(&mut self) {
        let name = &self.name;
        let mut server = connect().await;
        remove(&mut server, name).await;
        run(&mut server, &format!("CREATE DATABASE {name}")).await;
    }

    /// Removes the database, also the one that keeps the rows of its migrations.
    pub async fn drop(mut self) {
        remove(&mut connect().await, &self.name).await;
        *self.is_made = false;
    }
}

impl Drop for TestDb {
    /// Closes every clone of the pool too: a task that outlives its test gets no connection any more.
    /// One that it holds already goes on.
    fn drop(&mut self) {
        // The pool is closed by the call. The future would only wait for the connections.
        drop(self.pool.close());
    }
}

/// A pool on the server of the tests, without a database of its own.
pub async fn start_mysql() -> DbPool {
    let server = create_pool(&config_of("mysql"));
    let schemas: Vec<String> =
        sqlx::query_scalar("SELECT SCHEMA_NAME FROM information_schema.SCHEMATA")
            .fetch_all(&server)
            .await
            .expect("the MySQL of BP_TEST_MYSQL_URL answers");
    refuse_server_of_the_bar(&schemas).unwrap_or_else(|reason| panic!("{reason}"));
    server
}

/// The database of the test file that calls this, empty again except for the rows of the migrations.
/// A test that changes the schema takes `create_database`.
#[track_caller]
pub fn file_database(folder: &Path) -> impl Future<Output = TestDb> + Send + 'static {
    let name = database_name(WORKTREE, Location::caller().file(), None);
    shared_database(name, folder.to_path_buf(), create_pool)
}

/// A new database for one test, for example for one that changes the schema.
/// `test` is the name of the test.
#[track_caller]
pub fn create_database(folder: &Path, test: &str) -> impl Future<Output = TestDb> + Send + 'static {
    let name = database_name(WORKTREE, Location::caller().file(), Some(test));
    let folder = folder.to_path_buf();
    async move {
        let mut db = TestDb::open(name, create_pool).await;
        db.make().await;
        migrate(&db.pool, &folder).await;
        db
    }
}

/// The schema `bus` for the test file that calls this. A test that needs both takes its
/// `file_database` first, always in this order.
#[track_caller]
pub fn start_bus() -> impl Future<Output = TestDb> + Send + 'static {
    // The name of a test function has no space, so no test takes this one.
    let name = database_name(WORKTREE, Location::caller().file(), Some("schema bus"));
    shared_database(name, PathBuf::from(BUS_MIGRATIONS), create_bus_pool)
}

/// The same database for all tests of a file, one test after the other.
async fn shared_database(
    name: String,
    folder: PathBuf,
    open_pool: fn(&BaseConfig) -> DbPool,
) -> TestDb {
    let mut db = TestDb::open(name, open_pool).await;
    if *db.is_made {
        empty_tables(&db.name).await;
        return db;
    }
    db.make().await;
    migrate(&db.pool, &folder).await;
    keep_rows(&db.name).await;
    *db.is_made = true;
    db
}

/// Runs the migrations of a module up, down and up. The error says what is wrong with them.
#[track_caller]
pub fn migration_round_trip(
    module: &str,
) -> impl Future<Output = Result<(), String>> + Send + 'static {
    round_trip(Path::new(WORKTREE).join(format!("modules/{module}/migrations")))
}

/// The same for any folder with migration files.
#[track_caller]
pub fn folder_round_trip(
    folder: &Path,
) -> impl Future<Output = Result<(), String>> + Send + 'static {
    round_trip(folder.to_path_buf())
}

/// The database belongs to the test file and the folder: two test files can check the same folder
/// at the same time, also in two programs.
#[track_caller]
fn round_trip(folder: PathBuf) -> impl Future<Output = Result<(), String>> + Send + 'static {
    let test = format!("round trip {}", folder.display());
    let name = database_name(WORKTREE, Location::caller().file(), Some(&test));
    async move {
        let mut db = TestDb::open(name, create_pool).await;
        db.make().await;
        let result = up_down_up(&db.pool, &folder).await;
        db.drop().await;
        result
    }
}

async fn up_down_up(pool: &DbPool, folder: &Path) -> Result<(), String> {
    let applied = run_migrations(pool, folder)
        .await
        .map_err(|error| error.to_string())?;
    let first = schema_of(pool).await;

    migrate_down(pool, applied.len(), folder)
        .await
        .map_err(|error| error.to_string())?;
    let left = tables_and_views(pool).await;
    if !left.is_empty() {
        return Err(format!("tables left after down: {}", left.join(", ")));
    }

    run_migrations(pool, folder)
        .await
        .map_err(|error| error.to_string())?;
    if schema_of(pool).await != first {
        return Err("schema differs after up, down and up".to_string());
    }
    check_clean_up_keys(pool).await
}

/// SHOW CREATE TABLE of each table and view.
async fn schema_of(pool: &DbPool) -> Vec<String> {
    let mut schema = Vec::new();
    for table in tables_and_views(pool).await {
        let query = format!("SHOW CREATE TABLE {}", quoted(&table));
        let row = sqlx::query(AssertSqlSafe(query))
            .fetch_one(pool)
            .await
            .expect("the table is described");
        // The first column is the name.
        schema.push(row.get(1));
    }
    schema
}

/// All but the ledger of the migrations.
async fn tables_and_views(pool: &DbPool) -> Vec<String> {
    let mut names: Vec<String> = sqlx::query_scalar("SHOW TABLES")
        .fetch_all(pool)
        .await
        .expect("the tables are listed");
    names.retain(|name| name != "schema_migrations");
    names
}

/// Without its key the clean-up reads the whole table. A module need not have the table.
async fn check_clean_up_keys(pool: &DbPool) -> Result<(), String> {
    let tables = tables_and_views(pool).await;
    let mut missing = Vec::new();
    for (table, column) in CLEAN_UP_KEYS {
        if tables.iter().any(|name| name == table) && !has_key(pool, table, column).await {
            missing.push(format!("{table}({column})"));
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("no key on {}", missing.join(", ")))
    }
}

/// True when a key begins with this column.
async fn has_key(pool: &DbPool, table: &str, column: &str) -> bool {
    let keys: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.STATISTICS
         WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = ? AND COLUMN_NAME = ?
         AND SEQ_IN_INDEX = 1",
    )
    .bind(table)
    .bind(column)
    .fetch_one(pool)
    .await
    .expect("the keys are counted");
    keys > 0
}

/// The name of a test database. `file` is the path of the test file in the worktree, `test` the name
/// of the test when it has a database of its own.
pub fn database_name(worktree: &str, file: &str, test: Option<&str>) -> String {
    let place = [worktree, file, test.unwrap_or_default()].join("\n");
    let digits: String = Sha256::digest(place)
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("test_{digits}")
}

/// Refuses the server of the bar: it has a schema `ordering`. Tests make and remove databases, so
/// they must not run there.
pub fn refuse_server_of_the_bar(schemas: &[String]) -> Result<(), String> {
    if schemas.iter().any(|schema| schema == "ordering") {
        return Err(
            "BP_TEST_MYSQL_URL names a server with a schema `ordering`: \
                    the tests do not run on the server of the bar"
                .to_string(),
        );
    }
    Ok(())
}

/// One lock for each database, for all threads of this process.
async fn wait_for_database(name: &str) -> OwnedMutexGuard<bool> {
    static DATABASES: Mutex<BTreeMap<String, Arc<AsyncMutex<bool>>>> = Mutex::new(BTreeMap::new());

    let database = lock(&DATABASES)
        .entry(name.to_string())
        .or_default()
        .clone();
    timeout(WAIT_FOR_DATABASE, database.lock_owned())
        .await
        .unwrap_or_else(|_| {
            panic!(
                "{name} was not free for 2 minutes: does a test take its database twice, \
                 or the bus before its file_database?"
            )
        })
}

/// The settings of a database on the server of the tests.
fn config_of(name: &str) -> BaseConfig {
    let url = std::env::var("BP_TEST_MYSQL_URL")
        .expect("BP_TEST_MYSQL_URL must name the MySQL of the tests");
    let server = MySqlConnectOptions::from_str(&url)
        .expect("BP_TEST_MYSQL_URL must look like mysql://user:password@host:port");
    // sqlx does not give the password back. One with a `%` code is not supported.
    let password = url
        .rsplit_once('@')
        .and_then(|(user, _)| user.rsplit_once(':'))
        .map(|(_, password)| password)
        .expect("BP_TEST_MYSQL_URL must have a password");
    let settings = [
        ("SERVICE_NAME", "test"),
        ("DB_HOST", server.get_host()),
        ("DB_PORT", &server.get_port().to_string()),
        ("DB_USER", server.get_username()),
        ("DB_PASSWORD", password),
        ("DB_NAME", name),
        ("DB_CONNECTION_LIMIT", "4"),
    ]
    .map(|(name, value)| (name.to_string(), value.to_string()));
    load_config(&HashMap::from(settings)).expect("the settings of the tests are complete")
}

async fn migrate(pool: &DbPool, folder: &Path) {
    run_migrations(pool, folder)
        .await
        .unwrap_or_else(|error| panic!("{}: {error}", folder.display()));
}

/// A connection for the work on whole databases. It belongs to no pool, so no test gets its
/// settings. Without the limit an open transaction would hold TRUNCATE up for a year.
async fn connect() -> MySqlConnection {
    let server = start_mysql().await;
    let connection = server
        .acquire()
        .await
        .expect("the MySQL of the tests answers");
    let mut connection = connection.detach();
    run(
        &mut connection,
        "SET SESSION foreign_key_checks = 0, lock_wait_timeout = 10",
    )
    .await;
    connection
}

async fn remove(server: &mut MySqlConnection, name: &str) {
    run(server, &format!("DROP DATABASE IF EXISTS {name}")).await;
    run(server, &format!("DROP DATABASE IF EXISTS {name}_rows")).await;
}

/// Copies the rows that the migrations wrote to `<name>_rows`.
async fn keep_rows(name: &str) {
    let mut server = connect().await;
    run(&mut server, &format!("CREATE DATABASE {name}_rows")).await;
    for table in tables_of(&mut server, name).await {
        let columns = columns_of(&mut server, name, &table).await;
        let table = quoted(&table);
        let copy =
            format!("CREATE TABLE {name}_rows.{table} AS SELECT {columns} FROM {name}.{table}");
        run(&mut server, &copy).await;
    }
}

/// Gives each table the rows that the migrations left. An empty one is emptied too: its next
/// AUTO_INCREMENT can be another one than at the start.
async fn empty_tables(name: &str) {
    let mut server = connect().await;
    for table in tables_of(&mut server, name).await {
        run(&mut server, &format!("TRUNCATE {name}.{}", quoted(&table))).await;
    }
    let kept = format!("{name}_rows");
    for table in tables_of(&mut server, &kept).await {
        let columns = columns_of(&mut server, &kept, &table).await;
        let table = quoted(&table);
        let copy =
            format!("INSERT INTO {name}.{table} ({columns}) SELECT {columns} FROM {kept}.{table}");
        run(&mut server, &copy).await;
    }
}

/// The tables of a database, without its views.
async fn tables_of(server: &mut MySqlConnection, database: &str) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT TABLE_NAME FROM information_schema.TABLES
         WHERE TABLE_SCHEMA = ? AND TABLE_TYPE = 'BASE TABLE'",
    )
    .bind(database)
    .fetch_all(server)
    .await
    .expect("the tables are listed")
}

/// The columns of a table for a statement, without the generated ones: MySQL fills those itself.
async fn columns_of(server: &mut MySqlConnection, database: &str, table: &str) -> String {
    let columns: Vec<String> = sqlx::query_scalar(
        "SELECT COLUMN_NAME FROM information_schema.COLUMNS
         WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? AND GENERATION_EXPRESSION = ''
         ORDER BY ORDINAL_POSITION",
    )
    .bind(database)
    .bind(table)
    .fetch_all(server)
    .await
    .expect("the columns are listed");
    let columns: Vec<String> = columns.iter().map(|column| quoted(column)).collect();
    columns.join(", ")
}

/// A name of a table or a column, which can be a word of SQL.
fn quoted(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
}

/// Runs a statement whose names come from this file or from MySQL.
async fn run(server: &mut MySqlConnection, statement: &str) {
    let Err(error) = raw_sql(AssertSqlSafe(statement)).execute(server).await else {
        return;
    };
    let text = error.to_string();
    if AppError::from(error).mysql_code() == Some(MYSQL_LOCK_WAIT_TIMEOUT) {
        panic!("an open transaction of an old test holds a table: {statement}");
    }
    panic!("{statement} failed: {text}");
}
