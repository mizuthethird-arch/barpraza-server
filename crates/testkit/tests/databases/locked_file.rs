//! A test file whose database is held by an open transaction.

use std::path::Path;

use testkit::db::{TestDb, file_database};

pub async fn database(folder: &Path) -> TestDb {
    file_database(folder).await
}
