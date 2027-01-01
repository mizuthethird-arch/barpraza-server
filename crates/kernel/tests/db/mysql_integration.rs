//! The cases of `mysql.integration.test.ts`.

use std::fs;
use std::path::Path;

use kernel::db::{create_pool, ping, with_transaction};
use kernel::error::{AppError, ErrorCode};
use kernel::migrate::{
    MigrateError, MigrationState, MigrationStatus, migrate_down, migrate_status, run_migrations,
};

use crate::common::{database, folder, run, texts};

const FILES: [&str; 2] = ["0001_items.sql", "0002_tags.sql"];

#[tokio::test]
async fn against_a_real_mysql_8_4_pings_the_database() {
    let db = database(file!(), "pings_the_database").await;

    assert!(ping(&create_pool(&db.config(4))).await);
}

#[tokio::test]
async fn against_a_real_mysql_8_4_runs_up_down_and_up_again_and_stays_idempotent() {
    let db = database(file!(), "runs_up_down_and_up_again").await;
    let pool = create_pool(&db.config(4));
    let folder = folder(&db.name);
    write_migrations(&folder);

    assert_eq!(up(&pool, &folder).await, FILES);
    let tables = texts(&pool, "SHOW TABLES").await;
    assert_eq!(tables, ["items", "schema_migrations", "tags"]);
    assert!(up(&pool, &folder).await.is_empty());

    let reverted = migrate_down(&pool, 2, &folder).await.expect("down runs");
    assert_eq!(reverted, ["0002_tags.sql", "0001_items.sql"]);
    assert_eq!(texts(&pool, "SHOW TABLES").await, ["schema_migrations"]);

    assert_eq!(up(&pool, &folder).await, FILES);
    let status = migrate_status(&pool, &folder).await.expect("status runs");
    let applied = FILES.map(|name| MigrationStatus {
        name: name.to_string(),
        state: MigrationState::Applied,
    });
    assert_eq!(status, applied);
}

#[tokio::test]
async fn against_a_real_mysql_8_4_refuses_to_run_when_an_applied_file_changed() {
    let db = database(file!(), "refuses_to_run").await;
    let pool = create_pool(&db.config(4));
    let folder = folder(&db.name);
    write_migrations(&folder);
    up(&pool, &folder).await;

    write(
        &folder,
        FILES[0],
        "CREATE TABLE items (id BIGINT PRIMARY KEY);\n",
    );

    let error = run_migrations(&pool, &folder)
        .await
        .expect_err("the file changed");
    assert!(
        matches!(&error, MigrateError::Changed(file) if file == FILES[0]),
        "{error:?}"
    );
    let status = migrate_status(&pool, &folder).await.expect("status runs");
    assert_eq!(status[0].state, MigrationState::Changed);
}

#[tokio::test]
async fn against_a_real_mysql_8_4_commits_a_transaction_and_rolls_back_a_failed_one() {
    let db = database(file!(), "commits_a_transaction").await;
    let pool = create_pool(&db.config(4));
    run(
        &db.pool(1),
        "CREATE TABLE tags (id INT PRIMARY KEY, label VARCHAR(20))",
    )
    .await;

    with_transaction(&pool, |transaction| {
        Box::pin(async move {
            sqlx::query("INSERT INTO tags (id, label) VALUES (1, ?)")
                .bind("kept")
                .execute(&mut **transaction)
                .await?;
            Ok(())
        })
    })
    .await
    .expect("the work is done");
    let error = with_transaction(&pool, |transaction| {
        Box::pin(async move {
            sqlx::query("INSERT INTO tags (id, label) VALUES (2, ?)")
                .bind("lost")
                .execute(&mut **transaction)
                .await?;
            Err::<(), _>(AppError::new(ErrorCode::BadRequest, "boom"))
        })
    })
    .await
    .expect_err("the work failed");

    assert_eq!(error.message, "boom");
    assert_eq!(texts(&pool, "SELECT label FROM tags").await, ["kept"]);
}

async fn up(pool: &kernel::db::DbPool, folder: &Path) -> Vec<String> {
    run_migrations(pool, folder).await.expect("up runs")
}

fn write_migrations(folder: &Path) {
    write(
        folder,
        FILES[0],
        "-- items\nCREATE TABLE items (id INT PRIMARY KEY, name VARCHAR(50) NOT NULL);\n",
    );
    write(folder, "down/0001_items.down.sql", "DROP TABLE items;\n");
    write(
        folder,
        FILES[1],
        "CREATE TABLE tags (id INT PRIMARY KEY);\nALTER TABLE tags ADD COLUMN label VARCHAR(20);\n",
    );
    write(folder, "down/0002_tags.down.sql", "DROP TABLE tags;\n");
}

fn write(folder: &Path, file: &str, text: &str) {
    fs::write(folder.join(file), text).expect("the file is written");
}
