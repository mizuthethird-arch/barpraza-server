//! Catches the lines of a logger. Used by the tests of the log lines and of their redaction.

use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use axum::Router;
use axum::extract::Request;
use axum::response::Response;
use kernel::logging::create_logger;
use serde_json::Value;
use tower::ServiceExt;
use tracing_subscriber::fmt::MakeWriter;

/// Held while a test logs. Without it a test that listens to no log can make tracing switch off
/// the log line for a test that listens at the same moment.
static LOG_LOCK: Mutex<()> = Mutex::new(());

/// Keeps the output of a logger in memory.
#[derive(Clone, Default)]
pub struct Output(Arc<Mutex<Vec<u8>>>);

impl Output {
    pub fn text(&self) -> String {
        String::from_utf8(free(&self.0).clone()).expect("the output is UTF-8")
    }

    /// Every line as JSON.
    pub fn lines(&self) -> Vec<Value> {
        let text = self.text();
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap_or_else(|_| panic!("no JSON: {line}")))
            .collect()
    }

    /// The only line with this message.
    pub fn line(&self, msg: &str) -> Value {
        let mut found: Vec<Value> = self.lines();
        found.retain(|line| line["msg"] == msg);
        assert_eq!(found.len(), 1, "lines {msg:?} in {:?}", self.text());
        found.remove(0)
    }
}

impl io::Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        free(&self.0).extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Output {
    type Writer = Self;

    fn make_writer(&'a self) -> Self {
        self.clone()
    }
}

/// Runs `work` with a logger that writes to `output`.
pub fn log_to<W, T>(level: &str, output: W, work: impl FnOnce() -> T) -> T
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    let _lock = free(&LOG_LOCK);
    let logger = create_logger(level, output);
    tracing::dispatcher::with_default(&logger, work)
}

/// The output of `work` at the level `info`.
pub fn log_of(work: impl FnOnce()) -> Output {
    let output = Output::default();
    log_to("info", output.clone(), work);
    output
}

/// Sends a request to a router and gives the answer. It stays on this thread, where the logger is.
pub fn send(app: Router, request: Request) -> Response {
    block_on(app.oneshot(request)).expect("the router answers")
}

pub fn block_on<T>(work: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("the runtime starts")
        .block_on(work)
}

/// The lock also after a test that failed while it held it.
fn free<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
