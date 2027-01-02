//! The JSON body of a request, by the rules of express.json.

use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, FromRequest, FromRequestParts, Request};
use axum::http::header::{CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE};
use axum::http::request::Parts;
use axum::http::{Extensions, HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use tokio::time::timeout;

use crate::error::{AppError, ErrorCode};

const MAX_BYTES: usize = 102_400;
/// How long a caller may take to send its whole JSON body.
const MAX_TIME: Duration = Duration::from_secs(30);

/// The JSON body as a `T`. None without a body or with another content type.
pub struct JsonBody<T>(pub Option<T>);

/// What `read_json_body` leaves in the extensions of the request.
struct ReadBody {
    text: String,
    value: Value,
}

impl<T, S> FromRequestParts<S> for JsonBody<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, AppError> {
        let Some(body) = parts.extensions.get::<Arc<ReadBody>>() else {
            return Ok(Self(None));
        };
        // The text of serde can hold what the caller sent, so it is dropped.
        let value = T::deserialize(&body.value)
            .map_err(|_| AppError::new(ErrorCode::ValidationError, "Invalid request body"))?;
        Ok(Self(Some(value)))
    }
}

/// The exact text of the JSON body, for the signature of a webhook. Empty without a JSON body.
pub fn raw_body(extensions: &Extensions) -> &str {
    extensions
        .get::<Arc<ReadBody>>()
        .map_or("", |body| &body.text)
}

/// The layer that reads a JSON body before the routes and their guards. A body of another type
/// goes on untouched.
pub(super) async fn read_json_body(request: Request, next: Next) -> Result<Response, AppError> {
    let Some(parameters) = json_parameters(request.headers()) else {
        return Ok(next.run(request).await);
    };
    let is_utf_8 = is_utf_8(parameters);

    let (mut parts, body) = request.into_parts();
    let bytes = read_bytes(body).await?;
    if !bytes.is_empty() || parts.headers.contains_key(CONTENT_LENGTH) {
        if !is_utf_8 || is_compressed(&parts.headers) {
            return Err(malformed());
        }
        let body = parse(&bytes).ok_or_else(malformed)?;
        parts.extensions.insert(Arc::new(body));
    }
    // The bytes go on too, for a route that takes the body by itself.
    let request = Request::from_parts(parts, Body::from(bytes));
    Ok(next.run(request).await)
}

/// What stands behind `application/json` in the content type. None for another type.
fn json_parameters(headers: &HeaderMap) -> Option<&str> {
    let content_type = headers.get(CONTENT_TYPE)?.to_str().ok()?;
    let (name, parameters) = content_type.split_once(';').unwrap_or((content_type, ""));
    let is_json = name.trim().eq_ignore_ascii_case("application/json");
    is_json.then_some(parameters)
}

/// True without a charset.
fn is_utf_8(parameters: &str) -> bool {
    parameters
        .split(';')
        .filter_map(|parameter| parameter.split_once('='))
        .filter(|(name, _)| name.trim().eq_ignore_ascii_case("charset"))
        .all(|(_, charset)| {
            let charset = charset.trim().trim_matches('"');
            charset.eq_ignore_ascii_case("utf-8")
        })
}

/// A compressed body is refused and not unpacked: a small one could become a large one.
fn is_compressed(headers: &HeaderMap) -> bool {
    headers
        .get_all(CONTENT_ENCODING)
        .iter()
        .any(|encoding| !encoding.as_bytes().eq_ignore_ascii_case(b"identity"))
}

/// Stops as soon as the body is over the limit.
async fn read_bytes(body: Body) -> Result<Bytes, AppError> {
    let mut request = Request::new(body);
    DefaultBodyLimit::max(MAX_BYTES).apply(&mut request);
    match timeout(MAX_TIME, Bytes::from_request(request, &())).await {
        Ok(Ok(bytes)) => Ok(bytes),
        Ok(Err(error)) if error.status() == StatusCode::PAYLOAD_TOO_LARGE => Err(AppError::new(
            ErrorCode::PayloadTooLarge,
            "Request body too large",
        )),
        // The caller hung up or was too slow.
        Ok(Err(_)) | Err(_) => Err(malformed()),
    }
}

/// None for broken JSON, and for a bare text, number, boolean or null. Nothing is an empty object.
fn parse(bytes: &[u8]) -> Option<ReadBody> {
    let text = String::from_utf8(bytes.to_vec()).ok()?;
    let value = if text.is_empty() {
        Value::Object(Map::new())
    } else {
        serde_json::from_str(&text).ok()?
    };
    let is_body = value.is_object() || value.is_array();
    is_body.then_some(ReadBody { text, value })
}

fn malformed() -> AppError {
    AppError::new(ErrorCode::BadRequest, "Malformed request")
}
