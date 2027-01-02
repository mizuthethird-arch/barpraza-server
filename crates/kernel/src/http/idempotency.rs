//! A repeated request with the same `Idempotency-Key` gets the stored answer and changes nothing.

use std::sync::Mutex;

use axum::Json;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::Row;
use sqlx::types::Json as JsonColumn;

use super::deadlock::retry;
use super::hash_of;
use crate::db::{BEGIN, DbFuture, DbPool, Tx, begin, end};
use crate::error::{AppError, ErrorCode};
use crate::limits::{Busy, busy_after_lock_timeout};
use crate::workers::lock;

/// The columns `key` and `scope` hold so many characters.
const MAX_LENGTH: usize = 100;

/// An answer that is stored with its key.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    pub status: u16,
    pub body: Value,
}

impl IntoResponse for Answer {
    fn into_response(self) -> Response {
        match StatusCode::from_u16(self.status) {
            // HTTP allows no body here.
            Ok(StatusCode::NO_CONTENT) => StatusCode::NO_CONTENT.into_response(),
            Ok(status) => (status, Json(self.body)).into_response(),
            Err(_) => {
                AppError::internal("the status of an answer is invalid".into()).into_response()
            }
        }
    }
}

/// None when the header is missing, stands there twice or is not visible ASCII.
pub fn idempotency_key(headers: &HeaderMap) -> Option<&str> {
    let mut values = headers.get_all("idempotency-key").iter();
    match (values.next(), values.next()) {
        (Some(value), None) => value.to_str().ok(),
        _ => None,
    }
}

/// The key, when it has 1 to 100 characters. `idempotent` checks it too; a route that refuses a
/// missing key before it looks at its body calls this first.
pub fn check_key(key: Option<&str>) -> Result<&str, AppError> {
    key.filter(|key| fits_its_column(key)).ok_or_else(|| {
        let text = "Idempotency-Key header is required (1 to 100 characters)";
        AppError::new(ErrorCode::BadRequest, text)
    })
}

fn fits_its_column(text: &str) -> bool {
    (1..=MAX_LENGTH).contains(&text.chars().count())
}

/// Runs `work` once for each key and keeps its answer for 24 h. The same call again gets that answer
/// and runs nothing. A call at the same moment waits for the first one, up to 50 s, and holds a
/// connection meanwhile. Another body with the same key is 422. `work` that fails leaves no key.
///
/// `scope` names the route. Who calls and what the call is about belong to `scope` or to `body`, also
/// an id that stands in the path only: otherwise another person or another thing gets this answer.
///
/// No secret belongs in an `Answer`: it stays in the table for these 24 h and longer, until a
/// clean-up deletes it.
///
/// `work` can run again after a deadlock, when MySQL has taken back what it wrote. So it changes
/// only the database, through its `Tx`, and a call to a provider stands outside. It passes on every
/// error of the database, as in `with_transaction`.
pub async fn idempotent<'a, W>(
    pool: &DbPool,
    scope: &str,
    key: Option<&str>,
    body: &impl Serialize,
    work: W,
) -> Result<Answer, AppError>
where
    W: for<'c> FnMut(&'c mut Tx<'a>) -> DbFuture<'c, Answer> + Send,
{
    let key = check_key(key)?;
    // INSERT IGNORE would cut a longer one, and two people could share a key.
    if !fits_its_column(scope) {
        return Err(AppError::internal(
            "the scope needs 1 to 100 characters".into(),
        ));
    }
    let request_hash = request_hash(scope, key, body)?;
    let call = Call {
        scope,
        key,
        request_hash,
    };
    // Each try needs `work` as `mut`, and a closure cannot lend that to its future. A lock can.
    let work = Mutex::new(work);
    retry(|| try_once(pool, &call, &work))
        .await
        .map_err(busy_after_lock_timeout)
}

/// MySQL takes `K1` and `k1` as one key. The hash holds scope and key too, so the second one is
/// another request and does not get the answer of the first.
fn request_hash(scope: &str, key: &str, body: &impl Serialize) -> Result<String, AppError> {
    // A `Value` sorts its keys: the order of a map does not matter. The text of the error can hold
    // a part of the body, so it is dropped.
    let body = serde_json::to_value(body)
        .map_err(|_| AppError::internal("the body of a call is no JSON".into()))?;
    let parts = [scope, key, &body.to_string()];
    Ok(hash_of(&parts.map(str::as_bytes)))
}

