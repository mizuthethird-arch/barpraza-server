//! Work that MySQL ended with a deadlock runs again.

mod common;

use std::io::ErrorKind;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use common::{database, run, texts};
use kernel::db::with_transaction;
use kernel::error::AppError;
use kernel::http::deadlock::retry;
use sqlx::mysql::{MySqlConnection, MySqlPool};
use sqlx::{AssertSqlSafe, raw_sql};
use tokio::sync::Barrier;

#[tokio::test]
async fn two_tasks_in_opposite_order_both_finish() {
    let db = database(file!(), "two_tasks_in_opposite_order_both_finish").await;
    let pool = db.pool(4);
    run(
        &pool,
        "CREATE TABLE stock (id INT PRIMARY KEY, log VARCHAR(20) NOT NULL);
         INSERT INTO stock VALUES (1, ''), (2, '')",
    )
    .await;
    let both_hold_a_row = Arc::new(Barrier::new(2));
    let attempts = Arc::new(AtomicU32::new(0));

    let tasks = [("a", [1, 2]), ("b", [2, 1])].map(|(name, ids)| {
        let (pool, barrier, attempts) = (pool.clone(), both_hold_a_row.clone(), attempts.clone());
        tokio::spawn(async move {
            let mut is_first_attempt = true;
            retry(|| {
                attempts.fetch_add(1, Ordering::SeqCst);
                let meet = std::mem::take(&mut is_first_attempt);
                let barrier = &barrier;
                with_transaction(&pool, move |transaction| {
                    Box::pin(async move {
                        append(transaction, name, ids[0]).await?;
                        if meet {
                            barrier.wait().await;
                        }
                        append(transaction, name, ids[1]).await
                    })
                })
            })
            .await
        })
    });
    for task in tasks {
        task.await.expect("no panic").expect("the work is done");
    }

    let logs = texts(&pool, "SELECT log FROM stock ORDER BY id").await;
    assert!(logs == ["ab", "ab"] || logs == ["ba", "ba"], "{logs:?}");
    assert_eq!(
        attempts.load(Ordering::SeqCst),
        3,
        "one of the two ran twice"
    );
}

async fn append(connection: &mut MySqlConnection, name: &str, id: i32) -> Result<(), AppError> {
    sqlx::query("UPDATE stock SET log = CONCAT(log, ?) WHERE id = ?")
        .bind(name)
        .bind(id)
        .execute(connection)
        .await?;
    Ok(())
}

#[tokio::test]
async fn a_deadlock_without_end_is_returned_after_5_attempts() {
    let db = database(file!(), "a_deadlock_without_end").await;

    let (error, attempts) = failing(&db.pool(1), Some(1213)).await;

    assert_eq!(attempts, 5);
    assert_eq!(error.mysql_code(), Some(1213));
}

/// A double key, a wait for a lock that was too long, and a lost connection.
#[tokio::test]
async fn any_other_error_is_returned_at_once() {
    let db = database(file!(), "any_other_error").await;
    let pool = db.pool(1);

    for code in [Some(1062), Some(1205), None] {
        let (error, attempts) = failing(&pool, code).await;
        assert_eq!(attempts, 1, "{code:?}");
        assert_eq!(error.mysql_code(), code);
    }
}

/// Work that always ends with this error of MySQL, or with a lost connection: the answer and how
/// often it ran.
async fn failing(pool: &MySqlPool, code: Option<u16>) -> (AppError, u32) {
    let mut attempts = 0;
    let result = retry(|| {
        attempts += 1;
        async move {
            let Some(code) = code else {
                return Err(sqlx::Error::Io(ErrorKind::ConnectionReset.into()).into());
            };
            let statement = format!("SIGNAL SQLSTATE 'HY000' SET MYSQL_ERRNO = {code}");
            raw_sql(AssertSqlSafe(statement)).execute(pool).await?;
            Ok(())
        }
    })
    .await;
    (result.expect_err("the work always fails"), attempts)
}
