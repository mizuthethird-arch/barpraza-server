use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

/// An answer `{ "error": { "code", "message" } }` with a code that only one module has. A code that
/// more than one needs belongs in `ErrorCode`.
pub fn refuse(status: StatusCode, code: &str, message: &str) -> Response {
    // Not built yet.
    let _ = (status, code, message);
    StatusCode::NOT_IMPLEMENTED.into_response()
}
