//! A repeated request with the same `Idempotency-Key` gets the stored answer and changes nothing.

use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::db::{DbFuture, DbPool, Tx};
use crate::error::AppError;

/// An answer that is stored with its key.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    pub status: u16,
    pub body: Value,
}

impl IntoResponse for Answer {
    fn into_response(self) -> Response {
        not_built().into_response()
    }
}

/// None when the header is missing, stands there twice or is not visible ASCII.
pub fn idempotency_key(headers: &HeaderMap) -> Option<&str> {
    let _ = headers;
    None
}

pub fn check_key(key: Option<&str>) -> Result<&str, AppError> {
    let _ = key;
    Err(not_built())
}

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
    let _ = (pool, scope, key, body, work);
    Err(not_built())
}

fn not_built() -> AppError {
    AppError::internal("not built".into())
}
