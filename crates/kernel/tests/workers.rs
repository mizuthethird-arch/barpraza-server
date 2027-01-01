//! Workers that go on after a panic and start again when their task has ended.

use std::collections::HashSet;
use std::future::Ready;
use std::io;
use std::process::Command;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::Duration;

use axum::body::to_bytes;
use axum::response::IntoResponse;
use kernel::error::{AppError, ErrorCode};
use kernel::workers::{Worker, Workers, guarded, lock, supervise};
use tokio::time::{Instant, sleep, timeout};
use tracing::Instrument;

/// How long a round of the tests lasts. The clock is paused, so nobody waits for it.
const ROUND: Duration = Duration::from_millis(100);
const SECRET: &str = "leak-me";
/// Set in the second process of a test.
const SECOND_PROCESS: &str = "WORKERS_TEST_SECOND_PROCESS";

/// Held while a test logs. Without it a test that listens to no log can make tracing switch off
/// the log line for a test that listens at the same moment.
static LOG_LOCK: Mutex<()> = Mutex::new(());

// the third round runs
#[test]
fn worker_goes_on_after_a_panic() {
    let rounds = Rounds::default();
    let counter = rounds.clone();

    run(async move {
        let worker = supervise("second-round-panics", move || {
            let rounds = counter.clone();
            async move {
                let number = rounds.next();
                sleep(ROUND).await;
                assert_ne!(number, 2, "{SECRET}");
            }
        });
        // The second round ends after 200 ms, and the third one starts 1 s later.
        sleep(Duration::from_millis(1190)).await;
        assert_eq!(rounds.started(), 2, "no pause after the panic");
        sleep(Duration::from_millis(20)).await;
        assert_eq!(rounds.started(), 3, "it did not go on after 1 s");

        // It goes on as before.
        sleep(ROUND).await;
        assert_eq!(rounds.started(), 4);
        assert_eq!(worker.panics(), 1);
        assert!(!is_stopped("second-round-panics"));
        worker.stop().await;
    });
}

// after 1 s, without a restart of the server
#[test]
fn ended_worker_starts_again() {
    run(async {
        let (worker, rounds) = start("ends-once");
        sleep(ROUND / 2).await;
        worker.abort();
        assert_eq!(rounds.started(), 1);

        sleep(Duration::from_millis(990)).await;
        assert_eq!(rounds.started(), 1, "it started before 1 s");

        sleep(Duration::from_millis(20)).await;
        assert_eq!(rounds.started(), 2, "it did not start after 1 s");

        // It goes on as before.
        sleep(ROUND * 2).await;
        assert_eq!(rounds.started(), 4);
        assert_eq!(worker.panics(), 0);
        worker.stop().await;
    });
}

// in Workers::stopped()
#[test]
fn stopped_worker_is_named() {
    run(async {
        let (worker, _) = start("is-named");
        let (other, _) = start("goes-on");
        sleep(ROUND).await;
        assert!(!is_stopped("is-named"), "it runs");

        worker.abort();
        sleep(Duration::from_millis(10)).await;
        assert!(is_stopped("is-named"), "it does not run");
        assert!(!is_stopped("goes-on"), "the other one runs");

        sleep(Duration::from_secs(1)).await;
        assert!(!is_stopped("is-named"), "it runs again");
        worker.stop().await;
        other.stop().await;
    });
}

// no poisoned lock
#[test]
fn lock_survives_a_panic() {
    let numbers = Arc::new(Mutex::new(Vec::new()));
    let shared = numbers.clone();

    run(async move {
        let worker = supervise("panics-with-a-lock", move || {
            let numbers = shared.clone();
            async move {
                sleep(ROUND).await;
                let mut numbers = lock(&numbers);
                let number = numbers.len() + 1;
                numbers.push(number);
                assert_ne!(number, 2, "the second round panics");
            }
        });
        // Three rounds and the pause after the panic. stop() waits for the fourth round.
        sleep(Duration::from_secs(1) + ROUND * 3 + ROUND / 2).await;
        worker.stop().await;
    });

    let numbers = numbers.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(*numbers, [1, 2, 3, 4]);
}

// more than 3 times in a minute
#[test]
fn worker_that_starts_again_too_often_is_named() {
    run(async {
        let name = "starts-too-often";
        let (worker, _) = start(name);
        // One start again every 10 s: after 10, 20, 30 and 40 s.
        for restarts in 1..=4 {
            sleep(Duration::from_secs(9)).await;
            worker.abort();
            sleep(Duration::from_millis(1050)).await;
            assert_eq!(is_stopped(name), restarts > 3, "{restarts} restarts");
        }

        // The first one is a minute old at 70 s.
        sleep(Duration::from_secs(28)).await;
        assert!(is_stopped(name), "68 s: 4 in the last minute");
        sleep(Duration::from_secs(4)).await;
        assert!(!is_stopped(name), "72 s: 3 in the last minute");
        worker.stop().await;
    });
}

