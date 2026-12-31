//! The error codes and the answers that they become.

use std::error::Error;
use std::io;
use std::sync::{Arc, Mutex};

use axum::body::{Body, to_bytes};
use axum::extract::rejection::JsonRejection;
use axum::extract::{DefaultBodyLimit, Request};
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use kernel::error::{AppError, ERROR_CODES, ErrorCode, not_found_handler};
use serde_json::{Value, json};
use tower::ServiceExt;

const BODY_LIMIT: usize = 100 * 1024;

// ERROR_CODES > are all lowercase snake_case
#[test]
fn error_codes_are_all_lowercase_snake_case() {
    for code in all_codes() {
        let text = code.as_str();
        assert!(is_snake_case(text), "{text}");
    }
}

// ERROR_CODES > include the shared codes
#[test]
fn error_codes_include_the_shared_codes() {
    let codes: Vec<&str> = all_codes().iter().map(|code| code.as_str()).collect();

    let shared = [
        "validation_error",
        "not_found",
        "forbidden",
        "csrf",
        "rate_limited",
        "session_expired",
        "internal",
    ];
    for code in shared {
        assert!(codes.contains(&code), "{code} is not in {codes:?}");
    }
}

// toErrorResponse > maps an AppError to its status and body
#[tokio::test]
async fn toerrorresponse_maps_an_apperror_to_its_status_and_body() {
    let error = AppError::new(ErrorCode::NotFound, "No such order");

    assert_eq!(
        read(error.into_response()).await,
        (404, error_body("not_found", "No such order"))
    );
}

// toErrorResponse > gives every code a status between 400 and 599
#[test]
fn toerrorresponse_gives_every_code_a_status_between_400_and_599() {
    for code in all_codes() {
        let status = AppError::new(*code, "x").into_response().status().as_u16();
        assert!((400..600).contains(&status), "{code:?} has {status}");
    }
}

// toErrorResponse > maps a body parser 413 to payload_too_large
#[tokio::test]
async fn toerrorresponse_maps_a_body_parser_413_to_payload_too_large() {
    let body = json!("x".repeat(BODY_LIMIT)).to_string();

    assert_eq!(
        post_json(body).await,
        (
            413,
            error_body("payload_too_large", "Request body too large")
        )
    );
}

// toErrorResponse > maps a body parser 400 to bad_request
#[tokio::test]
async fn toerrorresponse_maps_a_body_parser_400_to_bad_request() {
    assert_eq!(
        post_json("{\"broken\":".to_string()).await,
        (400, error_body("bad_request", "Malformed request"))
    );
}

// toErrorResponse > hides the details of %s behind internal
// Adapted: null and a plain object are no errors here, so each row is an error with a text.
#[tokio::test]
async fn toerrorresponse_hides_the_details_of_behind_internal() {
    let rows = ["SELECT * FROM users", "text", "", "status: x"];
    for text in rows {
        let error: Box<dyn Error + Send + Sync> = text.into();

        let (status, body) = read(AppError::internal(error).into_response()).await;

        assert_eq!(status, 500, "row {text:?}");
        assert_eq!(
            body,
            error_body("internal", "Internal server error"),
            "row {text:?}"
        );
        // Every text contains the empty one.
        let is_hidden = text.is_empty() || !body.to_string().contains(text);
        assert!(is_hidden, "row {text:?}: {body}");
    }
}

// errorHandler > logs unexpected errors and answers 500
#[test]
fn errorhandler_logs_unexpected_errors_and_answers_500() {
    let (response, log_lines) =
        with_log_lines(|| AppError::internal("boom".into()).into_response());

    assert_eq!(log_lines.len(), 1, "{log_lines:?}");
    assert!(log_lines[0].contains("ERROR"), "{log_lines:?}");
    assert!(log_lines[0].contains("boom"), "{log_lines:?}");
    assert_eq!(response.status(), 500);
}

