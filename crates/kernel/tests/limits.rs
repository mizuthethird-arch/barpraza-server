//! The places for heavy work.

use std::io::{Write, stderr};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::Request;
use axum::middleware::from_fn;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use kernel::error::{AppError, ErrorCode};
use kernel::limits::{Busy, HashPlace, password_place, picture_decode, pin_place};
use kernel::logging::{create_logger, request_log};
use serde_json::{Value, json};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, timeout};
use tower::ServiceExt;

const WAIT: Duration = Duration::from_secs(10);
const SECRET: &str = "leak-me";
/// Set for the process that `the_text_of_a_panic_goes_nowhere` starts.
const CHILD: &str = "LIMITS_TEST_CHILD";

/// The places belong to the whole process, so the tests take turns.
static PLACES: Mutex<()> = Mutex::new(());

#[test]
fn four_password_checks_at_a_time() {
    run(async {
        assert_eq!(most_at_once(Kind::Password).await, 3);
        assert_eq!(most_at_once(Kind::Pin).await, 1);
        assert_eq!(most_at_once(Kind::Picture).await, 1);

        // Each kind has its own places: full ones of one kind do not stop the others.
        let _passwords = all_password_places().await;
        let _pin = soon(pin_place()).await.expect("the place for PINs is free");
        soon(picture_decode(|| ())).await.expect("the picture runs");
    });
}

#[test]
fn pin_is_answered_while_sign_ins_wait() {
    run(async {
        let (open, gate) = Gate::new();
        let refused = Counter::default();
        let sign_ins: Vec<JoinHandle<bool>> = (0..200)
            .map(|_| {
                let (gate, refused) = (gate.clone(), refused.clone());
                tokio::spawn(async move {
                    let Ok(mut place) = password_place().await else {
                        refused.add();
                        return false;
                    };
                    place.run(move || gate.pass()).await.is_ok()
                })
            })
            .collect();
        // 3 run and 100 wait. The others have their answer while nobody has moved on.
        refused.reaches(97).await;
        gate.came.reaches(3).await;

        let pin = async {
            let mut place = pin_place().await.expect("the place for PINs is free");
            place.run(|| "right").await.expect("the check runs")
        };
        let answer = timeout(Duration::from_secs(1), pin).await;
        assert_eq!(answer, Ok("right"));
        assert_eq!((gate.came.get(), refused.get()), (3, 97));

        drop(open);
        let mut done = 0;
        for sign_in in sign_ins {
            done += usize::from(sign_in.await.expect("no sign-in panics"));
        }
        assert_eq!((done, refused.get()), (103, 97));
    });
}

#[test]
fn full_line_answers_busy() {
    run_paused(async {
        let places = all_password_places().await;
        let start = Instant::now();
        let waiting = line_up(100).await;

        // The 101st is refused at once.
        assert_eq!(password_place().await.err(), Some(Busy));
        assert_eq!(start.elapsed(), Duration::ZERO);

        // The others wait for 10 s, and not for ever.
        for waits in waiting {
            let waited = waits.await.expect("no caller panics");
            assert_eq!(waited.expect_err("no place was free"), WAIT);
        }

        // Who gave up has left the line: 100 may wait again.
        let waiting = line_up(100).await;
        assert!(waiting.iter().all(|waits| !waits.is_finished()));
        drop(waiting);
        drop(places);
    });
}

#[test]
fn one_place_runs_several_checks() {
    run(async {
        let mut places = all_password_places().await;
        let mut place = places.pop().expect("there are 3 places");
        assert_eq!(soon(place.run(|| 1)).await.expect("the first runs"), 1);
        // Between two checks the place stays taken.
        assert_stays_taken(password_place()).await;
        let name = String::from("Anna");
        let second = soon(place.run(move || name + "!")).await;
        assert_eq!(second.expect("the second runs"), "Anna!");

        drop(place);
        soon(password_place()).await.expect("the place is free");
    });
}

#[test]
fn running_hash_keeps_its_place() {
    run(async {
        let mut places = all_password_places().await;
        let mut place = places.pop().expect("there are 3 places");
        let (open, gate) = Gate::new();
        let in_hash = gate.clone();
        let caller = tokio::spawn(async move { place.run(move || in_hash.pass()).await });
        gate.came.reaches(1).await;

        caller.abort();
        let gone = caller.await.expect_err("the caller has gone");
        assert!(gone.is_cancelled());
        assert_stays_taken(password_place()).await;

        drop(open);
        soon(password_place()).await.expect("the hash has ended");
    });
}

