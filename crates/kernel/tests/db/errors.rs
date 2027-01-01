//! What an error of the database becomes.

use std::error::Error;
use std::io;

use kernel::db::with_transaction;
use kernel::error::{AppError, ErrorCode};
use sqlx::{AssertSqlSafe, raw_sql};

use crate::common::{cut, database, run};

const SECRET: &str = "anna@example.com";

#[tokio::test]
async fn a_double_key_keeps_its_code_and_loses_its_text() {
    let db = database(file!(), "a_double_key").await;
    let pool = db.pool(1);
    run(
        &pool,
        "CREATE TABLE people (email VARCHAR(50) PRIMARY KEY);
         INSERT INTO people VALUES ('anna@example.com')",
    )
    .await;

    let error = with_transaction(&pool, |transaction| {
        Box::pin(async move {
            sqlx::query("INSERT INTO people VALUES (?)")
                .bind(SECRET)
                .execute(&mut **transaction)
                .await?;
            Ok(())
        })
    })
    .await
    .expect_err("the key is there already");

    assert_eq!(error.code, ErrorCode::Internal);
    assert_eq!(error.mysql_code(), Some(1062));
    assert_eq!(cause(&error), "mysql 1062");
    assert_no_secret(&error);
}

#[tokio::test]
async fn the_code_of_mysql_decides_what_is_unavailable() {
    let db = database(file!(), "the_code_of_mysql").await;
    let pool = db.pool(1);
    let rows = [
        (1040, ErrorCode::Unavailable),
        (1053, ErrorCode::Unavailable),
        (1203, ErrorCode::Unavailable),
        (1205, ErrorCode::Unavailable),
        (1213, ErrorCode::Unavailable),
        (1226, ErrorCode::Unavailable),
        (4031, ErrorCode::Unavailable),
        (1064, ErrorCode::Internal),
        (1146, ErrorCode::Internal),
    ];

    let mut faults = Vec::new();
    for (number, code) in rows {
        let statement = format!(
            "SIGNAL SQLSTATE 'HY000' SET MYSQL_ERRNO = {number}, MESSAGE_TEXT = '{SECRET}'"
        );
        let result = raw_sql(AssertSqlSafe(statement)).execute(&pool).await;
        let error = AppError::from(result.expect_err("the statement fails"));
        if error.mysql_code() != Some(number) || error.code != code {
            faults.push(format!("{number}: {error:?}"));
            continue;
        }
        assert_eq!(cause(&error), format!("mysql {number}"));
        assert_no_secret(&error);
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

#[tokio::test]
async fn a_lost_connection_is_unavailable() {
    let db = database(file!(), "a_lost_connection").await;
    let pool = db.pool(1);
    let other = &db.pool(1);

    let error = with_transaction(&pool, |transaction| {
        Box::pin(async move {
            cut(transaction, other).await;
            sqlx::query("SELECT 1").execute(&mut **transaction).await?;
            Ok(())
        })
    })
    .await
    .expect_err("the connection is gone");

    assert_eq!(error.code, ErrorCode::Unavailable, "{error:?}");
}

/// Errors without a code of MySQL. An empty text means: any text without the secret.
#[test]
fn errors_of_the_library_lose_their_text_too() {
    let reset = io::Error::new(io::ErrorKind::ConnectionReset, SECRET);
    let rows = [
        (
            sqlx::Error::PoolTimedOut,
            ErrorCode::Unavailable,
            "database: pool timed out",
        ),
        // The pool closes when the server goes down.
        (sqlx::Error::PoolClosed, ErrorCode::Unavailable, ""),
        (sqlx::Error::Io(reset), ErrorCode::Unavailable, ""),
        (sqlx::Error::RowNotFound, ErrorCode::Internal, ""),
        (sqlx::Error::Decode(SECRET.into()), ErrorCode::Internal, ""),
        (sqlx::Error::Encode(SECRET.into()), ErrorCode::Internal, ""),
        (
            sqlx::Error::Protocol(SECRET.to_string()),
            ErrorCode::Internal,
            "",
        ),
    ];

    for (error, code, text) in rows {
        let what = error.to_string();
        let error = AppError::from(error);
        assert_eq!(error.code, code, "{what}");
        assert_eq!(error.mysql_code(), None, "{what}");
        let cause = cause(&error);
        assert!(cause.starts_with("database: "), "{what}: {cause}");
        assert!(text.is_empty() || cause == text, "{what}: {cause}");
        assert_no_secret(&error);
    }
}

fn cause(error: &AppError) -> String {
    let cause = error.cause().expect("the log gets a cause");
    cause.to_string()
}

/// Neither the log nor the client gets the text of the database.
fn assert_no_secret(error: &AppError) {
    let shown = format!("{error:?} {}", cause(error));
    assert!(!shown.contains(SECRET), "{shown}");
    let source = error.cause().and_then(Error::source);
    assert!(source.is_none(), "the log would write it: {source:?}");

    let message = match error.code {
        ErrorCode::Internal => "Internal server error",
        // One text for all of them.
        _ => &AppError::from(sqlx::Error::PoolTimedOut).message,
    };
    assert_eq!(error.message, message);
    let has_code = message.contains(|letter: char| letter.is_ascii_digit());
    assert!(!has_code, "the client reads a code: {message}");
}
