//! A second test file: its database is not the one of `main.rs`.

use std::path::Path;

use testkit::db::{TestDb, file_database};

pub async fn database(folder: &Path) -> TestDb {
    file_database(folder).await
}
