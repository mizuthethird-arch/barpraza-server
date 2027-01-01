//! The tables that every schema has: outbox, inbox and idempotency_keys.
//! The first four cases are those of `migrations.test.ts`.

mod common;

use std::fs;
use std::path::Path;

use common::{database, texts};
use kernel::migrate::{migrate_down, run_migrations};
use sha2::{Digest, Sha256};
use sqlx::AssertSqlSafe;
use sqlx::mysql::MySqlPool;

const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations");
const TABLES: [&str; 3] = ["idempotency_keys", "inbox", "outbox"];

#[tokio::test]
async fn migrations_creates_the_outbox_inbox_and_idempotency_keys_tables() {
    let pool = migrated("creates_the_tables").await;

    let tables = texts(&pool, "SHOW TABLES").await;

    assert_eq!(
        tables,
        ["idempotency_keys", "inbox", "outbox", "schema_migrations"]
    );
}

#[tokio::test]
async fn migrations_gives_outbox_and_inbox_the_columns_that_service_kit_reads_and_writes() {
    let pool = migrated("outbox_and_inbox").await;

    assert_eq!(
        columns(&pool, "outbox").await,
        [
            "id",
            "type",
            "payload",
            "occurred_at",
            "published_at",
            "attempts"
        ]
    );
    assert_eq!(columns(&pool, "inbox").await, ["message_id", "received_at"]);
}

#[tokio::test]
async fn migrations_gives_idempotency_keys_the_columns_that_idempotent_reads_and_writes() {
    let pool = migrated("idempotency_keys").await;

    assert_eq!(
        columns(&pool, "idempotency_keys").await,
        ["key", "scope", "request_hash", "response", "expires_at"]
    );
}

#[tokio::test]
async fn migrations_gives_the_same_schema_after_up_down_and_up() {
    let pool = migrated("up_down_and_up").await;
    let first = schema(&pool).await;

    down(&pool, 3).await;
    assert_eq!(texts(&pool, "SHOW TABLES").await, ["schema_migrations"]);

    up(&pool).await;
    assert_eq!(schema(&pool).await, first);
}

/// Each column: table, name, type, null, default and extra. Then each key.
#[tokio::test]
async fn the_tables_have_exactly_these_columns_and_keys() {
    let pool = migrated("exact_columns").await;

    let columns = texts(
        &pool,
        "SELECT CONCAT_WS(' | ', table_name, column_name, column_type, is_nullable,
                COALESCE(column_default, '-'), extra)
         FROM information_schema.columns
         WHERE table_schema = DATABASE() AND table_name <> 'schema_migrations'
         ORDER BY table_name, ordinal_position",
    )
    .await;
    assert_eq!(
        columns,
        [
            "idempotency_keys | key | varchar(100) | NO | - | ",
            "idempotency_keys | scope | varchar(100) | NO | - | ",
            "idempotency_keys | request_hash | char(64) | NO | - | ",
            "idempotency_keys | response | json | YES | - | ",
            "idempotency_keys | expires_at | datetime(3) | NO | - | ",
            "inbox | message_id | varchar(100) | NO | - | ",
            "inbox | received_at | datetime(3) | NO | CURRENT_TIMESTAMP(3) | DEFAULT_GENERATED",
            "outbox | id | char(36) | NO | - | ",
            "outbox | type | varchar(100) | NO | - | ",
            "outbox | payload | json | NO | - | ",
            "outbox | occurred_at | datetime(3) | NO | - | ",
            "outbox | published_at | datetime(3) | YES | - | ",
            "outbox | attempts | int unsigned | NO | 0 | ",
        ]
    );
    assert_eq!(
        keys(&pool).await,
        [
            "idempotency_keys | expires_at",
            "idempotency_keys | key,scope | primary",
            "inbox | message_id | primary",
            "inbox | received_at",
            "outbox | id | primary",
            "outbox | published_at,occurred_at",
        ]
    );
}

