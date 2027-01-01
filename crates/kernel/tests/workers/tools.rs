//! What the tests of the workers share.

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::Duration;

use kernel::workers::{Worker, Workers, supervise};
use tokio::time::{sleep, timeout};
use tracing::{Dispatch, Level, dispatcher};

/// How long a round of the tests lasts. The clock is paused, so nobody waits for it.
pub const ROUND: Duration = Duration::from_millis(100);
pub const SECRET: &str = "leak-me";

/// Held while a test logs. Without it a test that listens to no log can make tracing switch off
/// the log line for a test that listens at the same moment.
pub static LOG_LOCK: Mutex<()> = Mutex::new(());

/// Counts rounds.
#[derive(Clone, Default)]
pub struct Rounds(Arc<AtomicUsize>);

impl Rounds {
    /// The number of this round. The first one is 1.
    pub fn next(&self) -> usize {
        self.0.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn started(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

/// Blocks the thread of a message until the sender of `new()` is dropped, at most 5 s.
#[derive(Clone)]
pub struct Gate {
    /// The messages that came to the gate.
    pub messages: Rounds,
    opened: Arc<Mutex<mpsc::Receiver<()>>>,
}

impl Gate {
    pub fn new() -> (mpsc::Sender<()>, Self) {
        let (open, opened) = mpsc::channel();
        let gate = Self {
            messages: Rounds::default(),
            opened: Arc::new(Mutex::new(opened)),
        };
        (open, gate)
    }

    pub fn block(&self) {
        self.messages.next();
        let _opened = free(&self.opened).recv_timeout(Duration::from_secs(5));
    }
}

/// A worker whose rounds only count and wait.
pub fn start(name: &str) -> (Worker, Rounds) {
    let rounds = Rounds::default();
    let counter = rounds.clone();
    let worker = supervise(name, move || {
        counter.next();
        sleep(ROUND)
    });
    (worker, rounds)
}

/// Other tests run at the same time, so only this name counts.
pub fn is_stopped(name: &str) -> bool {
    Workers::stopped().iter().any(|stopped| stopped == name)
}

/// Runs a test on this thread with a paused clock and returns the lines that it logged.
pub fn run(test: impl Future<Output = ()>) -> Vec<String> {
    run_with_log(Level::INFO, test)
}

/// The same with a log that writes only the lines from this level on.
pub fn run_with_log(level: Level, test: impl Future<Output = ()>) -> Vec<String> {
    let _lock = free(&LOG_LOCK);
    let log = Log::default();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .expect("the runtime starts");

    // A worker that never ends must not hold the test: an hour of the paused clock is short.
    let limited = async { timeout(Duration::from_secs(3600), test).await };
    let result = dispatcher::with_default(&log.writes_from(level), || runtime.block_on(limited));
    result.expect("the test ends");
    log.lines()
}

/// Runs a test with the real clock on more threads, for work that blocks its thread: a paused
/// clock would stand still. The test gets the log that all threads write to.
pub fn run_on_threads<T: Future<Output = ()>>(test: impl FnOnce(Log) -> T) {
    let _lock = free(&LOG_LOCK);
    let log = Log::default();
    let writes = log.writes_from(Level::INFO);
    let for_threads = writes.clone();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        // Each thread keeps this log until it ends.
        .on_thread_start(move || std::mem::forget(dispatcher::set_default(&for_threads)))
        .enable_time()
        .build()
        .expect("the runtime starts");

    let limited = async { timeout(Duration::from_secs(20), test(log)).await };
    let result = dispatcher::with_default(&writes, || runtime.block_on(limited));
    result.expect("the test ends");
}

/// Waits at most 5 s until this number of rounds has started.
pub async fn wait_for(rounds: &Rounds, number: usize) {
    let started = async {
        while rounds.started() < number {
            sleep(Duration::from_millis(5)).await;
        }
    };
    let result = timeout(Duration::from_secs(5), started).await;
    assert!(result.is_ok(), "round {number} did not start");
}

/// Waits until this is true, but less than the pause of a worker. The test checks it afterwards.
pub async fn wait_until(is_true: impl Fn() -> bool) {
    let waits = async {
        while !is_true() {
            sleep(Duration::from_millis(5)).await;
        }
    };
    let _in_time = timeout(Duration::from_millis(900), waits).await;
}

/// The lock also after a test that failed while it held it.
pub fn free<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Keeps the log in memory.
#[derive(Clone, Default)]
pub struct Log(Arc<Mutex<Vec<u8>>>);

impl Log {
    pub fn lines(&self) -> Vec<String> {
        let bytes = free(&self.0);
        let text = String::from_utf8_lossy(&bytes);
        text.lines().map(String::from).collect()
    }

    /// Writes the lines from this level on to this log.
    fn writes_from(&self, level: Level) -> Dispatch {
        let writer = self.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(level)
            .with_writer(move || writer.clone())
            .finish();
        Dispatch::new(subscriber)
    }
}

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        free(&self.0).extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
