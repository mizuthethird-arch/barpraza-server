use std::error::Error;
use std::iter;

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

/// Every error code that the server sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorCode {
    BadRequest,
    Csrf,
    DeviceNotRemembered,
    DeviceRevoked,
    Forbidden,
    IdempotencyKeyReused,
    Internal,
    InvalidCode,
    InvalidCredentials,
    InvalidLink,
    LinkExpired,
    Locked,
    NoPanelAccess,
    NotFound,
    PayloadTooLarge,
    PinNotSet,
    PinSessionNotAllowed,
    RateLimited,
    RefreshReuse,
    SessionExpired,
    ValidationError,
    WeakPassword,
    WeakPin,
    WrongPin,
}

/// The list of all codes.
pub const ERROR_CODES: &[ErrorCode] = &[
    ErrorCode::BadRequest,
    ErrorCode::Csrf,
    ErrorCode::DeviceNotRemembered,
    ErrorCode::DeviceRevoked,
    ErrorCode::Forbidden,
    ErrorCode::IdempotencyKeyReused,
    ErrorCode::Internal,
    ErrorCode::InvalidCode,
    ErrorCode::InvalidCredentials,
    ErrorCode::InvalidLink,
    ErrorCode::LinkExpired,
    ErrorCode::Locked,
    ErrorCode::NoPanelAccess,
    ErrorCode::NotFound,
    ErrorCode::PayloadTooLarge,
    ErrorCode::PinNotSet,
    ErrorCode::PinSessionNotAllowed,
    ErrorCode::RateLimited,
    ErrorCode::RefreshReuse,
    ErrorCode::SessionExpired,
    ErrorCode::ValidationError,
    ErrorCode::WeakPassword,
    ErrorCode::WeakPin,
    ErrorCode::WrongPin,
];

impl ErrorCode {
    /// The code as the client reads it, for example `not_found`.
    pub fn as_str(self) -> &'static str {
        self.name_and_status().0
    }

    fn name_and_status(self) -> (&'static str, StatusCode) {
        use StatusCode as Status;

        match self {
            Self::BadRequest => ("bad_request", Status::BAD_REQUEST),
            Self::Csrf => ("csrf", Status::FORBIDDEN),
            Self::DeviceNotRemembered => ("device_not_remembered", Status::FORBIDDEN),
            Self::DeviceRevoked => ("device_revoked", Status::FORBIDDEN),
            Self::Forbidden => ("forbidden", Status::FORBIDDEN),
            Self::IdempotencyKeyReused => ("idempotency_key_reused", Status::UNPROCESSABLE_ENTITY),
            Self::Internal => ("internal", Status::INTERNAL_SERVER_ERROR),
            Self::InvalidCode => ("invalid_code", Status::BAD_REQUEST),
            Self::InvalidCredentials => ("invalid_credentials", Status::UNAUTHORIZED),
            Self::InvalidLink => ("invalid_link", Status::BAD_REQUEST),
            Self::LinkExpired => ("link_expired", Status::GONE),
            Self::Locked => ("locked", Status::LOCKED),
            Self::NoPanelAccess => ("no_panel_access", Status::FORBIDDEN),
            Self::NotFound => ("not_found", Status::NOT_FOUND),
            Self::PayloadTooLarge => ("payload_too_large", Status::PAYLOAD_TOO_LARGE),
            Self::PinNotSet => ("pin_not_set", Status::NOT_FOUND),
            Self::PinSessionNotAllowed => ("pin_session_not_allowed", Status::FORBIDDEN),
            Self::RateLimited => ("rate_limited", Status::TOO_MANY_REQUESTS),
            Self::RefreshReuse => ("refresh_reuse", Status::UNAUTHORIZED),
            Self::SessionExpired => ("session_expired", Status::UNAUTHORIZED),
            Self::ValidationError => ("validation_error", Status::BAD_REQUEST),
            Self::WeakPassword => ("weak_password", Status::UNPROCESSABLE_ENTITY),
            Self::WeakPin => ("weak_pin", Status::UNPROCESSABLE_ENTITY),
            Self::WrongPin => ("wrong_pin", Status::UNAUTHORIZED),
        }
    }
}

/// An error that becomes an answer. The code picks the status; the client reads the message.
#[derive(Debug)]
pub struct AppError {
    pub code: ErrorCode,
    pub message: String,
    /// What went wrong inside the server. Only the log gets it.
    cause: Option<Box<dyn Error + Send + Sync>>,
}

impl AppError {
    /// An error that a route gives on purpose.
    pub fn new(code: ErrorCode, message: &str) -> Self {
        Self {
            code,
            message: message.to_string(),
            cause: None,
        }
    }

    /// Any other error: the client reads only `internal`, the log gets the cause.
    pub fn internal(cause: Box<dyn Error + Send + Sync>) -> Self {
        Self {
            cause: Some(cause),
            ..Self::new(ErrorCode::Internal, "Internal server error")
        }
    }

    fn log(&self) {
        let cause = match &self.cause {
            Some(cause) => cause_chain(cause.as_ref()),
            None => self.message.clone(),
        };
        // The rules that hide a secret end at a real line break, and a password from a file often
        // has one. So these signs are written out, as a debug text does it: a form feed is `\u{c}`,
        // because the rules would read the `f` of `\f` as the first letter of the next name.
        let cause = cause
            .replace('\n', "\\n")
            .replace('\r', "\\r")
            .replace('\t', "\\t")
            .replace('\u{c}', "\\u{c}");
        // A plain field: the JSON line escapes line breaks, so one error stays on one line.
        tracing::error!(cause, "unhandled request error");
    }
}

/// The error and every error behind it, for example `query failed: connection lost`.
fn cause_chain(error: &dyn Error) -> String {
    let texts: Vec<String> = iter::successors(Some(error), |error| (*error).source())
        .map(ToString::to_string)
        .collect();
    texts.join(": ")
}

impl From<JsonRejection> for AppError {
    fn from(rejection: JsonRejection) -> Self {
        if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
            Self::new(ErrorCode::PayloadTooLarge, "Request body too large")
        } else {
            Self::new(ErrorCode::BadRequest, "Malformed request")
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (name, status) = self.code.name_and_status();
        if status.is_server_error() {
            self.log();
        }
        let body = json!({ "error": { "code": name, "message": self.message } });
        (status, Json(body)).into_response()
    }
}

/// The answer for a path that no route knows.
pub async fn not_found_handler() -> AppError {
    AppError::new(ErrorCode::NotFound, "Route not found")
}
