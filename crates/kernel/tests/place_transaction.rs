//! Work on the database for somebody who holds a place for a hash, and what a connection leaves
//! behind when it comes back to its pool.

#[allow(dead_code)] // Each test program uses only a part of these.
mod common;

use std::future::pending;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use axum::response::IntoResponse;
use common::{TestDb, database, run, texts};
use kernel::AppError;
use kernel::config::BaseConfig;
use kernel::db::{DbPool, Tx, create_bus_pool, create_pool, with_transaction};
use kernel::error::ErrorCode;
use kernel::events::after_commit;
use kernel::http::deadlock::retry;
use kernel::jobs::with_lock;
use kernel::limits::{password_place, pin_place};
use sqlx::MySqlPool;
use tokio::sync::{Notify, watch};
use tokio::time::{Instant, timeout};

const WAIT: &str = "SELECT CAST(@@SESSION.innodb_lock_wait_timeout AS CHAR)";
const SERVER_WAIT: &str = "SELECT CAST(@@GLOBAL.innodb_lock_wait_timeout AS CHAR)";
const NOTES: &str = "SELECT text FROM notes ORDER BY text";

async fn with_tables(test: &str) -> TestDb {
    let db = database(file!(), test).await;
    run(
        &db.pool(1),
        "CREATE TABLE notes (text VARCHAR(40));
         CREATE TABLE codes (id INT PRIMARY KEY, tries INT NOT NULL);
         INSERT INTO codes VALUES (1, 0)",
    )
    .await;
    db
}

async fn add(tx: &mut Tx<'_>, text: &str) -> Result<(), AppError> {
    let insert = sqlx::query("INSERT INTO notes VALUES (?)").bind(text);
    insert.execute(&mut **tx).await?;
    Ok(())
}

/// Ends with this error of MySQL.
async fn signal(tx: &mut Tx<'_>, code: u16) -> Result<(), AppError> {
    let statement = format!("SIGNAL SQLSTATE 'HY000' SET MYSQL_ERRNO = {code}");
    let statement = sqlx::raw_sql(sqlx::AssertSqlSafe(statement));
    statement.execute(&mut **tx).await?;
    Ok(())
}

fn refused() -> AppError {
    AppError::new(ErrorCode::WrongPin, "Wrong PIN")
}

async fn add_a_try(tx: &mut Tx<'_>) -> Result<(), AppError> {
    let update = sqlx::query("UPDATE codes SET tries = tries + 1 WHERE id = 1");
    update.execute(&mut **tx).await?;
    Ok(())
}

/// Runs a caller whose work says over `has_begun` that it is about to end in this way. One that
/// is "dropped" is dropped at that moment, and the answer is None.
async fn run_caller<T>(
    end: &str,
    has_begun: &watch::Sender<bool>,
    caller: impl Future<Output = T>,
) -> Option<T> {
    let leaves = async {
        let mut has_begun = has_begun.subscribe();
        let _ = has_begun.wait_for(|has_begun| *has_begun).await;
        if end != "dropped" {
            pending::<()>().await;
        }
    };
    let caller = async {
        tokio::select! {
            value = caller => Some(value),
            () = leaves => None,
        }
    };
    let in_time = timeout(Duration::from_secs(10), caller).await;
    in_time.expect("the caller ends within 10 s")
}

#[tokio::test]
async fn a_row_that_somebody_holds_is_503_after_3_seconds_and_the_place_is_free() {
    let db = with_tables("a_held_row").await;
    let (pool, others) = (create_pool(&db.config(1)), db.pool(2));
    let mut holder = others.begin().await.expect("a transaction begins");
    sqlx::query("SELECT id FROM codes WHERE id = 1 FOR UPDATE")
        .execute(&mut *holder)
        .await
        .expect("the row is held");

    let place = pin_place().await.expect("the place is free");
    let started = Instant::now();
    let result = place
        .with_transaction(&pool, |tx| Box::pin(add_a_try(tx)))
        .await;
    let waited = started.elapsed();
    let error = result.expect_err("the row is held");
    // MySQL looks at the limit once a second, so 4 s are normal. The rest is for a busy machine:
    // without the short wait it would be 50 s.
    let limits = Duration::from_millis(2_900)..Duration::from_secs(20);
    assert!(limits.contains(&waited), "it waited {waited:?}");

    assert_eq!(error.message, "Too busy. Try again in a moment.");
    let answer = error.into_response();
    assert_eq!(answer.status(), 503);
    assert_eq!(answer.headers()["retry-after"], "10");
    assert_eq!(texts(&pool, WAIT).await, texts(&others, SERVER_WAIT).await);

    // The place stays with the caller, who can go on, and is free when the caller drops it.
    holder.rollback().await.expect("the row is free");
    let again = place.with_transaction(&pool, |tx| Box::pin(add_a_try(tx)));
    again.await.expect("the row is free now");
    drop(place);
    let next = timeout(Duration::from_secs(1), pin_place()).await;
    assert!(matches!(next, Ok(Ok(_))), "the place is not free");
}

