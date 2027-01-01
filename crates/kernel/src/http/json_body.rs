//! The JSON body of a request, by the rules of express.json.

use axum::extract::FromRequestParts;
use axum::http::Extensions;
use axum::http::request::Parts;
use serde::de::DeserializeOwned;

use crate::error::AppError;

/// The JSON body as a `T`. None without a body or with another content type.
pub struct JsonBody<T>(pub Option<T>);

impl<T, S> FromRequestParts<S> for JsonBody<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request_parts(_parts: &mut Parts, _state: &S) -> Result<Self, AppError> {
        Ok(Self(None))
    }
}

/// The exact text of the JSON body, for the signature of a webhook. Empty without a JSON body.
pub fn raw_body(_extensions: &Extensions) -> &str {
    "not built"
}
