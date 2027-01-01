//! The test file of the child process, so that it does not touch the databases of the others.

use std::path::Path;

use testkit::db::{TestDb, file_database};

pub async fn database(folder: &Path) -> TestDb {
    file_database(folder).await
}
