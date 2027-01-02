//! A lock for work that only one server may do.

use tokio::time::timeout;

use super::DATABASE_LIMIT;
use crate::db::DbPool;
use crate::error::AppError;

/// Runs `work` while this server has the lock `name`. None when another caller has it: nobody waits
/// for it.
///
/// The lock belongs to the whole MySQL server and not to a schema, so the name starts with the name
/// of the module, such as `ordering.close`. MySQL takes at most 64 characters.
///
/// `work` does not get the connection of the lock, so the pool needs two. It opens its transactions
/// itself and ends them before it returns: then the next one with the lock sees all of it.
///
/// The lock ends with its connection. When that dies, MySQL frees the lock as soon as it notices, and
/// another server can take it. `work` goes on without it, and nobody tells it.
///
/// A caller that panics or is dropped leaves the release to `clean_up` of the pool.
pub async fn with_lock<T>(
    pool: &DbPool,
    name: &str,
    work: impl Future<Output = Result<T, AppError>>,
) -> Result<Option<T>, AppError> {
    let mut connection = pool.acquire().await?;
    let answer: Option<i64> = sqlx::query_scalar("SELECT GET_LOCK(?, 0)")
        .bind(name)
        .fetch_one(&mut *connection)
        .await?;
    match answer {
        Some(1) => {}
        Some(_) => return Ok(None),
        // MySQL could not say who has it.
        None => return Err(AppError::internal("GET_LOCK failed".into())),
    }

    let result = work.await;
    let release = sqlx::query("SELECT RELEASE_LOCK(?)")
        .bind(name)
        .execute(&mut *connection);
    // An error changes nothing for the caller, because the work is done. `clean_up` frees the lock
    // then, or the connection is closed, and that frees it too.
    let _ = timeout(DATABASE_LIMIT, release).await;
    result.map(Some)
}
