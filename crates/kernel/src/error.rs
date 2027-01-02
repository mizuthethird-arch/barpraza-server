use std::error::Error;
use std::fmt;
use std::iter;

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::http::StatusCode;
use axum::http::header::RETRY_AFTER;
use axum::response::{IntoResponse, Response};
use contracts::ports::PortError;
use serde_json::json;
use sqlx::mysql::MySqlDatabaseError;

/// The text of every 500 of an `AppError`. What went wrong stands in the log.
const INTERNAL_TEXT: &str = "Internal server error";

/// Every code that an `AppError` can have. A module sends a code of its own with `http::refuse`.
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
    PinRequired,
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
    ErrorCode::PinRequired,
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
            Self::PinRequired => ("pin_required", Status::FORBIDDEN),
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

/// An error that becomes an answer. The code picks the status; the client reads the message, but
/// for `Internal` a fixed text.
#[derive(Debug)]
pub struct AppError {
    pub code: ErrorCode,
    pub message: String,
    /// What went wrong inside the server. Only the log gets it.
    cause: Option<Box<dyn Error + Send + Sync>>,
    /// Seconds for the header `Retry-After`.
    retry_after: Option<u32>,
}

impl AppError {
    /// An error that a route gives on purpose.
    pub fn new(code: ErrorCode, message: &str) -> Self {
        Self {
            code,
            message: message.to_string(),
            cause: None,
            retry_after: None,
        }
    }

    /// Any other error: the client reads only `internal`, the log gets the cause.
    pub fn internal(cause: Box<dyn Error + Send + Sync>) -> Self {
        Self {
            cause: Some(cause),
            ..Self::new(ErrorCode::Internal, INTERNAL_TEXT)
        }
    }

    /// The client may try again after this number of seconds: the header `Retry-After`.
    pub fn retry_after(mut self, seconds: u32) -> Self {
        self.retry_after = Some(seconds);
        self
    }

    /// What went wrong inside the server. For the log and the bus, never for an answer.
    pub fn cause(&self) -> Option<&(dyn Error + 'static)> {
        let cause = self.cause.as_deref()?;
        Some(cause)
    }

    /// The code of MySQL when the database gave this error, for example 1062 for a double key.
    pub fn mysql_code(&self) -> Option<u16> {
        let cause = self.cause.as_ref()?.downcast_ref::<DatabaseCause>()?;
        cause.mysql_code
    }

    /// For the log: the cause with every error behind it, or the message when there is none.
    pub(crate) fn cause_text(&self) -> String {
        match &self.cause {
            Some(cause) => cause_chain(cause.as_ref()),
            None => self.message.clone(),
        }
    }

    fn log(&self) {
        let cause = self.cause_text();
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

/// An error of the database without the text of MySQL or sqlx: that can hold values of a row.
#[derive(Debug)]
struct DatabaseCause {
    mysql_code: Option<u16>,
    /// `mysql <code>`, or `database: ` and what happened.
    text: String,
}

impl fmt::Display for DatabaseCause {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.text)
    }
}

// It has no `source()`: the log would write the text of the error behind it.
impl Error for DatabaseCause {}

impl DatabaseCause {
    fn of(error: &sqlx::Error) -> Self {
        if let Some(code) = mysql_code_of(error) {
            return Self {
                mysql_code: Some(code),
                text: format!("mysql {code}"),
            };
        }
        let what = match error {
            sqlx::Error::PoolTimedOut => "pool timed out".to_string(),
            sqlx::Error::PoolClosed => "pool closed".to_string(),
            // The kind is a fixed text, for example `connection reset`.
            sqlx::Error::Io(error) => error.kind().to_string(),
            sqlx::Error::Tls(_) => "TLS failed".to_string(),
            sqlx::Error::RowNotFound => "row not found".to_string(),
            sqlx::Error::Encode(_) => "a value cannot be written".to_string(),
            sqlx::Error::Decode(_) | sqlx::Error::ColumnDecode { .. } => {
                "a value cannot be read".to_string()
            }
            sqlx::Error::ColumnNotFound(_) => "column not found".to_string(),
            sqlx::Error::Protocol(_) => "unexpected data".to_string(),
            _ => "unknown error".to_string(),
        };
        Self {
            mysql_code: None,
            text: format!("database: {what}"),
        }
    }
}

fn mysql_code_of(error: &sqlx::Error) -> Option<u16> {
    let error = error.as_database_error()?;
    let error = error.try_downcast_ref::<MySqlDatabaseError>()?;
    Some(error.number())
}

/// The database is lost, full or going down, or a lock was not free: a later try can work.
fn is_unavailable(error: &sqlx::Error) -> bool {
    match error {
        sqlx::Error::Io(_) | sqlx::Error::PoolTimedOut | sqlx::Error::PoolClosed => true,
        // Too many connections (1040, 1203, 1226 for one user), shutdown (1053), wait for a lock
        // (1205), deadlock (1213), closed because it was idle (4031).
        _ => matches!(
            mysql_code_of(error),
            Some(1040 | 1053 | 1203 | 1205 | 1213 | 1226 | 4031)
        ),
    }
}

/// Keeps the code of MySQL and drops its text, which can hold values of a row.
impl From<sqlx::Error> for AppError {
    fn from(error: sqlx::Error) -> Self {
        let cause = Box::new(DatabaseCause::of(&error));
        if is_unavailable(&error) {
            Self {
                cause: Some(cause),
                ..Self::new(ErrorCode::Unavailable, "Service unavailable")
            }
        } else {
            Self::internal(cause)
        }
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
        let message = match self.code {
            ErrorCode::Internal => INTERNAL_TEXT,
            _ => &self.message,
        };
        let body = json!({ "error": { "code": name, "message": message } });
        let mut answer = (status, Json(body)).into_response();
        if let Some(seconds) = self.retry_after {
            answer.headers_mut().insert(RETRY_AFTER, seconds.into());
        }
        answer
    }
}

/// The answer for a path that no route knows.
pub async fn not_found_handler() -> AppError {
    AppError::new(ErrorCode::NotFound, "Route not found")
}
