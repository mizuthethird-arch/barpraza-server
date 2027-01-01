//! What a caller in another module gets when a call fails.

use std::error::Error;
use std::future::pending;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use contracts::ports::PortError;
use kernel::error::{AppError, ERROR_CODES, ErrorCode};

/// Held while an error is converted. Without it a test that listens to no log can make tracing
/// switch off the log line for a test that listens at the same moment.
static LOG_LOCK: Mutex<()> = Mutex::new(());

#[tokio::test(start_paused = true)]
async fn an_unknown_result_is_unavailable_and_only_the_log_has_its_cause() {
    // sqlx comes with T020. Until then an error with a cause stands for the lost connection.
    let lost = io::Error::new(io::ErrorKind::ConnectionReset, "MySQL has gone away");
    let too_slow = tokio::time::timeout(Duration::from_secs(2), pending::<()>())
        .await
        .expect_err("the call never ends");
    let rows: [(&str, Box<dyn Error + Send + Sync>); 3] = [
        ("an internal error", "secret-of-the-table".into()),
        ("a lost connection", Box::new(lost)),
        ("a call over its limit", Box::new(too_slow)),
    ];

    for (what, cause) in rows {
        let text = cause.to_string();

        let (error, log_lines) = convert(AppError::internal(cause));

        assert_eq!(error, PortError::Unavailable, "{what}");
        let shown = format!("{error} {error:?}");
        assert!(!shown.contains(&text), "{what}: {shown}");
        assert_eq!(log_lines.len(), 1, "{what}: {log_lines:?}");
        assert!(log_lines[0].contains(&text), "{what}: {log_lines:?}");
    }
}

/// Nothing was refused here either: the server failed, or it was too busy to begin.
#[test]
fn an_unknown_result_without_a_cause_is_unavailable_too() {
    let mut faults = Vec::new();
    for code in [ErrorCode::Internal, ErrorCode::Unavailable] {
        let (error, log_lines) = convert(AppError::new(code, "Too busy"));

        if error != PortError::Unavailable {
            faults.push(format!("{code:?} is {error:?}"));
        }
        // The caller gets no text, so the log must have it.
        if log_lines.len() != 1 || !log_lines[0].contains("Too busy") {
            faults.push(format!("{code:?} has the log {log_lines:?}"));
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

/// The code decides, not the status: `provider_error` with 502 and `online_payments_off` with 503
/// are a certain no. They come into the list with their modules, and this loop takes them along.
#[test]
fn a_refusal_keeps_its_code_and_not_found_is_not_found() {
    let mut refused = 0;
    for code in ERROR_CODES {
        let wanted = match code {
            ErrorCode::Internal | ErrorCode::Unavailable => continue,
            ErrorCode::NotFound => PortError::NotFound,
            _ => {
                refused += 1;
                PortError::Refused(code.as_str().to_string())
            }
        };

        let (error, log_lines) = convert(AppError::new(*code, "text for the client"));

        assert_eq!(error, wanted, "{code:?}");
        assert!(log_lines.is_empty(), "{code:?}: {log_lines:?}");
    }
    assert!(refused > 1, "the list has too few codes");

    let (error, _) = convert(AppError::new(
        ErrorCode::SplitOpen,
        "Cancel the split first",
    ));
    assert_eq!(error, PortError::Refused("split_open".to_string()));
}

#[test]
fn only_an_unknown_result_may_be_asked_again() {
    let rows = [
        (PortError::Unavailable, true),
        (PortError::NotFound, false),
        (PortError::Refused("split_open".to_string()), false),
        // The code is only a text: it does not turn a certain no into an unknown result.
        (PortError::Refused("unavailable".to_string()), false),
    ];
    for (error, wanted) in rows {
        assert_eq!(error.may_ask_again(), wanted, "{error:?}");
    }
}

/// The error for the caller, and the lines that the log got.
fn convert(error: AppError) -> (PortError, Vec<String>) {
    let _lock = LOG_LOCK.lock().expect("the lock is free");
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();

    let error = tracing::subscriber::with_default(subscriber, || PortError::from(error));

    let bytes = log.0.lock().expect("the log is free");
    let text = String::from_utf8_lossy(&bytes);
    (error, text.lines().map(String::from).collect())
}

/// Keeps the log in memory.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("the log is free").extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
