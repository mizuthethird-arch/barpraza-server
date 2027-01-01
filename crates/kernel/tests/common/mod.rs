//! A MySQL database for each test.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use kernel::config::{BaseConfig, load_config};
use sha2::{Digest, Sha256};
use sqlx::mysql::{MySqlConnectOptions, MySqlConnection, MySqlPool, MySqlPoolOptions};
use sqlx::{AssertSqlSafe, Connection, raw_sql};

pub struct TestDb {
    pub name: String,
    server: MySqlConnectOptions,
    password: String,
}

/// A new, empty database. Its name is the same on every run, so the next run drops it.
/// `file` is `file!()`, `test` the name of the test.
pub async fn database(file: &str, test: &str) -> TestDb {
    let url = std::env::var("BP_TEST_MYSQL_URL")
        .expect("BP_TEST_MYSQL_URL must name the MySQL of the tests");
    let server = MySqlConnectOptions::from_str(&url).expect("BP_TEST_MYSQL_URL is an address");
    let password = url
        .split_once('@')
        .and_then(|(user, _)| user.rsplit_once(':'))
        .map(|(_, password)| password.to_string())
        .expect("BP_TEST_MYSQL_URL has a password");

    let place = format!("{}\n{file}\n{test}", env!("CARGO_MANIFEST_DIR"));
    let hash: String = Sha256::digest(place)
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let name = format!("test_{hash}");
    assert!(is_first_use(&name), "two tests use the name {test}");

    let mut connection = MySqlConnection::connect_with(&server)
        .await
        .expect("the MySQL of the tests answers");
    let statements = format!("DROP DATABASE IF EXISTS {name}; CREATE DATABASE {name}");
    raw_sql(AssertSqlSafe(statements))
        .execute(&mut connection)
        .await
        .expect("the database is made");
    connection.close().await.expect("the connection closes");
    TestDb {
        name,
        server,
        password,
    }
}

/// Two tests with one database would disturb each other.
fn is_first_use(name: &str) -> bool {
    static USED: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut used = USED.lock().unwrap_or_else(PoisonError::into_inner);
    let is_first = !used.iter().any(|other| other == name);
    used.push(name.to_string());
    is_first
}

// Each test program uses only a part of these.
#[allow(dead_code)]
impl TestDb {
    /// A pool that does not come from the code under test.
    pub fn pool(&self, limit: u32) -> MySqlPool {
        MySqlPoolOptions::new()
            .max_connections(limit)
            .acquire_timeout(Duration::from_secs(5))
            .connect_lazy_with(self.server.clone().database(&self.name))
    }

    /// A pool of a user who may read and write rows and no more. `drop_row_user` ends it.
    pub async fn row_user(&self) -> MySqlPool {
        let name = &self.name;
        let statements = format!(
            "DROP USER IF EXISTS {name}; CREATE USER {name} IDENTIFIED BY '{name}';
             GRANT SELECT, INSERT, UPDATE, DELETE ON {name}.* TO {name}"
        );
        run(&self.pool(1), &statements).await;
        let options = self.server.clone().database(name);
        MySqlPoolOptions::new().connect_lazy_with(options.username(name).password(name))
    }

    pub async fn drop_row_user(&self) {
        run(&self.pool(1), &format!("DROP USER {}", self.name)).await;
    }

    /// The settings of this database, as a module reads them.
    pub fn config(&self, limit: u32) -> BaseConfig {
        let settings = HashMap::from([
            ("SERVICE_NAME".to_string(), "test".to_string()),
            ("DB_HOST".to_string(), self.server.get_host().to_string()),
            ("DB_PORT".to_string(), self.server.get_port().to_string()),
            (
                "DB_USER".to_string(),
                self.server.get_username().to_string(),
            ),
            ("DB_PASSWORD".to_string(), self.password.clone()),
            ("DB_NAME".to_string(), self.name.clone()),
            ("DB_CONNECTION_LIMIT".to_string(), limit.to_string()),
        ]);
        load_config(&settings).expect("the settings are complete")
    }
}

/// Runs statements that only prepare or look.
#[allow(dead_code)]
pub async fn run(pool: &MySqlPool, statements: &str) {
    raw_sql(AssertSqlSafe(statements))
        .execute(pool)
        .await
        .expect("the statement runs");
}

/// The first column of all rows.
#[allow(dead_code)]
pub async fn texts(pool: &MySqlPool, query: &'static str) -> Vec<String> {
    sqlx::query_scalar(query)
        .fetch_all(pool)
        .await
        .expect("the query runs")
}

/// Lets the server close this connection, as in a restart of MySQL.
#[allow(dead_code)]
pub async fn cut(connection: &mut MySqlConnection, other: &MySqlPool) {
    let id: u64 = sqlx::query_scalar("SELECT CONNECTION_ID()")
        .fetch_one(connection)
        .await
        .expect("the connection has an id");
    run(other, &format!("KILL {id}")).await;
}

/// An empty folder for migration files, with `down/` in it. Each test takes its own name.
#[allow(dead_code)]
pub fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    if folder.exists() {
        fs::remove_dir_all(&folder).expect("the old folder goes away");
    }
    fs::create_dir_all(folder.join("down")).expect("the folder is made");
    folder
}