struct Call<'s> {
    scope: &'s str,
    key: &'s str,
    request_hash: String,
}

/// One whole transaction. It is not `with_transaction`, because its work could not borrow `call`
/// and `work`: these live shorter than `'a`.
async fn try_once<'a, W>(
    pool: &DbPool,
    call: &Call<'_>,
    work: &Mutex<W>,
) -> Result<Answer, AppError>
where
    W: for<'c> FnMut(&'c mut Tx<'a>) -> DbFuture<'c, Answer> + Send,
{
    let mut tx: Tx<'a> = begin(pool, BEGIN).await?;
    let result = stored_or_new_answer(&mut tx, call, work).await;
    end(tx, result).await
}

async fn stored_or_new_answer<'a, W>(
    tx: &mut Tx<'a>,
    call: &Call<'_>,
    work: &Mutex<W>,
) -> Result<Answer, AppError>
where
    W: for<'c> FnMut(&'c mut Tx<'a>) -> DbFuture<'c, Answer> + Send,
{
    // It stands first, because it waits for a call with this key that still runs. A DELETE before it
    // would lock the gap of a new key, and two new keys could end in a deadlock.
    if !call.insert_key(tx).await? {
        if let Some(answer) = call.stored_answer(tx).await? {
            return Ok(answer);
        }
        // Not expected to fail: since the first INSERT and the DELETE, locks keep the key free for
        // this call, also at READ COMMITTED. But without a key the work must not run.
        if !call.insert_key(tx).await? {
            return Err(Busy.into());
        }
    }
    let running = lock(work)(tx);
    let answer = running.await?;
    call.store(tx, &answer).await?;
    Ok(answer)
}

impl Call<'_> {
    /// False when the key is there already.
    async fn insert_key(&self, tx: &mut Tx<'_>) -> Result<bool, AppError> {
        let insert = sqlx::query(
            "INSERT IGNORE INTO idempotency_keys (`key`, scope, request_hash, expires_at)
             VALUES (?, ?, ?, DATE_ADD(NOW(3), INTERVAL 24 HOUR))",
        )
        .bind(self.key)
        .bind(self.scope)
        .bind(&self.request_hash);
        Ok(insert.execute(&mut **tx).await?.rows_affected() == 1)
    }

    /// The answer of the first call. None when the key has expired: it is deleted here. A missing
    /// row is not expected, because the lock of the refused INSERT keeps it there.
    async fn stored_answer(&self, tx: &mut Tx<'_>) -> Result<Option<Answer>, AppError> {
        // FOR SHARE, and not a plain SELECT: at REPEATABLE READ the first plain SELECT fixes what all
        // later ones of this transaction see. After an expired key `work` runs in it, and would
        // decide by rows that others have changed meanwhile.
        let row = sqlx::query(
            "SELECT request_hash, response, expires_at <= NOW(3) AS has_expired
             FROM idempotency_keys WHERE `key` = ? AND scope = ? FOR SHARE",
        )
        .bind(self.key)
        .bind(self.scope)
        .fetch_optional(&mut **tx)
        .await?;
        let Some(row) = row else { return Ok(None) };

        if row.try_get("has_expired")? {
            self.delete(tx).await?;
            return Ok(None);
        }
        let stored_hash: String = row.try_get("request_hash")?;
        if stored_hash != self.request_hash {
            let text = "This Idempotency-Key was used with a different request";
            return Err(AppError::new(ErrorCode::IdempotencyKeyReused, text));
        }
        let JsonColumn(answer) = row.try_get("response")?;
        Ok(Some(answer))
    }

    async fn delete(&self, tx: &mut Tx<'_>) -> Result<(), AppError> {
        sqlx::query("DELETE FROM idempotency_keys WHERE `key` = ? AND scope = ?")
            .bind(self.key)
            .bind(self.scope)
            .execute(&mut **tx)
            .await?;
        Ok(())
    }

    async fn store(&self, tx: &mut Tx<'_>, answer: &Answer) -> Result<(), AppError> {
        sqlx::query("UPDATE idempotency_keys SET response = ? WHERE `key` = ? AND scope = ?")
            .bind(JsonColumn(answer))
            .bind(self.key)
            .bind(self.scope)
            .execute(&mut **tx)
            .await?;
        Ok(())
    }
}
