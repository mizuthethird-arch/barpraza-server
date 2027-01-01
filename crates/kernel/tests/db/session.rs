//! The session, the limits and the silence of a pool.

use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::response::IntoResponse;
use kernel::db::{DbPool, create_pool, with_transaction};
use kernel::error::{AppError, ErrorCode};
use sqlx::mysql::MySqlConnection;
use sqlx::{AssertSqlSafe, raw_sql};
use tokio::net::TcpListener;
use tracing::Level;

use crate::common::{database, run};

#[tokio::test]
async fn the_session_is_that_of_the_old_server() {
    let db = database(file!(), "the_session").await;
    let pool = create_pool(&db.config(1));
    let mut connection = pool.acquire().await.expect("the pool answers");

    assert_session(&mut connection, &db.name).await;
}

/// MySQL closes idle connections, for example in a restart.
#[tokio::test]
async fn a_connection_that_died_in_the_pool_is_replaced() {
    let db = database(file!(), "died_in_the_pool").await;
    let pool = create_pool(&db.config(1));
    let first = connection_id(&pool).await;
    for _ in 0..100 {
        if pool.num_idle() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(pool.num_idle(), 1, "the connection is back in the pool");

    run(&db.pool(1), &format!("KILL {first}")).await;

    assert_ne!(connection_id(&pool).await, first);
    let mut connection = pool.acquire().await.expect("the pool answers");
    assert_session(&mut connection, &db.name).await;
}

/// The id of the connection that a unit of work gets.
async fn connection_id(pool: &DbPool) -> u64 {
    with_transaction(pool, |transaction| {
        Box::pin(async move {
            let query = sqlx::query_scalar("SELECT CONNECTION_ID()");
            Ok(query.fetch_one(&mut **transaction).await?)
        })
    })
    .await
    .expect("the unit of work runs")
}

async fn assert_session(connection: &mut MySqlConnection, database: &str) {
    // Each setting of the session and the value that it must have.
    let rows = [
        ("@@SESSION.sql_mode", "@@GLOBAL.sql_mode"),
        ("@@SESSION.time_zone", "'+00:00'"),
        ("@@character_set_client", "'utf8mb4'"),
        ("@@character_set_connection", "'utf8mb4'"),
        ("@@character_set_results", "'utf8mb4'"),
        ("@@collation_connection", "'utf8mb4_unicode_ci'"),
        ("DATABASE()", &format!("'{database}'")),
    ];
    let mut faults = Vec::new();
    for (setting, expected) in rows {
        let query = format!("SELECT CONCAT({setting}), CONCAT({expected})");
        let (found, expected): (String, String) = sqlx::query_as(AssertSqlSafe(query))
            .fetch_one(&mut *connection)
            .await
            .expect("the connection answers");
        if found != expected {
            faults.push(format!("{setting}: {found} and not {expected}"));
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

#[tokio::test]
async fn an_update_counts_the_rows_that_it_found() {
    let db = database(file!(), "an_update_counts").await;
    let pool = create_pool(&db.config(1));

    raw_sql("CREATE TABLE notes (id INT); INSERT INTO notes VALUES (1), (2)")
        .execute(&pool)
        .await
        .expect("the pool answers");
    let result = sqlx::query("UPDATE notes SET id = 1 WHERE id = 1")
        .execute(&pool)
        .await
        .expect("the update runs");

    assert_eq!(result.rows_affected(), 1, "found, but not changed");
}

/// A pool that is full, and a server that takes the connection and then says nothing.
#[tokio::test]
async fn nobody_waits_longer_than_5_seconds_for_a_connection() {
    let db = database(file!(), "nobody_waits_longer").await;
    let full = create_pool(&db.config(1));
    let _held = full.acquire().await.expect("the first connection is free");
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
    let mut config = db.config(1);
    config.db_host = "127.0.0.1".to_string();
    config.db_port = listener.local_addr().expect("an address").port();
    let silent = create_pool(&config);

    let (full, silent) = tokio::join!(wait(&full), wait(&silent));

    for (what, (error, waited)) in [("full", full), ("silent", silent)] {
        assert_eq!(error.code, ErrorCode::Unavailable, "{what}");
        assert!((4..8).contains(&waited.as_secs()), "{what}: {waited:?}");
    }
}

async fn wait(pool: &DbPool) -> (AppError, Duration) {
    let start = Instant::now();
    let error = with_transaction(pool, |_| Box::pin(async move { Ok(()) }))
        .await
        .expect_err("no connection is free");
    (error, start.elapsed())
}

#[tokio::test]
async fn the_password_is_in_no_text() {
    let db = database(file!(), "the_password").await;
    let mut config = db.config(1);
    config.db_password = "wrong-horse-battery".to_string();
    let pool = create_pool(&config);

    let error = with_transaction(&pool, |_| Box::pin(async move { Ok(()) }))
        .await
        .expect_err("the password is wrong");

    assert_eq!(error.code, ErrorCode::Internal);
    assert_eq!(error.mysql_code(), Some(1045));
    let shown = format!("{pool:?} {error:?}");
    assert!(!shown.contains("wrong-horse"), "{shown}");
}

/// Each statement would be in the log of sqlx at `debug`, a slow one also at `warn`.
/// The third one fails: the log gets its code.
#[tokio::test]
async fn the_log_holds_no_statement_and_no_row() {
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    // For the whole test program, so no other test can switch a log line off.
    tracing::subscriber::set_global_default(subscriber).expect("only this test sets a log");
    let db = database(file!(), "the_log_holds_no_statement").await;
    let pool = create_pool(&db.config(1));

    tracing::debug!("the log works");
    run(&pool, "SELECT 'fast-anna@example.com'").await;
    run(&pool, "SELECT 'slow-anna@example.com', SLEEP(1.1)").await;
    let failing = "SIGNAL SQLSTATE 'HY000' SET MYSQL_ERRNO = 3819, MESSAGE_TEXT = 'row-anna'";
    let result = raw_sql(failing).execute(&pool).await;
    let error = AppError::from(result.expect_err("the statement fails"));
    let _ = error.into_response();

    let text = log.text();
    assert!(text.contains("the log works"), "{text}");
    assert!(text.contains("mysql 3819"), "{text}");
    for secret in ["fast-anna", "slow-anna", "row-anna"] {
        assert!(!text.contains(secret), "{secret}: {text}");
    }
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Log {
    fn text(&self) -> String {
        let bytes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut log = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        log.extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