// in the pause after a panic too
#[test]
fn worker_in_the_pause_after_a_panic_is_named() {
    run(async {
        let name = "pauses-after-a-panic";
        let worker = supervise(name, || async {
            sleep(ROUND).await;
            panic!("{SECRET}");
        });
        sleep(ROUND / 2).await;
        assert!(!is_stopped(name), "the first round runs");

        // The pause is from 100 ms to 1100 ms.
        sleep(Duration::from_millis(60)).await;
        assert!(is_stopped(name), "110 ms: the pause has begun");
        sleep(Duration::from_millis(980)).await;
        assert!(is_stopped(name), "1090 ms: the pause goes on");
        sleep(Duration::from_millis(20)).await;
        assert!(!is_stopped(name), "1110 ms: the second round runs");

        // stop() waits for a round that panics, but for no pause after it.
        let start = Instant::now();
        worker.stop().await;
        assert!(start.elapsed() < ROUND, "stop() waits for the pause");
        assert_eq!(worker.panics(), 2);
        sleep(Duration::from_secs(5)).await;
        assert_eq!(worker.panics(), 2, "a round follows");
        assert!(!is_stopped(name), "it should not run");
    });
}

// a start after a panic counts like a start after an end
#[test]
fn worker_that_panics_too_often_is_named() {
    let rounds = Rounds::default();
    let counter = rounds.clone();

    run(async move {
        let name = "panics-too-often";
        let worker = supervise(name, move || {
            let number = counter.next();
            async move {
                if number <= 4 {
                    sleep(Duration::from_secs(9)).await;
                    panic!("{SECRET}");
                }
                sleep(ROUND).await;
            }
        });
        // One start again every 10 s: after 10, 20, 30 and 40 s.
        sleep(Duration::from_millis(50)).await;
        for restarts in 1..=4 {
            sleep(Duration::from_secs(10)).await;
            assert_eq!(rounds.started(), restarts + 1, "a round runs");
            assert_eq!(is_stopped(name), restarts > 3, "{restarts} restarts");
        }

        // The first one is a minute old at 70 s.
        sleep(Duration::from_secs(28)).await;
        assert!(is_stopped(name), "68 s: 4 in the last minute");
        sleep(Duration::from_secs(4)).await;
        assert!(!is_stopped(name), "72 s: 3 in the last minute");
        worker.stop().await;
    });
}

// stop() waits for the round in progress
#[test]
fn stop_ends_the_worker_after_its_round() {
    let ended = Rounds::default();
    let counter = ended.clone();

    run(async move {
        let worker = supervise("is-stopped", move || {
            let ended = counter.clone();
            async move {
                sleep(ROUND).await;
                ended.next();
            }
        });
        sleep(ROUND * 2 + ROUND / 2).await;
        assert_eq!(ended.started(), 2);

        worker.stop().await;
        assert_eq!(ended.started(), 3, "the round in progress ended");

        sleep(Duration::from_secs(5)).await;
        assert_eq!(ended.started(), 3, "no round follows");
        assert!(!is_stopped("is-stopped"), "it should not run");
    });
}

// stop() while the worker waits to start again: at once, and nothing follows
#[test]
fn stopped_worker_does_not_start_again() {
    run(async {
        let (worker, rounds) = start("stopped-while-it-waits");
        sleep(ROUND / 2).await;
        worker.abort();
        sleep(ROUND).await;

        stop_at_once(&worker).await;

        sleep(Duration::from_secs(5)).await;
        assert_eq!(rounds.started(), 1);
        assert!(!is_stopped("stopped-while-it-waits"));
    });
}

// the same in the pause after a panic
#[test]
fn worker_stops_at_once_in_the_pause_after_a_panic() {
    let rounds = Rounds::default();
    let counter = rounds.clone();

    run(async move {
        let worker = supervise("stopped-after-a-panic", move || {
            let number = counter.next();
            async move {
                assert_ne!(number, 1, "{SECRET}");
                sleep(ROUND).await;
            }
        });
        sleep(ROUND).await;
        assert_eq!(worker.panics(), 1);

        stop_at_once(&worker).await;

        sleep(Duration::from_secs(5)).await;
        assert_eq!(rounds.started(), 1);
        assert!(!is_stopped("stopped-after-a-panic"));
    });
}

// abort() ends the round too, and it gives back what it owns
#[test]
fn aborted_round_ends() {
    let (running, ended) = (Arc::new(()), Rounds::default());
    let (owned, counter) = (running.clone(), ended.clone());

    run(async move {
        let worker = supervise("is-aborted", move || {
            let (owned, ended) = (owned.clone(), counter.clone());
            async move {
                // As a subscriber does it: the message ends with its round.
                let message = async move {
                    sleep(Duration::from_secs(3)).await;
                    ended.next();
                    drop(owned);
                    Ok(())
                };
                guarded(message).await.expect("the message is fine");
            }
        });
        // The test and the worker hold one each, a running round one more.
        sleep(ROUND).await;
        assert_eq!(Arc::strong_count(&running), 3, "one round runs");

        worker.abort();
        sleep(ROUND).await;
        assert_eq!(Arc::strong_count(&running), 2, "the round goes on");

        sleep(Duration::from_secs(3)).await;
        assert_eq!(Arc::strong_count(&running), 3, "one new round runs");
        assert_eq!(ended.started(), 0, "the old round reached its end");
        worker.stop().await;
    });
}

