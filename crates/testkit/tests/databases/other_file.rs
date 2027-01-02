//! A second test file: its database is not the one of `main.rs`.

use std::path::Path;

use testkit::db::{self, TestDb, file_database};

pub async fn database(folder: &Path) -> TestDb {
    file_database(folder).await
}

pub async fn folder_round_trip(folder: &Path) -> Result<(), String> {
    db::folder_round_trip(folder).await
}

pub async fn migration_round_trip(module: &str) -> Result<(), String> {
    db::migration_round_trip(module).await
}
