//! The cases of `db.test.ts`.

use std::time::Duration;

use kernel::db::{create_pool, ping, with_transaction};
use kernel::error::{AppError, ErrorCode};
use sqlx::ConnectOptions;
use sqlx::mysql::{MySqlConnectOptions, MySqlPoolOptions};

use crate::common::{database, run, texts};

#[tokio::test]
async fn createpool_maps_the_db_settings_to_mysql2_options() {
    let db = database(file!(), "createpool_maps_the_db_settings").await;
    let mut config = db.config(4);
    config.db_host = "db".to_string();
    config.db_port = 3307;
    config.db_user = "u".to_string();
    config.db_password = "p".to_string();
    config.db_name = "n".to_string();

    let pool = create_pool(&config);

    let options = pool.connect_options();
    assert_eq!(options.get_host(), "db");
    assert_eq!(options.get_port(), 3307);
    assert_eq!(options.get_username(), "u");
    assert_eq!(options.to_url_lossy().password(), Some("p"));
    assert_eq!(options.get_database(), Some("n"));
    assert_eq!(pool.options().get_max_connections(), 4);
    assert_eq!(pool.options().get_acquire_timeout(), Duration::from_secs(5));
    assert_eq!(pool.size(), 0, "no connection is open yet");
}

#[tokio::test]
async fn pingdb_is_true_when_select_1_works() {
    let db = database(file!(), "pingdb_is_true").await;

    assert!(ping(&db.pool(1)).await);
}

#[tokio::test]
async fn pingdb_is_false_when_select_1_fails() {
    let db = database(file!(), "pingdb_is_false").await;
    let pool = db.pool(1);
    pool.close().await;

    assert!(!ping(&pool).await, "a closed pool");

    // Nothing listens on port 1.
    let nobody = MySqlPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy_with(MySqlConnectOptions::new().host("127.0.0.1").port(1));
    assert!(!ping(&nobody).await, "no server");
}

#[tokio::test]
async fn withtransaction_commits_and_releases_when_the_work_succeeds() {
    let db = database(file!(), "withtransaction_commits").await;
    let pool = db.pool(1);
    run(&pool, "CREATE TABLE notes (text VARCHAR(20))").await;

    let result = with_transaction(&pool, |transaction| {
        Box::pin(async move {
            sqlx::query("INSERT INTO notes VALUES ('kept')")
                .execute(&mut **transaction)
                .await?;
            Ok("done")
        })
    })
    .await;

    assert_eq!(result.expect("the work is done"), "done");
    // The pool has one connection: this waits for its return.
    run(&pool, "SELECT 1").await;
    let seen_by_others = texts(&db.pool(1), "SELECT text FROM notes").await;
    assert_eq!(seen_by_others, ["kept"]);
}

#[tokio::test]
async fn withtransaction_rolls_back_releases_and_rethrows_when_the_work_fails() {
    let db = database(file!(), "withtransaction_rolls_back").await;
    let pool = db.pool(1);
    run(&pool, "CREATE TABLE notes (text VARCHAR(20))").await;

    let result: Result<(), AppError> = with_transaction(&pool, |transaction| {
        Box::pin(async move {
            sqlx::query("INSERT INTO notes VALUES ('lost')")
                .execute(&mut **transaction)
                .await?;
            Err(AppError::new(ErrorCode::SplitOpen, "boom"))
        })
    })
    .await;

    let error = result.expect_err("the work failed");
    assert_eq!(
        (error.code, error.message.as_str()),
        (ErrorCode::SplitOpen, "boom")
    );
    run(&pool, "INSERT INTO notes VALUES ('later')").await;
    let seen_by_others = texts(&db.pool(1), "SELECT text FROM notes").await;
    assert_eq!(seen_by_others, ["later"]);
}
