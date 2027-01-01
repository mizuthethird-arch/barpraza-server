//! Only one runner works on a database at a time.

use std::time::{Duration, Instant};

use kernel::migrate::{MigrateError, migrate_down, run_migrations};
use sqlx::mysql::{MySqlConnection, MySqlPool};
use sqlx::raw_sql;

use crate::tools::setup;

/// The name of the lock, as the runner makes it.
const TAKE: &str = "SELECT GET_LOCK(SHA2(CONCAT('migrate ', DATABASE()), 256), 0)";
const RELEASE: &str = "SELECT RELEASE_LOCK(SHA2(CONCAT('migrate ', DATABASE()), 256))";

#[tokio::test]
async fn two_runners_at_the_same_time_apply_each_file_once() {
    let setup = setup(file!(), "two_runners").await;
    setup.write(
        "0001_a.sql",
        "CREATE TABLE a (id INT); SELECT SLEEP(0.3); INSERT INTO a VALUES (1);",
    );
    setup.write("0002_b.sql", "CREATE TABLE b (id INT);");
    let other_server = setup.db.pool(1);

    let (one, two) = tokio::join!(setup.up(), run_migrations(&other_server, &setup.folder));

    let mut applied = [one.expect("one runs"), two.expect("two runs")];
    applied.sort();
    assert!(applied[0].is_empty(), "{applied:?}");
    assert_eq!(applied[1], ["0001_a.sql", "0002_b.sql"]);
}

#[tokio::test]
async fn up_and_down_wait_for_the_lock() {
    let setup = setup(file!(), "up_and_down_wait").await;
    setup.write("0001_a.sql", "CREATE TABLE a (id INT);");
    setup.write("down/0001_a.down.sql", "DROP TABLE a;");
    let mut other = setup.pool.acquire().await.expect("a connection");

    lock(&mut other, TAKE).await;
    let up = run_migrations(&setup.pool, &setup.folder);
    let applied = waits(up, &mut other).await.expect("up runs");
    assert_eq!(applied, ["0001_a.sql"]);

    take_when_free(&mut other).await;
    let down = migrate_down(&setup.pool, 1, &setup.folder);
    let reverted = waits(down, &mut other).await.expect("down runs");
    assert_eq!(reverted, ["0001_a.sql"]);
}

/// MySQL itself counts the time, so no test clock can shorten it.
#[tokio::test]
async fn a_runner_gives_up_after_10_seconds() {
    let setup = setup(file!(), "gives_up_after_10_seconds").await;
    setup.write("0001_a.sql", "CREATE TABLE a (id INT);");
    let mut other = setup.pool.acquire().await.expect("a connection");
    lock(&mut other, TAKE).await;

    let start = Instant::now();
    let error = setup.up().await.expect_err("another runner has the lock");

    assert!(matches!(error, MigrateError::Busy), "{error:?}");
    let text = error.to_string();
    assert!(text.contains("another migration is running"), "{text}");
    let waited = start.elapsed();
    assert!((9..20).contains(&waited.as_secs()), "{waited:?}");
    assert!(setup.tables().await.is_empty());
}

#[tokio::test]
async fn the_lock_is_free_after_a_run_and_after_an_error() {
    let setup = setup(file!(), "free_after_a_run").await;
    setup.write("0001_a.sql", "CREATE TABLE a (id INT);");

    setup.up().await.expect("up runs");
    assert_free(&setup.pool).await;

    setup.write("0002_b.sql", "CREATE TABLE a (id INT);");
    setup.up().await.expect_err("the table is there already");
    assert_free(&setup.pool).await;
}

#[tokio::test]
async fn the_lock_is_free_after_a_dropped_future() {
    let setup = setup(file!(), "free_after_a_dropped_future").await;
    setup.write("0001_a.sql", "CREATE TABLE a (id INT); SELECT SLEEP(2);");

    let cut = tokio::time::timeout(Duration::from_millis(700), setup.up()).await;
    assert!(cut.is_err(), "the run was not over: {cut:?}");
    assert_eq!(setup.tables().await, ["a"], "the run was in the file");

    assert_free(&setup.pool).await;
}

/// Runs `work` while `other` holds the lock: it ends only after the lock is free.
async fn waits<T>(work: impl Future<Output = T>, other: &mut MySqlConnection) -> T {
    tokio::pin!(work);
    let early = tokio::time::timeout(Duration::from_millis(500), &mut work).await;
    assert!(early.is_err(), "the runner does not wait for the lock");
    lock(other, RELEASE).await;
    work.await
}

/// Takes the lock or lets it go. Both answer 1 when it worked.
async fn lock(connection: &mut MySqlConnection, statement: &'static str) {
    assert!(try_lock(connection, statement).await, "{statement}");
}

async fn try_lock(connection: &mut MySqlConnection, statement: &'static str) -> bool {
    let answer: Option<i64> = sqlx::query_scalar(statement)
        .fetch_one(connection)
        .await
        .expect("MySQL answers");
    answer == Some(1)
}

/// The connection of a runner closes a moment after its end.
async fn take_when_free(connection: &mut MySqlConnection) {
    for _ in 0..50 {
        if try_lock(connection, TAKE).await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the lock is still taken after 5 seconds");
}

async fn assert_free(pool: &MySqlPool) {
    let mut connection = pool.acquire().await.expect("a connection");
    take_when_free(&mut connection).await;
    raw_sql(RELEASE)
        .execute(&mut *connection)
        .await
        .expect("the lock is free again");
}