/// 0002 has the key on `expires_at` already.
#[tokio::test]
async fn the_third_file_adds_only_the_key_of_the_inbox() {
    let pool = migrated("the_third_file").await;
    let with_it = keys(&pool).await;

    assert_eq!(down(&pool, 1).await, ["0003_clean_up_keys.sql"]);
    let mut without_it = keys(&pool).await;
    assert!(!without_it.contains(&"inbox | received_at".to_string()));
    without_it.push("inbox | received_at".to_string());
    without_it.sort();
    assert_eq!(without_it, with_it);

    assert_eq!(up(&pool).await, ["0003_clean_up_keys.sql"]);
}

/// The databases of today hold the SHA-256 of these files: one other byte and the runner refuses.
#[test]
fn the_files_of_today_are_the_same_to_the_byte() {
    let files = [
        (
            "0001_init.sql",
            "355359a743532205bcabaf899cff5535bef7a8afb55f71c108cd8447366d1cf9",
        ),
        (
            "down/0001_init.down.sql",
            "faf55560061ff45f50504206a30957a57e02d1ccb036be214309bfe2ce38af70",
        ),
        (
            "0002_idempotency_keys.sql",
            "b6c188a6cd54cdb8e17152e7f37a21f4f6475373f9ff7132cfe98e03746d154a",
        ),
        (
            "down/0002_idempotency_keys.down.sql",
            "1d700b950fe8a6c9432c171a902937e3207138e3f3d1c71673b89150ab49ff21",
        ),
    ];

    for (file, expected) in files {
        let bytes = fs::read(Path::new(FOLDER).join(file))
            .unwrap_or_else(|error| panic!("{file}: {error}"));
        let hash: String = Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(hash, expected, "{file}");
    }
}

/// A new database with all files applied.
async fn migrated(test: &str) -> MySqlPool {
    let pool = database(file!(), test).await.pool(2);
    let applied = up(&pool).await;
    assert_eq!(
        applied,
        [
            "0001_init.sql",
            "0002_idempotency_keys.sql",
            "0003_clean_up_keys.sql"
        ]
    );
    pool
}

async fn up(pool: &MySqlPool) -> Vec<String> {
    run_migrations(pool, Path::new(FOLDER))
        .await
        .expect("up runs")
}

async fn down(pool: &MySqlPool, steps: usize) -> Vec<String> {
    migrate_down(pool, steps, Path::new(FOLDER))
        .await
        .expect("down runs")
}

/// The names of the columns in their order.
async fn columns(pool: &MySqlPool, table: &str) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT column_name FROM information_schema.columns
         WHERE table_schema = DATABASE() AND table_name = ? ORDER BY ordinal_position",
    )
    .bind(table)
    .fetch_all(pool)
    .await
    .expect("the query runs")
}

/// Each key with its columns in their order. Its name is free.
async fn keys(pool: &MySqlPool) -> Vec<String> {
    let mut keys = texts(
        pool,
        "SELECT CONCAT_WS(' | ', table_name, GROUP_CONCAT(column_name ORDER BY seq_in_index),
                IF(index_name = 'PRIMARY', 'primary', IF(non_unique = 0, 'unique', NULL)))
         FROM information_schema.statistics
         WHERE table_schema = DATABASE() AND table_name <> 'schema_migrations'
         GROUP BY table_name, index_name, non_unique",
    )
    .await;
    keys.sort();
    keys
}

/// What MySQL itself says about each table.
async fn schema(pool: &MySqlPool) -> Vec<String> {
    let mut texts = Vec::new();
    for table in TABLES {
        let query = format!("SHOW CREATE TABLE {table}");
        let (_, text): (String, String) = sqlx::query_as(AssertSqlSafe(query))
            .fetch_one(pool)
            .await
            .expect("the table is there");
        texts.push(text);
    }
    texts
}