#[test]
fn one_picture_at_a_time() {
    run(async {
        let (open, gate) = Gate::new();
        let in_first = gate.clone();
        let first = tokio::spawn(picture_decode(move || in_first.pass()));
        gate.came.reaches(1).await;

        // The first caller goes, its picture does not.
        first.abort();
        assert!(first.await.is_err());
        let second = tokio::spawn(picture_decode(|| "second"));
        sleep(Duration::from_millis(100)).await;
        assert!(!second.is_finished());

        drop(open);
        let second = soon(second).await.expect("the second does not panic");
        assert_eq!(second.expect("the second runs"), "second");
    });
}

#[test]
fn place_comes_back_after_a_panic() {
    run(async {
        let mut places = all_password_places().await;
        let mut place = places.pop().expect("there are 3 places");
        assert_is_panic(soon(place.run(|| panic!("planned"))).await);
        let next = soon(place.run(|| 2)).await;
        assert_eq!(next.expect("the next work runs"), 2);
        drop(place);
        soon(password_place()).await.expect("the place is free");

        let mut pin = soon(pin_place()).await.expect("the place is free");
        assert_is_panic(soon(pin.run(|| panic!("planned"))).await);
        drop(pin);
        soon(pin_place()).await.expect("the place is free");

        assert_is_panic(soon(picture_decode(|| panic!("planned"))).await);
        soon(picture_decode(|| ())).await.expect("the next runs");
    });
}

// a time limit around `run` drops it, and the caller tries again on the same place
#[test]
fn one_place_never_runs_two_hashes_at_once() {
    run(async {
        let mut place = soon(password_place()).await.expect("a place is free");
        let (open, gate) = Gate::new();
        let in_first = gate.clone();
        tokio::select! {
            _ = place.run(move || in_first.pass()) => panic!("the first hash ended"),
            () = gate.came.reaches(1) => {}
        }

        let second_runs = Counter::default();
        let counter = second_runs.clone();
        let second = tokio::spawn(async move { place.run(move || counter.add()).await });
        sleep(Duration::from_millis(100)).await;
        assert_eq!(second_runs.get(), 0, "two hashes ran on one place");

        drop(open);
        let second = soon(second).await.expect("the second does not panic");
        assert_eq!(second.expect("the second runs"), 1);
    });
}

#[test]
fn a_pin_waits_10_seconds_at_most() {
    run_paused(async {
        let _place = pin_place().await.expect("the place for PINs is free");
        let start = Instant::now();
        assert_eq!(pin_place().await.err(), Some(Busy));
        assert_eq!(start.elapsed(), WAIT);
    });
}

#[test]
fn a_caller_that_leaves_the_line_gives_its_number_back() {
    run_paused(async {
        let mut places = all_password_places().await;
        let mut waiting = line_up(100).await;
        for _ in 0..3 {
            let leaves = waiting.pop().expect("somebody waits");
            leaves.abort();
            assert!(leaves.await.is_err());
        }
        // Who got a place does not stand in the line any more.
        places.pop();
        while !waiting.iter().any(JoinHandle::is_finished) {
            tokio::task::yield_now().await;
        }

        let more = line_up(4).await;
        assert!(more.iter().all(|waits| !waits.is_finished()));
        assert_eq!(password_place().await.err(), Some(Busy));
    });
}

#[test]
fn busy_is_503_with_a_time_to_come_back() {
    run(async {
        let answer = AppError::from(Busy).into_response();
        assert_eq!(answer.status(), 503);
        assert_eq!(answer.headers()["retry-after"], "10");
        let expected = json!({ "error": {
            "code": "unavailable",
            "message": "Too busy. Try again in a moment.",
        }});
        assert_eq!(body_of(answer).await, expected);

        let limited = AppError::new(ErrorCode::RateLimited, "Too many requests").retry_after(61);
        let answer = limited.into_response();
        assert_eq!(answer.status(), 429);
        assert_eq!(answer.headers()["retry-after"], "61");

        let other = AppError::new(ErrorCode::Unavailable, "Service unavailable");
        let answer = other.into_response();
        assert_eq!(answer.headers().get("retry-after"), None);
    });
}