// errorHandler > does not log expected errors
#[tokio::test]
async fn errorhandler_does_not_log_expected_errors() {
    let (response, log_lines) =
        with_log_lines(|| AppError::new(ErrorCode::Forbidden, "No").into_response());

    assert!(log_lines.is_empty(), "{log_lines:?}");
    assert_eq!(read(response).await, (403, error_body("forbidden", "No")));
}

// notFoundHandler > answers 404 not_found
#[tokio::test]
async fn notfoundhandler_answers_404_not_found() {
    let response = not_found_handler().await.into_response();

    assert_eq!(
        read(response).await,
        (404, error_body("not_found", "Route not found"))
    );
}

// the table of all codes: none is missing, none is extra
#[test]
fn every_code_has_its_status() {
    let expected = [
        ("bad_request", 400),
        ("csrf", 403),
        ("device_not_remembered", 403),
        ("device_revoked", 403),
        ("forbidden", 403),
        ("idempotency_key_reused", 422),
        ("internal", 500),
        ("invalid_code", 400),
        ("invalid_credentials", 401),
        ("invalid_link", 400),
        ("link_expired", 410),
        ("locked", 423),
        ("no_panel_access", 403),
        ("not_found", 404),
        ("payload_too_large", 413),
        ("pin_not_set", 404),
        ("pin_session_not_allowed", 403),
        ("rate_limited", 429),
        ("refresh_reuse", 401),
        ("session_expired", 401),
        ("validation_error", 400),
        ("weak_password", 422),
        ("weak_pin", 422),
        ("wrong_pin", 401),
    ];

    let mut actual: Vec<(&str, u16)> = ERROR_CODES
        .iter()
        .map(|code| (code.as_str(), status_of(*code)))
        .collect();
    actual.sort_unstable();

    assert_eq!(actual, expected);
}

/// The list of codes. An empty list would let a loop pass without a check.
fn all_codes() -> &'static [ErrorCode] {
    assert_ne!(ERROR_CODES.len(), 0, "the list has no code");
    ERROR_CODES
}

fn status_of(code: ErrorCode) -> u16 {
    AppError::new(code, "x").into_response().status().as_u16()
}

/// Lowercase words with one underscore between them.
fn is_snake_case(text: &str) -> bool {
    text.split('_')
        .all(|word| !word.is_empty() && word.chars().all(|letter| letter.is_ascii_lowercase()))
}

fn error_body(code: &str, message: &str) -> Value {
    json!({ "error": { "code": code, "message": message } })
}

/// The status and the JSON body of an answer.
async fn read(response: Response) -> (u16, Value) {
    let status = response.status().as_u16();
    let bytes = to_bytes(response.into_body(), BODY_LIMIT)
        .await
        .expect("the body can be read");
    let body = serde_json::from_slice(&bytes).expect("the body is JSON");
    (status, body)
}

/// Sends a body to a route that reads JSON of at most 100 kB.
async fn post_json(body: String) -> (u16, Value) {
    let router = Router::new()
        .route("/", post(read_json))
        .layer(DefaultBodyLimit::max(BODY_LIMIT));
    let request = Request::post("/")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(body))
        .expect("the request is valid");
    let response = router.oneshot(request).await.expect("the router answers");
    read(response).await
}

async fn read_json(body: Result<Json<Value>, JsonRejection>) -> Result<(), AppError> {
    let _json = body?;
    Ok(())
}

/// Runs `work` and returns its answer with the lines that it logged.
fn with_log_lines(work: impl FnOnce() -> Response) -> (Response, Vec<String>) {
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();

    let response = tracing::subscriber::with_default(subscriber, work);

    (response, log.lines())
}

/// Keeps the log in memory.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Log {
    fn lines(&self) -> Vec<String> {
        let bytes = self.0.lock().expect("the log is free");
        let text = String::from_utf8_lossy(&bytes);
        text.lines().map(String::from).collect()
    }
}

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("the log is free").extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
