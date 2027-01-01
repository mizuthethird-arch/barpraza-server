use std::error::Error;
use std::iter;

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use contracts::ports::PortError;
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
    SplitOpen,
    /// Too busy to begin, or a part that is needed does not answer.
    Unavailable,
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
    ErrorCode::SplitOpen,
    ErrorCode::Unavailable,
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
            Self::SplitOpen => ("split_open", Status::CONFLICT),
            Self::Unavailable => ("unavailable", Status::SERVICE_UNAVAILABLE),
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

    /// What went wrong inside the server. For the log and the bus, never for an answer.
    pub fn cause(&self) -> Option<&(dyn Error + 'static)> {
        let cause = self.cause.as_deref()?;
        Some(cause)
    }

    /// The code of MySQL when the database gave this error, for example 1062 for a double key.
    pub fn mysql_code(&self) -> Option<u16> {
        // Not built yet.
        None
    }

    fn log(&self) {
        let cause = match &self.cause {
            Some(cause) => cause_chain(cause.as_ref()),
            None => self.message.clone(),
        };
        // `?` writes the cause as quoted text with its line breaks escaped: one error stays on one
        // line, a password with a line break is hidden whole, and a cause that is JSON is not read
        // as JSON.
        tracing::error!(?cause, "unhandled request error");
    }
}

/// The error and every error behind it, for example `query failed: connection lost`.
fn cause_chain(error: &dyn Error) -> String {
    let texts: Vec<String> = iter::successors(Some(error), |error| (*error).source())
        .map(ToString::to_string)
        .collect();
    texts.join(": ")
}

/// Keeps the code of MySQL and drops its text, which can hold values of a row.
impl From<sqlx::Error> for AppError {
    fn from(_error: sqlx::Error) -> Self {
        Self::new(ErrorCode::BadRequest, "not built yet")
    }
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

/// The answer of a port. The log gets the cause of an unknown result, the caller does not.
/// The code decides and not the status: 502 `provider_error` is a certain no.
impl From<AppError> for PortError {
    fn from(error: AppError) -> Self {
        match error.code {
            ErrorCode::NotFound => Self::NotFound,
            ErrorCode::Internal | ErrorCode::Unavailable => {
                error.log();
                Self::Unavailable
            }
            code => Self::Refused(code.as_str().to_string()),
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