// stderr belongs to the whole process, so the panics happen in one of their own
#[test]
fn the_text_of_a_panic_goes_nowhere() {
    if std::env::var_os(CHILD).is_some() {
        return panic_in_every_place();
    }
    let program = std::env::current_exe().expect("the test program has a path");
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(program)
        .args(["--exact", "the_text_of_a_panic_goes_nowhere", "--nocapture"])
        .env(CHILD, "1")
        .output()
        .expect("the test program starts");
    let output = String::from_utf8_lossy(&stdout) + String::from_utf8_lossy(&stderr);
    assert!(status.success(), "{output}");
    assert!(output.contains("causes: panic, panic, panic"), "{output}");
    assert!(!output.contains(SECRET), "{output}");
    // One line for each panic, with the place of its own `panic!` in this file.
    let panicked: Vec<Value> = output
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["msg"] == "guarded work panicked")
        .collect();
    let mut places: Vec<&Value> = panicked.iter().map(|line| &line["place"]).collect();
    assert_eq!(places.len(), 5, "{output}");
    places.dedup();
    assert_eq!(places.len(), 5, "{places:?}");
    for place in &places {
        let place = place.as_str().unwrap_or_default();
        assert!(place.contains("tests/limits.rs:"), "{places:?}");
    }
    // The line of the one that a request has asked for says which request it was.
    let urls: Vec<&Value> = panicked.iter().map(|line| &line["req"]["url"]).collect();
    let none = &Value::Null;
    assert_eq!(urls, [none, none, none, &json!("/photo"), none], "{output}");
    // Any other panic is printed as before.
    assert!(output.contains("an ordinary panic"), "{output}");
}

fn panic_in_every_place() {
    let logger = create_logger("trace", stderr);
    tracing::dispatcher::set_global_default(logger).expect("there is no other logger");
    run(async {
        let mut password = password_place().await.expect("a place is free");
        let mut pin = pin_place().await.expect("the place is free");
        let results: [Result<(), AppError>; 3] = [
            password.run(|| panic!("password {SECRET}")).await,
            pin.run(|| panic!("pin {SECRET}")).await,
            picture_decode(|| panic!("picture {SECRET}")).await,
        ];
        let causes: Vec<String> = results
            .into_iter()
            .map(|result| {
                let error = result.expect_err("the work panicked");
                let cause = error.cause().expect("there is a cause").to_string();
                assert_eq!(error.into_response().status(), 500);
                cause
            })
            .collect();
        writeln!(stderr(), "causes: {}", causes.join(", ")).expect("stderr is open");

        let photo = async || -> Result<(), AppError> {
            picture_decode(|| panic!("request {SECRET}")).await
        };
        let app = Router::new()
            .route("/photo", get(photo))
            .layer(from_fn(request_log));
        let request = Request::get("/photo").body(Body::empty());
        let answer = app.oneshot(request.expect("the request is valid")).await;
        assert_eq!(answer.expect("the router answers").status(), 500);

        // On the thread that had the silent one before.
        let ordinary = tokio::task::spawn_blocking(|| panic!("an ordinary panic"));
        assert!(ordinary.await.is_err());

        // The caller has gone when this work panics. The end of the runtime waits for its line.
        let (started, starts) = tokio::sync::oneshot::channel();
        let (open, gate) = mpsc::channel::<()>();
        let caller = tokio::spawn(picture_decode(move || {
            let _ = started.send(());
            let _ = gate.recv_timeout(Duration::from_secs(20));
            panic!("without a caller {SECRET}");
        }));
        starts.await.expect("the work runs");
        caller.abort();
        let gone = caller
            .await
            .map(|result: Result<(), AppError>| result.is_ok());
        assert!(gone.is_err_and(|error| error.is_cancelled()));
        drop(open);
    });
}

#[derive(Clone, Copy)]
enum Kind {
    Password,
    Pin,
    Picture,
}

