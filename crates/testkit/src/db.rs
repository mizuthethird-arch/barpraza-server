//! Test databases on the MySQL that BP_TEST_MYSQL_URL names.

use std::panic::Location;
use std::path::Path;

use kernel::db::DbPool;

/// A database with the tables and the rows of its migrations. Until this is dropped, no other test
/// of the same file gets one from `file_database`.
pub struct TestDb {
    pub name: String,
    pub pool: DbPool,
}

impl TestDb {
    /// Removes the database, also the one that keeps the rows of its migrations.
    pub async fn drop(self) {
        panic!("drop is not built");
    }
}

/// A pool on the server of the tests, without a database of its own.
pub async fn start_mysql() -> DbPool {
    panic!("start_mysql is not built");
}

/// The database of the test file that calls this, empty again except for the rows of the migrations.
#[track_caller]
pub fn file_database(_folder: &Path) -> impl Future<Output = TestDb> + Send + 'static {
    let file = Location::caller().file();
    async move { panic!("file_database is not built, {file}") }
}

/// A new database for one test, for example for one that changes the schema.
/// `test` is the name of the test.
#[track_caller]
pub fn create_database(
    _folder: &Path,
    _test: &str,
) -> impl Future<Output = TestDb> + Send + 'static {
    let file = Location::caller().file();
    async move { panic!("create_database is not built, {file}") }
}

/// The schema `bus` for the test file that calls this. A test that needs both takes its
/// `file_database` first, always in this order.
#[track_caller]
pub fn start_bus() -> impl Future<Output = TestDb> + Send + 'static {
    let file = Location::caller().file();
    async move { panic!("start_bus is not built, {file}") }
}

/// Runs the migrations of a module up, down and up. The error says what is wrong with them.
pub async fn migration_round_trip(_module: &str) -> Result<(), String> {
    Err("migration_round_trip is not built".to_string())
}

/// The same for any folder with migration files.
pub async fn folder_round_trip(_folder: &Path) -> Result<(), String> {
    Err("folder_round_trip is not built".to_string())
}

/// The name of a test database. `file` is the path of the test file in the worktree, `test` the name
/// of the test when it has a database of its own.
pub fn database_name(_worktree: &str, _file: &str, _test: Option<&str>) -> String {
    String::new()
}

/// Refuses the server of the bar: it has a schema `ordering`. Tests would delete its rows.
pub fn refuse_server_of_the_bar(_schemas: &[String]) -> Result<(), String> {
    Err("refuse_server_of_the_bar is not built".to_string())
}
