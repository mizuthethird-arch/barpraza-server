//! The cases of `migrate.test.ts`.

use std::fs;
use std::io::ErrorKind;

use kernel::migrate::{MigrateError, MigrationState, MigrationStatus, migrate_status};
use sha2::{Digest, Sha256};

use crate::common::texts;
use crate::tools::{Setup, setup};

#[tokio::test]
async fn runmigrations_applies_files_in_name_order_and_records_a_sha_256_for_each() {
    let setup = setup(file!(), "applies_files_in_name_order").await;
    let first =
        "-- a comment; with a semicolon\nCREATE TABLE a (id INT);\nCREATE INDEX i ON a (id);";
    let second = "CREATE TABLE b (id INT);";
    setup.write("0002_b.sql", second);
    setup.write("0001_a.sql", first);

    let applied = setup.up().await.expect("up runs");

    assert_eq!(applied, ["0001_a.sql", "0002_b.sql"]);
    assert_eq!(setup.tables().await, ["a", "b"]);
    let index = "SELECT index_name FROM information_schema.statistics WHERE table_schema = DATABASE() AND table_name = 'a'";
    assert_eq!(texts(&setup.pool, index).await, ["i"]);
    assert_eq!(setup.ledger().await, ["0001_a.sql", "0002_b.sql"]);
    let checksums = texts(
        &setup.pool,
        "SELECT checksum FROM schema_migrations ORDER BY name",
    )
    .await;
    assert_eq!(checksums, [sha256(first), sha256(second)]);
}

#[tokio::test]
async fn runmigrations_skips_applied_files_on_a_second_run() {
    let setup = setup(file!(), "skips_applied_files").await;
    setup.write("0001_a.sql", "CREATE TABLE a (id INT);");
    setup.up().await.expect("the first run");

    // A second CREATE TABLE would be an error.
    let applied = setup.up().await.expect("the second run");

    assert!(applied.is_empty(), "{applied:?}");
}

#[tokio::test]
async fn runmigrations_ignores_files_that_are_not_sql() {
    let setup = setup(file!(), "ignores_files_that_are_not_sql").await;
    setup.write("notes.txt", "hello");

    let applied = setup.up().await.expect("up runs");

    assert!(applied.is_empty(), "{applied:?}");
}

#[tokio::test]
async fn runmigrations_refuses_to_run_when_an_applied_file_changed() {
    let setup = setup(file!(), "refuses_to_run").await;
    setup.write("0001_a.sql", "CREATE TABLE a (id INT);");
    setup.up().await.expect("the first run");
    // One byte is different.
    setup.write("0001_a.sql", "CREATE TABLE a (id INT) ");
    setup.write("0002_b.sql", "CREATE TABLE b (id INT);");

    let error = setup.up().await.expect_err("the file changed");

    assert!(
        matches!(&error, MigrateError::Changed(file) if file == "0001_a.sql"),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "applied migration 0001_a.sql has changed since it ran; restore the file or add a new migration"
    );
    assert_eq!(setup.ledger().await, ["0001_a.sql"]);
}

#[tokio::test]
async fn migratedown_reverts_the_newest_n_migrations_newest_first() {
    let setup = two_applied("reverts_the_newest_n").await;

    let reverted = setup.down(2).await.expect("down runs");

    assert_eq!(reverted, ["0002_b.sql", "0001_a.sql"]);
    assert!(setup.tables().await.is_empty());
    assert!(setup.ledger().await.is_empty());
}

#[tokio::test]
async fn migratedown_reverts_only_one_when_asked_for_one() {
    let setup = two_applied("reverts_only_one").await;

    let reverted = setup.down(1).await.expect("down runs");

    assert_eq!(reverted, ["0002_b.sql"]);
    assert_eq!(setup.tables().await, ["a"]);
    assert_eq!(setup.ledger().await, ["0001_a.sql"]);
}

#[tokio::test]
async fn migratedown_changes_nothing_when_a_down_script_is_missing() {
    let setup = two_applied("a_down_script_is_missing").await;
    fs::remove_file(setup.folder.join("down/0001_a.down.sql")).expect("the script is removed");

    let error = setup.down(2).await.expect_err("a script is missing");

    assert!(
        matches!(&error, MigrateError::MissingDown(file) if file == "0001_a.sql"),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "migration 0001_a.sql has no down script in down/"
    );
    assert_eq!(setup.tables().await, ["a", "b"]);
    assert_eq!(setup.ledger().await, ["0001_a.sql", "0002_b.sql"]);
}

#[tokio::test]
async fn migratedown_passes_on_other_read_errors() {
    let setup = two_applied("passes_on_other_read_errors").await;
    let script = setup.folder.join("down/0002_b.down.sql");
    fs::remove_file(&script).expect("the script is removed");
    fs::create_dir(&script).expect("a folder is in its place");

    let error = setup.down(1).await.expect_err("a folder is not a file");

    let MigrateError::Read { path, source } = &error else {
        panic!("another error: {error:?}");
    };
    assert_eq!(path, &script);
    assert_eq!(source.kind(), ErrorKind::IsADirectory);
    assert!(error.to_string().contains("0002_b.down.sql"), "{error}");
}

#[tokio::test]
async fn migratedown_reverts_nothing_when_nothing_is_applied() {
    let setup = two_applied("nothing_is_applied").await;
    setup.down(2).await.expect("the first down runs");

    let reverted = setup.down(1).await.expect("down runs");

    assert!(reverted.is_empty(), "{reverted:?}");
}

#[tokio::test]
async fn migratestatus_reports_applied_changed_and_pending() {
    let setup = setup(file!(), "reports_applied_changed_and_pending").await;
    setup.write("0001_a.sql", "CREATE TABLE a (id INT);");
    setup.write("0002_b.sql", "CREATE TABLE b (id INT);");
    setup.up().await.expect("up runs");
    setup.write("0002_b.sql", "CREATE TABLE b (id BIGINT);");
    setup.write("0003_c.sql", "CREATE TABLE c (id INT);");

    let status = migrate_status(&setup.pool, &setup.folder)
        .await
        .expect("status runs");

    let expected = [
        ("0001_a.sql", MigrationState::Applied),
        ("0002_b.sql", MigrationState::Changed),
        ("0003_c.sql", MigrationState::Pending),
    ]
    .map(|(name, state)| MigrationStatus {
        name: name.to_string(),
        state,
    });
    assert_eq!(status, expected);
}

async fn two_applied(test: &str) -> Setup {
    let setup = setup(file!(), test).await;
    for table in ["a", "b"] {
        let name = if table == "a" { "0001_a" } else { "0002_b" };
        setup.write(
            &format!("{name}.sql"),
            format!("CREATE TABLE {table} (id INT);"),
        );
        setup.write(
            &format!("down/{name}.down.sql"),
            format!("DROP TABLE {table};"),
        );
    }
    setup.up().await.expect("up runs");
    setup
}

fn sha256(text: &str) -> String {
    Sha256::digest(text)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