/// Starts 10 pieces of work at once and gives the largest number that ran at the same moment.
async fn most_at_once(kind: Kind) -> usize {
    let running = Counter::default();
    let most = Counter::default();
    let barrier = Arc::new(tokio::sync::Barrier::new(10));
    let pieces: Vec<JoinHandle<()>> = (0..10)
        .map(|_| {
            let (running, most, barrier) = (running.clone(), most.clone(), barrier.clone());
            let work = move || {
                most.0.fetch_max(running.add(), Ordering::SeqCst);
                thread::sleep(Duration::from_millis(30));
                running.0.fetch_sub(1, Ordering::SeqCst);
            };
            tokio::spawn(async move {
                barrier.wait().await;
                let result = match kind {
                    Kind::Password => password_place().await.expect("it waits").run(work).await,
                    Kind::Pin => pin_place().await.expect("it waits").run(work).await,
                    Kind::Picture => picture_decode(work).await,
                };
                result.expect("the work runs");
            })
        })
        .collect();
    for piece in pieces {
        piece.await.expect("the piece of work ends well");
    }
    most.get()
}

#[derive(Clone, Default)]
struct Counter(Arc<AtomicUsize>);

impl Counter {
    /// Gives the new number.
    fn add(&self) -> usize {
        self.0.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn get(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }

    async fn reaches(&self, number: usize) {
        let reached = async {
            while self.get() < number {
                sleep(Duration::from_millis(2)).await;
            }
        };
        let result = timeout(Duration::from_secs(8), reached).await;
        assert!(result.is_ok(), "{} came, not {number}", self.get());
    }
}

/// Blocks the thread of a piece of work until the sender of `new()` is dropped, at most 20 s.
#[derive(Clone)]
struct Gate {
    came: Counter,
    opened: Arc<Mutex<mpsc::Receiver<()>>>,
}

impl Gate {
    fn new() -> (mpsc::Sender<()>, Self) {
        let (open, opened) = mpsc::channel();
        let gate = Self {
            came: Counter::default(),
            opened: Arc::new(Mutex::new(opened)),
        };
        (open, gate)
    }

    fn pass(&self) {
        self.came.add();
        let _opened = free(&self.opened).recv_timeout(Duration::from_secs(20));
    }
}

fn run(test: impl Future<Output = ()>) {
    let _turn = free(&PLACES);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_time()
        .build()
        .expect("the runtime starts");
    let limited = async { timeout(Duration::from_secs(60), test).await };
    runtime.block_on(limited).expect("the test ends");
}

/// Runs a test that only waits: its clock jumps to the next end of a wait.
fn run_paused(test: impl Future<Output = ()>) {
    let _turn = free(&PLACES);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .expect("the runtime starts");
    let limited = async { timeout(Duration::from_secs(3600), test).await };
    runtime.block_on(limited).expect("the test ends");
}

async fn all_password_places() -> Vec<HashPlace> {
    let mut places = Vec::new();
    for _ in 0..3 {
        places.push(soon(password_place()).await.expect("a place is free"));
    }
    places
}

/// Starts this many callers and returns when each has asked for a password place. A caller gives
/// its place, or how long it has waited in vain.
async fn line_up(callers: usize) -> Vec<JoinHandle<Result<HashPlace, Duration>>> {
    let asked = Counter::default();
    let waiting = (0..callers)
        .map(|_| {
            let asked = asked.clone();
            tokio::spawn(async move {
                asked.add();
                let start = Instant::now();
                password_place().await.map_err(|Busy| start.elapsed())
            })
        })
        .collect();
    // Not a sleep: that would move the paused clock.
    while asked.get() < callers {
        tokio::task::yield_now().await;
    }
    waiting
}

/// The result of something that has to come long before the 10 s of the line.
async fn soon<T>(work: impl Future<Output = T>) -> T {
    let result = timeout(Duration::from_secs(8), work).await;
    result.expect("it comes soon")
}

/// Nobody can wait for something that does not happen, so this looks for a short while.
async fn assert_stays_taken(place: impl Future<Output = Result<HashPlace, Busy>>) {
    let result = timeout(Duration::from_millis(100), place).await;
    assert!(result.is_err(), "the place was free");
}

fn assert_is_panic<T>(result: Result<T, AppError>) {
    let Err(error) = result else {
        panic!("the work panicked and gave a value");
    };
    assert_eq!(error.code, ErrorCode::Internal);
    assert_eq!(error.message, "Internal server error");
    let cause = error.cause().map(ToString::to_string);
    assert_eq!(cause.as_deref(), Some("panic"));
}

async fn body_of(answer: Response) -> Value {
    let bytes = to_bytes(answer.into_body(), usize::MAX).await;
    serde_json::from_slice(&bytes.expect("the answer is read")).expect("the answer is JSON")
}

/// The lock also after a test that failed while it held it.
fn free<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
