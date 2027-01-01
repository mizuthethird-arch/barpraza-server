//! A unit of work that breaks off, and the places that a module calls it from.

use std::future::pending;

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{Request, StatusCode};
use axum::routing::post;
use kernel::db::{DbPool, with_transaction};
use kernel::error::{AppError, ErrorCode};
use sqlx::mysql::{MySqlConnection, MySqlPool};
use tokio::sync::Notify;
use tower::ServiceExt;

use crate::common::{TestDb, cut, database, run, texts};

#[tokio::test]
async fn a_panic_rolls_back() {
    let (db, pool) = with_table("a_panic_rolls_back").await;

    let task_pool = pool.clone();
    let task = tokio::spawn(async move {
        with_transaction(&task_pool, |transaction| {
            Box::pin(async move {
                insert(transaction, "lost").await?;
                panic!("the work breaks");
                #[expect(unreachable_code)]
                Ok(())
            })
        })
        .await
    });

    let end = task.await.expect_err("the panic goes on to the caller");
    assert!(end.is_panic());
    assert_clean(&db, &pool).await;
}

#[tokio::test]
async fn a_dropped_future_rolls_back() {
    let (db, pool) = with_table("a_dropped_future_rolls_back").await;
    let inserted = &Notify::new();

    let work = with_transaction(&pool, |transaction| {
        Box::pin(async move {
            insert(transaction, "lost").await?;
            inserted.notify_one();
            pending::<Result<(), AppError>>().await
        })
    });
    tokio::select! {
        result = work => panic!("the work never ends: {result:?}"),
        () = inserted.notified() => {}
    }

    assert_clean(&db, &pool).await;
}

/// The answer of the running statement comes later. It must not be read as the next answer.
#[tokio::test]
async fn a_future_dropped_in_a_statement_rolls_back() {
    let (db, pool) = with_table("a_future_dropped_in_a_statement").await;
    let inserted = &Notify::new();

    let work = with_transaction(&pool, |transaction| {
        Box::pin(async move {
            insert(transaction, "lost").await?;
            inserted.notify_one();
            sqlx::query("SELECT SLEEP(1)")
                .execute(&mut **transaction)
                .await?;
            Ok(())
        })
    });
    let later = async {
        inserted.notified().await;
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    };
    tokio::select! {
        result = work => panic!("the statement still runs: {result:?}"),
        () = later => {}
    }

    assert_clean(&db, &pool).await;
}

#[tokio::test]
async fn the_first_error_is_the_answer_when_the_rollback_fails_too() {
    let (db, pool) = with_table("the_first_error_is_the_answer").await;
    let other = &db.pool(1);

    let error = with_transaction(&pool, |transaction| {
        Box::pin(async move {
            insert(transaction, "lost").await?;
            cut(transaction, other).await;
            Err::<(), _>(AppError::new(ErrorCode::SplitOpen, "first"))
        })
    })
    .await
    .expect_err("the work failed");

    assert_eq!(error.code, ErrorCode::SplitOpen);
    assert_clean(&db, &pool).await;
}

/// Nobody knows then whether the work was saved, so it must not look like a success.
#[tokio::test]
async fn a_connection_lost_at_the_commit_is_unavailable() {
    let (db, pool) = with_table("lost_at_the_commit").await;
    let other = &db.pool(1);

    let error = with_transaction(&pool, |transaction| {
        Box::pin(async move {
            insert(transaction, "lost").await?;
            cut(transaction, other).await;
            Ok(())
        })
    })
    .await
    .expect_err("the commit has no connection");

    assert_eq!(error.code, ErrorCode::Unavailable, "{error:?}");
    assert_clean(&db, &pool).await;
}

#[tokio::test]
async fn it_works_in_a_spawned_task() {
    let (_db, pool) = with_table("it_works_in_a_spawned_task").await;

    let task_pool = pool.clone();
    let task = tokio::spawn(async move {
        let notes = &["one".to_string(), "two".to_string()];
        with_transaction(&task_pool, |transaction| {
            Box::pin(async move {
                for note in notes {
                    insert(transaction, note).await?;
                }
                Ok(notes.len())
            })
        })
        .await
    });

    let count = task.await.expect("no panic").expect("the work is done");
    assert_eq!(count, 2);
    let notes = texts(&pool, "SELECT text FROM notes ORDER BY text").await;
    assert_eq!(notes, ["one", "two"]);
}

#[tokio::test]
async fn it_works_in_a_handler_with_borrowed_values() {
    let (_db, pool) = with_table("it_works_in_a_handler").await;
    let app = Router::new()
        .route("/notes/{text}", post(add_note))
        .with_state(pool.clone());

    let request = Request::post("/notes/hello")
        .body(Body::empty())
        .expect("a request");
    let response = app.oneshot(request).await.expect("an answer");

    assert_eq!(response.status(), StatusCode::CREATED);
    assert_eq!(texts(&pool, "SELECT text FROM notes").await, ["hello"]);
}

async fn add_note(
    State(pool): State<DbPool>,
    Path(text): Path<String>,
) -> Result<StatusCode, AppError> {
    let note = &text;
    with_transaction(&pool, |transaction| {
        Box::pin(async move {
            insert(transaction, note).await?;
            insert(transaction, note).await.expect_err("a double key");
            Ok(())
        })
    })
    .await?;
    Ok(StatusCode::CREATED)
}

async fn insert(connection: &mut MySqlConnection, text: &str) -> Result<(), AppError> {
    sqlx::query("INSERT INTO notes VALUES (?)")
        .bind(text)
        .execute(connection)
        .await?;
    Ok(())
}

/// A table for notes and a pool of one connection, so the next caller gets the same one.
async fn with_table(test: &str) -> (TestDb, MySqlPool) {
    let db = database(file!(), test).await;
    let pool = db.pool(1);
    run(&pool, "CREATE TABLE notes (text VARCHAR(20) PRIMARY KEY)").await;
    (db, pool)
}

/// Nothing of the lost work is there, and the next caller of the pool is in no transaction:
/// others see what it writes.
async fn assert_clean(db: &TestDb, pool: &MySqlPool) {
    run(pool, "INSERT INTO notes VALUES ('later')").await;
    let seen_by_others = texts(&db.pool(1), "SELECT text FROM notes").await;
    assert_eq!(seen_by_others, ["later"]);
}
