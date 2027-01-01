//! A caller that goes away in the middle of a unit of work, at each place where it can wait.
//! The next caller of the connection must not notice it.

use std::future::poll_fn;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Poll;
use std::time::Duration;

use kernel::config::BaseConfig;
use kernel::db::{DbPool, create_bus_pool, create_pool, with_transaction};
use kernel::error::AppError;
use sqlx::mysql::MySqlPool;
use tokio::time::{sleep, timeout};

use crate::common::{TestDb, database, run};

const INSERT: &str = "INSERT INTO notes VALUES (?)";

type CreatePool = fn(&BaseConfig) -> DbPool;

/// The pool of a module and the one of the bus clean up in the same way.
const POOLS: [(&str, CreatePool); 2] = [("module", create_pool), ("bus", create_bus_pool)];

/// The statements are prepared already, as in a server that runs for a while.
#[tokio::test]
async fn a_caller_that_goes_away_leaves_a_clean_connection() {
    let db = with_table("goes_away").await;
    let others = db.pool(1);
    let mut faults = Vec::new();

    for (name, create) in POOLS {
        for polls in 1.. {
            let pool = create(&db.config(1));
            add(&pool, "first", &AtomicBool::new(false))
                .await
                .expect("the first unit of work runs");
            if go_away_after(polls, name, &pool, &others, &mut faults).await {
                break;
            }
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

/// The INSERT is new on the connection, so the caller can also go away while it is prepared.
#[tokio::test]
async fn a_caller_that_goes_away_from_a_new_statement_gives_its_place_back() {
    let db = with_table("goes_away_from_a_new_statement").await;
    let others = db.pool(1);
    let mut faults = Vec::new();

    for (name, create) in POOLS {
        for polls in 1.. {
            let pool = create(&db.config(1));
            run(&pool, "SELECT 1").await;
            if go_away_after(polls, name, &pool, &others, &mut faults).await {
                break;
            }
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

/// Drops a unit of work after this number of polls and looks at what the next caller gets.
/// True when the unit of work came to its end before.
async fn go_away_after(
    polls: usize,
    name: &str,
    pool: &DbPool,
    others: &MySqlPool,
    faults: &mut Vec<String>,
) -> bool {
    let (dropped, next) = (
        format!("{name} dropped {polls}"),
        format!("{name} next {polls}"),
    );
    let work_is_done = AtomicBool::new(false);
    wait_for_the_connection(pool).await;

    let end = poll_times(polls, add(pool, &dropped, &work_is_done)).await;

    let saved = sqlx::query(INSERT).bind(&next).execute(pool).await;
    if let Err(error) = saved {
        faults.push(format!(
            "{name}, poll {polls}: the next caller gets {error:?}"
        ));
    } else if !is_saved(others, &next).await {
        faults.push(format!(
            "{name}, poll {polls}: the row of the next caller is lost"
        ));
    }
    let is_there = is_saved(others, &dropped).await;
    if let Some(result) = end {
        result.expect("the unit of work runs");
        assert!(is_there, "the unit of work ended, and its row is lost");
        return true;
    }
    // After the work comes COMMIT: dropped there, the row can be saved or not.
    if is_there && !work_is_done.load(Ordering::SeqCst) {
        faults.push(format!(
            "{name}, poll {polls}: the row of the dropped work is saved"
        ));
    }
    false
}

/// A connection goes back to its pool a moment after its use. Without this wait the same number of
/// polls would not always reach the same place.
async fn wait_for_the_connection(pool: &DbPool) {
    let back = async {
        while pool.num_idle() == 0 {
            sleep(Duration::from_millis(1)).await;
        }
    };
    timeout(Duration::from_secs(5), back)
        .await
        .expect("the connection is back in the pool");
}

/// Polls `work` this often, each time when its waker calls, and then drops it.
/// Gives its result when it ended before.
async fn poll_times<T>(polls: usize, work: impl Future<Output = T>) -> Option<T> {
    let mut work = pin!(work);
    let mut done = 0;
    poll_fn(|context| {
        done += 1;
        match work.as_mut().poll(context) {
            Poll::Ready(result) => Poll::Ready(Some(result)),
            Poll::Pending if done == polls => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    })
    .await
}

/// A unit of work with one row. `is_done` is set before COMMIT.
async fn add(pool: &DbPool, text: &str, is_done: &AtomicBool) -> Result<(), AppError> {
    with_transaction(pool, |transaction| {
        Box::pin(async move {
            sqlx::query(INSERT)
                .bind(text)
                .execute(&mut **transaction)
                .await?;
            is_done.store(true, Ordering::SeqCst);
            Ok(())
        })
    })
    .await
}

async fn is_saved(others: &MySqlPool, text: &str) -> bool {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM notes WHERE text = ?")
        .bind(text)
        .fetch_one(others)
        .await
        .expect("the query runs");
    count == 1
}

async fn with_table(test: &str) -> TestDb {
    let db = database(file!(), test).await;
    run(&db.pool(1), "CREATE TABLE notes (text VARCHAR(20))").await;
    db
}