#[tokio::test]
async fn the_next_caller_of_the_connection_waits_as_long_as_before() {
    let db = with_tables("the_next_caller").await;
    let (pool, others) = (create_pool(&db.config(1)), db.pool(1));
    let expected = texts(&others, SERVER_WAIT).await;
    assert_eq!(texts(&pool, WAIT).await, expected, "before");

    let mut faults = Vec::new();
    for end in ["success", "error", "1205", "panic", "dropped"] {
        let call_pool = pool.clone();
        let call = async move {
            let place = password_place().await.expect("a place is free");
            let has_begun = watch::Sender::new(false);
            let begins = has_begun.clone();
            let work = place.with_transaction(&call_pool, |tx| {
                Box::pin(async move {
                    let wait: u64 = sqlx::query_scalar("SELECT @@innodb_lock_wait_timeout")
                        .fetch_one(&mut **tx)
                        .await?;
                    assert_eq!(wait, 3, "the wait inside of the work");
                    begins.send_replace(true);
                    match end {
                        "success" => Ok("success".to_string()),
                        "error" => Err(refused()),
                        "1205" => signal(tx, 1205).await.map(|()| String::new()),
                        "panic" => panic!("planned"),
                        _ => pending().await,
                    }
                })
            });
            match run_caller(end, &has_begun, work).await {
                Some(Ok(text)) => text,
                Some(Err(error)) => error.code.as_str().to_string(),
                None => "dropped".to_string(),
            }
        };
        let found = tokio::spawn(call).await.map_err(|error| {
            let panic = error.into_panic();
            let text = panic.downcast_ref::<&str>();
            text.map_or("another panic".to_string(), ToString::to_string)
        });
        let found = found.unwrap_or_else(|text| text);
        let wanted = match end {
            "error" => "wrong_pin",
            "1205" => "unavailable",
            "panic" => "planned",
            _ => end,
        };
        if found != wanted {
            faults.push(format!("{end}: the call ends with {found}"));
        }
        let wait = texts(&pool, WAIT).await;
        if wait != expected {
            faults.push(format!("{end}: the next caller waits {wait:?} s"));
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

#[tokio::test]
async fn work_that_succeeds_is_saved_and_work_that_fails_leaves_no_row() {
    let db = with_tables("saved_or_not").await;
    let (pool, others) = (create_pool(&db.config(1)), db.pool(1));
    let place = password_place().await.expect("a place is free");
    let is_told = Arc::new(Notify::new());

    // A hash runs inside of the work, and `after_commit` begins when the row is there.
    let (teller, seen_by) = (is_told.clone(), others.clone());
    let hash = place
        .with_transaction(&pool, |tx| {
            let place = &place;
            Box::pin(async move {
                let hash = place.run(|| "hash".to_string()).await?;
                add(tx, &hash).await?;
                after_commit(tx, async move {
                    if texts(&seen_by, NOTES).await == ["hash"] {
                        teller.notify_one();
                    }
                });
                Ok(hash)
            })
        })
        .await;
    assert_eq!(hash.expect("the work succeeds"), "hash");
    let told = timeout(Duration::from_secs(5), is_told.notified()).await;
    assert!(told.is_ok(), "after_commit has not run, or saw no row");

    for end in ["the work fails", "COMMIT fails"] {
        let teller = is_told.clone();
        let failed = place
            .with_transaction(&pool, |tx| {
                Box::pin(async move {
                    add(tx, "lost").await?;
                    after_commit(tx, async move { teller.notify_one() });
                    if end == "the work fails" {
                        return Err(refused());
                    }
                    // The connection is gone, and the work does not say so.
                    let kill = sqlx::raw_sql("KILL CONNECTION_ID()");
                    let _ = kill.execute(&mut **tx).await;
                    Ok(())
                })
            })
            .await;
        let code = failed.err().map(|error| error.code);
        assert!(code.is_some(), "{end}: the caller reads a success");
        if end == "the work fails" {
            assert_eq!(code, Some(ErrorCode::WrongPin));
        }
        let told = timeout(Duration::from_millis(200), is_told.notified()).await;
        assert!(told.is_err(), "{end}: after_commit runs without a commit");
    }

    // A deadlock goes on to `retry`, which runs the work again.
    let tries = AtomicU32::new(0);
    let again = retry(|| {
        place.with_transaction(&pool, |tx| {
            let number = tries.fetch_add(1, Ordering::SeqCst) + 1;
            Box::pin(async move {
                add(tx, &format!("try {number}")).await?;
                if number == 1 {
                    signal(tx, 1213).await?;
                }
                Ok(())
            })
        })
    })
    .await;
    assert!(again.is_ok(), "{again:?}");
    assert_eq!(texts(&others, NOTES).await, ["hash", "try 2"]);
}

type CreatePool = fn(&BaseConfig) -> DbPool;

/// How a caller of a connection ends.
const ENDS: [&str; 4] = ["success", "error", "panic", "dropped"];

/// Ends in this way, also a caller that is dropped.
async fn end_with(end: &str) -> Result<(), AppError> {
    match end {
        "success" => Ok(()),
        "error" => Err(refused()),
        "panic" => panic!("planned"),
        _ => pending().await,
    }
}

/// Runs a caller that may panic. False: its work has not come to its end.
async fn leave(
    end: &'static str,
    has_begun: watch::Sender<bool>,
    caller: impl Future<Output = ()> + Send + 'static,
) -> bool {
    let begins = has_begun.clone();
    let caller = tokio::spawn(async move { run_caller(end, &begins, caller).await });
    let _ = caller.await;
    *has_begun.borrow()
}

#[tokio::test]
async fn a_connection_that_comes_back_has_nothing_of_its_last_caller() {
    let db = with_tables("nothing_left").await;
    let others = db.pool(1);
    let server_wait = texts(&others, SERVER_WAIT).await;
    let pools: [(&str, CreatePool); 2] = [("module", create_pool), ("bus", create_bus_pool)];
    let mut faults = Vec::new();

    for (pool_name, create) in pools {
        for end in ENDS {
            let name = format!("{pool_name}, {end}");
            let pool = create(&db.config(1));
            let id = texts(&pool, ID).await;
            let (locks, call_pool) = ([1, 2].map(|n| format!("{}.{n}", db.name)), pool.clone());
            let names = locks.clone();
            let has_begun = watch::Sender::new(false);
            let begins = has_begun.clone();
            let has_begun = leave(end, has_begun, async move {
                let work = with_transaction(&call_pool, |tx| {
                    Box::pin(async move {
                        add(tx, "open").await?;
                        sqlx::query("SET SESSION innodb_lock_wait_timeout = 7")
                            .execute(&mut **tx)
                            .await?;
                        for name in names {
                            let lock = sqlx::query("DO GET_LOCK(?, 0)").bind(name);
                            lock.execute(&mut **tx).await?;
                        }
                        begins.send_replace(true);
                        end_with(end).await
                    })
                });
                let _ = work.await;
            })
            .await;
            if !has_begun {
                faults.push(format!("{name}: the work has not asked for its locks"));
            }
            look_at(
                (&name, &id),
                &pool,
                &others,
                &locks,
                &server_wait,
                &mut faults,
            )
            .await;
        }

        // `with_lock` gives its lock back itself when the work ends. `clean_up` does it for a
        // caller that panics or is dropped.
        for end in ENDS {
            let name = format!("{pool_name}, with_lock, {end}");
            let pool = create(&db.config(1));
            let id = texts(&pool, ID).await;
            let (lock, call_pool) = (format!("{}.job", db.name), pool.clone());
            let (job, has_begun) = (lock.clone(), watch::Sender::new(false));
            let begins = has_begun.clone();
            let has_begun = leave(end, has_begun, async move {
                let work = async move {
                    begins.send_replace(true);
                    end_with(end).await
                };
                let _ = with_lock(&call_pool, &job, work).await;
            })
            .await;
            if !has_begun {
                faults.push(format!("{name}: the work has not run"));
            }
            look_at(
                (&name, &id),
                &pool,
                &others,
                &[lock],
                &server_wait,
                &mut faults,
            )
            .await;
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
    let saved = texts(&others, NOTES).await;
    assert_eq!(saved, ["open", "open"], "the rows of the two successes");
}

const ID: &str = "SELECT CAST(CONNECTION_ID() AS CHAR)";

/// What the next caller of the only connection of `pool` finds. It is the connection with this id:
/// it was repaired and not closed.
async fn look_at(
    (name, id): (&str, &[String]),
    pool: &DbPool,
    others: &MySqlPool,
    locks: &[String],
    server_wait: &[String],
    faults: &mut Vec<String>,
) {
    if texts(pool, ID).await != id {
        faults.push(format!("{name}: the connection was closed"));
    }
    let wait = texts(pool, WAIT).await;
    if wait != server_wait {
        faults.push(format!("{name}: the next caller waits {wait:?} s"));
    }
    let mine = "SELECT CAST(COUNT(*) AS CHAR) FROM information_schema.innodb_trx
                WHERE trx_mysql_thread_id = CONNECTION_ID()";
    if texts(pool, mine).await != ["0"] {
        faults.push(format!("{name}: a transaction is open"));
    }
    for lock in locks {
        // The connection itself gets a lock that it has already, so somebody else asks.
        let is_free = sqlx::query_scalar("SELECT IS_FREE_LOCK(?)").bind(lock);
        let is_free: i64 = is_free.fetch_one(others).await.expect("it answers");
        if is_free != 1 {
            faults.push(format!("{name}: {lock} is still held"));
        }
    }
}
