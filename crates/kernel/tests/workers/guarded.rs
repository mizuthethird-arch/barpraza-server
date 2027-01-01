//! What is left of a panic: the error, the line in the log, and no text.

use std::future::Ready;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use axum::body::to_bytes;
use axum::response::IntoResponse;
use kernel::error::{AppError, ErrorCode};
use kernel::workers::{guarded, supervise};
use tokio::time::sleep;
use tracing::Instrument;

use super::tools::{ROUND, SECRET, free, run};

/// Set in the second process of a test.
const SECOND_PROCESS: &str = "WORKERS_TEST_SECOND_PROCESS";

// the answer and the error of the work stay as they are
#[test]
fn guarded_gives_the_answer_of_the_work() {
    run(async {
        let answer = guarded(async { Ok(7) }).await;
        assert_eq!(answer.expect("the work has an answer"), 7);

        let refused = async { Err::<(), _>(AppError::new(ErrorCode::NotFound, "No such order")) };
        let error = guarded(refused).await.expect_err("the work has an error");
        assert_eq!(error.code, ErrorCode::NotFound);
        assert_eq!(error.message, "No such order");
    });
}

// AppError of the kind panic
#[test]
fn guarded_turns_a_panic_into_an_error() {
    run(async {
        let work = async { odd_message::<()>(&AtomicU32::new(0)) };
        let error = guarded(work).await.expect_err("the work panics");

        assert_eq!(error.code, ErrorCode::Internal);
        assert_eq!(error.message, "Internal server error");
        assert_eq!(cause_of(&error), "panic");
        assert!(!format!("{error:?}").contains(SECRET), "{error:?}");
    });
}

// the bus stores the cause, the client never reads it
#[test]
fn cause_of_an_error_never_reaches_an_answer() {
    run(async {
        let error = AppError::internal("panic".into());
        assert_eq!(cause_of(&error), "panic");
        let refused = AppError::new(ErrorCode::NotFound, "No such order");
        assert!(refused.cause().is_none(), "it has no cause");

        let response = error.into_response();
        assert_eq!(response.status(), 500);
        let headers = format!("{:?}", response.headers());
        assert!(!headers.contains("panic"), "{headers}");
        let body = to_bytes(response.into_body(), 1024).await;
        assert_eq!(
            body.expect("the body can be read"),
            r#"{"error":{"code":"internal","message":"Internal server error"}}"#
        );
    });
}

// The panic hook belongs to the process, so this test runs itself in a second one.
#[test]
fn text_of_a_panic_does_not_reach_stderr() {
    if std::env::var_os(SECOND_PROCESS).is_some() {
        run(async {
            let work = async { odd_message::<()>(&AtomicU32::new(0)) };
            let error = guarded(work).await.expect_err("the work panics");
            assert_eq!(cause_of(&error), "panic");

            // The same for a round that panics before its first step.
            let worker = supervise("panics-at-once", || -> Ready<()> { panic!("{SECRET}") });
            sleep(ROUND).await;
            assert_eq!(worker.panics(), 1);
            worker.stop().await;
        });
        let outside = std::thread::spawn(|| panic!("outside of a worker"));
        assert!(outside.join().is_err());
        return;
    }

    let program = std::env::current_exe().expect("the test has a file");
    let output = Command::new(program)
        .args([
            "--exact",
            "workers::guarded::text_of_a_panic_does_not_reach_stderr",
        ])
        .arg("--nocapture")
        .env(SECOND_PROCESS, "yes")
        .output()
        .expect("the second process runs");

    let text = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{text}");
    assert!(!text.contains(SECRET), "{text}");
    assert!(text.contains("outside of a worker"), "other panics: {text}");
}

// the name of the worker and the place in the code, never the text
#[test]
fn log_line_of_a_panic_has_name_and_place() {
    let line = Arc::new(AtomicU32::new(0));
    let place = line.clone();

    let log = run(async move {
        let worker = supervise("leaves-a-line", move || {
            let line = line.clone();
            async move {
                if line.load(Ordering::SeqCst) == 0 {
                    odd_message::<()>(&line).expect("this line is never reached");
                }
                sleep(ROUND).await;
            }
        });
        sleep(ROUND).await;
        worker.stop().await;
    });

    assert_eq!(log.len(), 1, "{log:?}");
    assert!(log[0].contains("ERROR"), "{log:?}");
    assert!(log[0].contains("leaves-a-line"), "{log:?}");
    assert!(log[0].contains(&place_of(&place)), "{log:?}");
    assert!(!log[0].contains(SECRET), "{log:?}");
}

// a subscriber runs each message in guarded() inside its round
#[test]
fn guarded_inside_a_round_names_the_worker() {
    let kinds = Arc::new(Mutex::new(Vec::new()));
    let shared = kinds.clone();

    let log = run(async move {
        let worker = supervise("takes-messages", move || {
            let kinds = shared.clone();
            async move {
                let message = async { odd_message::<()>(&AtomicU32::new(0)) };
                let error = guarded(message).await.expect_err("the message panics");
                free(&kinds).push(error.code);
                sleep(ROUND * 10).await;
            }
        });
        sleep(ROUND).await;
        worker.stop().await;
    });

    assert_eq!(*free(&kinds), [ErrorCode::Internal]);
    assert_eq!(log.len(), 1, "{log:?}");
    assert!(log[0].contains("takes-messages"), "{log:?}");
}

// two panics at the same moment do not mix up their places
#[test]
fn every_panic_keeps_its_own_place() {
    let (first, second) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
    let (one, two) = (first.clone(), second.clone());

    let log = run(async move {
        let one = guarded(async move { odd_message::<()>(&one) });
        let two = guarded(async move { other_odd_message::<()>(&two) });
        let (one, two) = tokio::join!(
            one.instrument(tracing::error_span!("worker", name = "first")),
            two.instrument(tracing::error_span!("worker", name = "second")),
        );
        assert!(one.is_err() && two.is_err());
    });

    for (name, place) in [("first", first), ("second", second)] {
        let place = place_of(&place);
        let lines: Vec<_> = log.iter().filter(|line| line.contains(name)).collect();
        assert_eq!(lines.len(), 1, "{log:?}");
        assert!(lines[0].contains(&place), "{name} is at {place}: {log:?}");
    }
}

fn cause_of(error: &AppError) -> String {
    let cause = error.cause().expect("the error has a cause");
    cause.to_string()
}

/// Panics with a secret and keeps the number of the line of the panic.
fn odd_message<T>(line: &AtomicU32) -> Result<T, AppError> {
    line.store(line!() + 1, Ordering::SeqCst);
    panic!("{SECRET}");
}

fn other_odd_message<T>(line: &AtomicU32) -> Result<T, AppError> {
    line.store(line!() + 1, Ordering::SeqCst);
    panic!("{SECRET}");
}

/// The place as it stands in a log line, for example `tests/workers/guarded.rs:12`.
fn place_of(line: &AtomicU32) -> String {
    format!("tests/workers/guarded.rs:{}", line.load(Ordering::SeqCst))
}
