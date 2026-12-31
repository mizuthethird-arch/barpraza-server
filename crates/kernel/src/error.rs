use std::error::Error;

use axum::extract::rejection::JsonRejection;
use axum::response::{IntoResponse, Response};

/// Every error code that the server sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorCode {
    Forbidden,
    NotFound,
}

/// The list of all codes.
pub const ERROR_CODES: &[ErrorCode] = &[];

impl ErrorCode {
    /// The code as the client reads it, for example `not_found`.
    pub fn as_str(self) -> &'static str {
        todo!()
    }
}

/// An error that becomes an answer. The code picks the status; the client reads the message.
#[derive(Debug)]
pub struct AppError {
    pub code: ErrorCode,
    pub message: String,
}

impl AppError {
    /// An error that a route gives on purpose.
    pub fn new(_code: ErrorCode, _message: &str) -> Self {
        todo!()
    }

    /// Any other error: the client reads only `internal`, the log gets the cause.
    pub fn internal(_cause: Box<dyn Error + Send + Sync>) -> Self {
        todo!()
    }
}

impl From<JsonRejection> for AppError {
    fn from(_rejection: JsonRejection) -> Self {
        todo!()
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        todo!()
    }
}

/// The answer for a path that no route knows.
pub async fn not_found_handler() -> AppError {
    todo!()
}
