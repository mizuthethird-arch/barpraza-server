//! Stops the server in order.

use std::io;
use std::pin::Pin;
use std::sync::Arc;

use crate::error::AppError;
use crate::http::RunningRequests;

/// One step of the shutdown. A future does nothing before its turn comes, so the whole call belongs
/// inside of the block: `Box::pin(async move { pool.close().await; Ok(()) })`.
pub type Step = Pin<Box<dyn Future<Output = Result<(), AppError>> + Send>>;

/// The steps in their order. Every field must be named, so the wiring cannot forget one.
///
/// Each step has a limit. One that takes longer is left alone: a `warn` line names it, the next step
/// runs, and the exit code stays. In all it is 85 s at most.
pub struct ShutdownOptions {
    /// Takes no new connection and waits for the open requests: 5 s.
    pub server: Step,
    /// Then the work of callers that have left may end: 10 s.
    pub running_requests: RunningRequests,
    /// Then the subscribers, the relays and the jobs, all at the same time: 60 s, because an event has
    /// 55 s. One after the other, those that wait for their turn would take new events.
    pub workers: Vec<Step>,
    /// Then the pools, because all before needs them, all at the same time: 5 s.
    pub pools: Vec<Step>,
    /// Then the export of the telemetry sends its rest: 5 s. None when it is off.
    pub telemetry: Option<Step>,
    /// Last. None ends the process; a test gives a function.
    pub exit: Option<Box<dyn FnOnce(i32) + Send>>,
}

pub struct Shutdown {}

impl Shutdown {
    pub fn new(options: ShutdownOptions) -> Self {
        let _ = options;
        Self {}
    }

    /// Runs the steps and exits with `code`: 0 after a signal, 1 when the server stops itself because
    /// it cannot go on. `reason` is for the log. Only the first call does something.
    ///
    /// A step that fails or panics is logged once as `shutdown failed`, and the exit code is 1. Of the
    /// later steps only the telemetry runs, so that the line reaches the collector.
    pub async fn run(&self, reason: &str, code: i32) {
        // Not built yet.
        let _ = (reason, code);
    }
}

/// Runs the shutdown at the first SIGTERM or SIGINT. Listens as soon as it returns, and needs a
/// runtime. An error when the system refuses the listener. `main` must wait for ever afterwards: when
/// it returns, the runtime ends in the middle of the shutdown.
pub fn listen_for_shutdown(shutdown: Arc<Shutdown>) -> io::Result<()> {
    let _ = shutdown;
    Err(io::Error::other("the shutdown does not listen yet"))
}
