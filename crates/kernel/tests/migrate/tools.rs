//! A folder of migrations and a database for it.

use std::fs;
use std::path::PathBuf;

use kernel::migrate::{MigrateError, migrate_down, run_migrations};
use sqlx::mysql::MySqlPool;

use crate::common::{TestDb, database, folder, texts};

pub struct Setup {
    pub db: TestDb,
    pub pool: MySqlPool,
    pub folder: PathBuf,
}

/// An empty database and an empty folder. `file` is `file!()`, `test` the name of the test.
pub async fn setup(file: &str, test: &str) -> Setup {
    let db = database(file, test).await;
    Setup {
        pool: db.pool(4),
        folder: folder(&db.name),
        db,
    }
}

impl Setup {
    /// Writes a file of the folder, for example `0001_a.sql` or `down/0001_a.down.sql`.
    pub fn write(&self, file: &str, content: impl AsRef<[u8]>) {
        fs::write(self.folder.join(file), content).expect("the file is written");
    }

    pub async fn up(&self) -> Result<Vec<String>, MigrateError> {
        run_migrations(&self.pool, &self.folder).await
    }

    pub async fn down(&self, steps: usize) -> Result<Vec<String>, MigrateError> {
        migrate_down(&self.pool, steps, &self.folder).await
    }

    /// The names in the ledger.
    pub async fn ledger(&self) -> Vec<String> {
        texts(
            &self.pool,
            "SELECT name FROM schema_migrations ORDER BY name",
        )
        .await
    }

    /// All tables without the ledger.
    pub async fn tables(&self) -> Vec<String> {
        let mut tables = texts(&self.pool, "SHOW TABLES").await;
        tables.retain(|table| table != "schema_migrations");
        tables
    }
}