// a round that cannot be interrupted holds the next one back, also longer than 1 s
#[test]
fn rounds_of_one_worker_never_overlap() {
    let _lock = free(&LOG_LOCK);
    let rounds = Rounds::default();
    let counter = rounds.clone();
    let (release, wait) = mpsc::channel::<()>();
    let wait = Arc::new(Mutex::new(wait));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_time()
        .build()
        .expect("the runtime starts");

    // The real clock: the first round blocks its thread, so a paused clock would stand still.
    let test = async move {
        let worker = supervise("blocks-its-thread", move || {
            let (number, wait) = (counter.next(), wait.clone());
            async move {
                if number == 1 {
                    let _released = free(&wait).recv_timeout(Duration::from_secs(5));
                }
                sleep(ROUND).await;
            }
        });
        wait_for(&rounds, 1).await;
        worker.abort();
        sleep(Duration::from_millis(1200)).await;
        assert_eq!(rounds.started(), 1, "two rounds overlap");

        release.send(()).expect("the first round waits");
        wait_for(&rounds, 2).await;
        worker.stop().await;
    };
    let result = runtime.block_on(async { timeout(Duration::from_secs(20), test).await });
    runtime.shutdown_background();
    result.expect("the test ends");
}

// a round owns what it uses, so a panic gives it back
#[test]
fn every_round_has_its_own_task() {
    let tasks = Arc::new(Mutex::new(Vec::new()));
    let shared = tasks.clone();

    run(async move {
        let worker = supervise("many-tasks", move || {
            let tasks = shared.clone();
            async move {
                free(&tasks).push(tokio::task::id());
                sleep(ROUND).await;
            }
        });
        sleep(ROUND * 2 + ROUND / 2).await;
        worker.stop().await;
    });

    let tasks = free(&tasks);
    assert_eq!(tasks.len(), 3);
    let different: HashSet<_> = tasks.iter().collect();
    assert_eq!(different.len(), 3, "{tasks:?}");
}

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
        .args(["--exact", "text_of_a_panic_does_not_reach_stderr"])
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

/// Counts rounds.
#[derive(Clone, Default)]
struct Rounds(Arc<AtomicUsize>);

impl Rounds {
    /// The number of this round. The first one is 1.
    fn next(&self) -> usize {
        self.0.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn started(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

/// A worker whose rounds only count and wait.
fn start(name: &str) -> (Worker, Rounds) {
    let rounds = Rounds::default();
    let counter = rounds.clone();
    let worker = supervise(name, move || {
        counter.next();
        sleep(ROUND)
    });
    (worker, rounds)
}

/// Waits at most 5 s until this number of rounds has started.
async fn wait_for(rounds: &Rounds, number: usize) {
    let started = async {
        while rounds.started() < number {
            sleep(Duration::from_millis(5)).await;
        }
    };
    let result = timeout(Duration::from_secs(5), started).await;
    assert!(result.is_ok(), "round {number} did not start");
}

/// Stops a worker that waits and checks that no time passes.
async fn stop_at_once(worker: &Worker) {
    let start = Instant::now();
    worker.stop().await;
    assert!(start.elapsed() < Duration::from_millis(10), "stop() waits");
}

fn cause_of(error: &AppError) -> String {
    let cause = error.cause().expect("the error has a cause");
    cause.to_string()
}

/// Other tests run at the same time, so only this name counts.
fn is_stopped(name: &str) -> bool {
    Workers::stopped().iter().any(|stopped| stopped == name)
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

/// The place as it stands in a log line, for example `tests/workers.rs:12`.
fn place_of(line: &AtomicU32) -> String {
    format!("tests/workers.rs:{}", line.load(Ordering::SeqCst))
}

/// Runs a test on this thread with a paused clock and returns the lines that it logged.
fn run(test: impl Future<Output = ()>) -> Vec<String> {
    let _lock = free(&LOG_LOCK);
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .expect("the runtime starts");

    // A worker that never ends must not hold the test: an hour of the paused clock is short.
    let limited = async { timeout(Duration::from_secs(3600), test).await };
    let result = tracing::subscriber::with_default(subscriber, || runtime.block_on(limited));
    result.expect("the test ends");

    let bytes = free(&log.0);
    let text = String::from_utf8_lossy(&bytes);
    text.lines().map(String::from).collect()
}

/// The lock also after a test that failed while it held it.
fn free<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Keeps the log in memory.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        free(&self.0).extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
