//! A test file whose database is removed.

use std::path::Path;

use testkit::db::{TestDb, file_database};

pub async fn database(folder: &Path) -> TestDb {
    file_database(folder).await
}
