//! What the tests of the workers share.

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kernel::workers::{Worker, Workers, supervise};
use tokio::time::{sleep, timeout};
use tracing::Level;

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
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_max_level(level)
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
pub fn free<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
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
