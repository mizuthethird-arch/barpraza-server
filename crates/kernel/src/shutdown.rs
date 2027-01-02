//! Stops the server in order.

use std::io;
use std::pin::Pin;

use crate::error::AppError;
use crate::http::RunningRequests;

/// One step of the shutdown. A future does nothing before its turn comes, so the whole call belongs
/// inside of the block: `Box::pin(async move { pool.close().await; Ok(()) })`.
pub type Step = Pin<Box<dyn Future<Output = Result<(), AppError>> + Send>>;

/// The steps in their order. Every field must be named, so the wiring cannot forget one.
pub struct ShutdownOptions {
    /// Takes no new connection and waits for the open requests.
    pub server: Step,
    /// Then the work of callers that have left may end.
    pub running_requests: RunningRequests,
    /// Then the subscribers, the relays and the jobs, one after the other.
    pub workers: Vec<Step>,
    /// Then the pools, because all before needs them.
    pub pools: Vec<Step>,
    /// Then the export of the telemetry sends its rest. None when it is off.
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

    /// Runs the steps and exits with 0. A step that fails is logged once, the later ones do not run,
    /// and the exit code is 1. Only the first call does something.
    pub async fn run(&self, signal: &str) {
        // Not built yet.
        let _ = signal;
    }
}

/// Runs the shutdown at the first SIGTERM or SIGINT. Listens as soon as it returns, and needs a
/// runtime. An error when the system refuses the listener.
pub fn listen_for_shutdown(shutdown: Shutdown) -> io::Result<()> {
    let _ = shutdown;
    Err(io::Error::other("the shutdown does not listen yet"))
}
