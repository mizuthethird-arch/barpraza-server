use std::pin::Pin;
use std::time::Duration;

use sqlx::Transaction;
use sqlx::mysql::{MySql, MySqlConnectOptions, MySqlPool, MySqlPoolOptions};

use crate::config::BaseConfig;
use crate::error::{AppError, ErrorCode};

/// The connections of one module.
pub type DbPool = MySqlPool;

/// Work on the database, boxed so that it also runs in a spawned task and in a handler.
pub type DbFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, AppError>> + Send + 'a>>;

/// The pool of a module. It opens no connection by itself.
pub fn create_pool(_config: &BaseConfig) -> DbPool {
    // Not built yet: a pool that reaches nothing.
    MySqlPoolOptions::new()
        .acquire_timeout(Duration::from_millis(1))
        .connect_lazy_with(MySqlConnectOptions::new().port(1))
}

/// True when the database answers.
pub async fn ping(pool: &DbPool) -> bool {
    // Not built yet: always the wrong answer.
    pool.is_closed()
}

/// Runs `work` in one transaction: all of it is kept, or nothing.
/// The first error is the answer, also when the rollback fails too.
///
/// `work` may borrow values that live for `'a`. `&mut **transaction` is the connection.
pub async fn with_transaction<'a, T>(
    _pool: &DbPool,
    _work: impl for<'c> FnOnce(&'c mut Transaction<'a, MySql>) -> DbFuture<'c, T> + Send,
) -> Result<T, AppError> {
    Err(AppError::new(ErrorCode::BadRequest, "not built yet"))
}
