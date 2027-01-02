//! Stops the server in order.

use std::io;
use std::pin::Pin;
use std::process;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::signal::unix::{SignalKind, signal};
use tokio::time::timeout;

use crate::error::AppError;
use crate::http::RunningRequests;
use crate::workers::{guarded, lock};

// The container must get 90 s to stop (`stop_grace_period`): all limits together stay below that.

/// axum waits without end for a caller that sends only half a request.
const SERVER_LIMIT: Duration = Duration::from_secs(5);
const REQUESTS_LIMIT: Duration = Duration::from_secs(10);
/// The work on one event may take 55 s.
const WORKERS_LIMIT: Duration = Duration::from_secs(60);
const POOLS_LIMIT: Duration = Duration::from_secs(5);
const TELEMETRY_LIMIT: Duration = Duration::from_secs(5);

/// One step of the shutdown. A future does nothing before its turn comes, so the whole call belongs
/// inside of the block: `Box::pin(async move { pool.close().await; Ok(()) })`.
pub type Step = Pin<Box<dyn Future<Output = Result<(), AppError>> + Send>>;

/// The steps in their order. Every field must be named, so the wiring cannot forget one.
///
/// Each step has a limit. One that takes longer is ended where it waits: a `warn` line names it,
/// the next step runs, and the exit code stays. Only work in other tasks can go on, for example
/// what the step itself has spawned. In all it is 85 s at most.
pub struct ShutdownOptions {
    /// Takes no new connection and waits for the open requests: 5 s.
    pub server: Step,
    /// Then the services with this counter answer every new request but GET and HEAD with 503, and
    /// those that run may end, also when their caller has left: 10 s.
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

pub struct Shutdown {
    /// The first `run` takes them, so that the next one finds nothing to do.
    options: Mutex<Option<ShutdownOptions>>,
}

impl Shutdown {
    pub fn new(options: ShutdownOptions) -> Self {
        Self {
            options: Mutex::new(Some(options)),
        }
    }

    /// Runs the steps and exits with `code`: 0 after a signal, 1 when the server stops itself because
    /// it cannot go on. `reason` is for the log. Only the first call does something.
    ///
    /// The first step that fails or panics is logged as `shutdown failed`, and the exit code is 1.
    /// Of the later steps only the telemetry runs, so that the line reaches the collector.
    ///
    /// The caller must wait for it or spawn it: a `run` that is dropped ends half done, and no
    /// later call finishes it.
    pub async fn run(&self, reason: &str, code: i32) {
        let Some(options) = lock(&self.options).take() else {
            return;
        };
        tracing::info!(reason, "shutdown started");
        let ShutdownOptions {
            server,
            running_requests,
            workers,
            pools,
            telemetry,
            exit,
        } = options;

        let mut result = stop_work(server, running_requests, workers, pools).await;
        // Before the telemetry ends, so that the line reaches the collector.
        log_failure(&result);
        if let Some(telemetry) = telemetry {
            let sent = run_step("telemetry", TELEMETRY_LIMIT, telemetry).await;
            if result.is_ok() {
                log_failure(&sent);
                result = sent;
            }
        }

        let code = if result.is_ok() { code } else { 1 };
        match exit {
            Some(exit) => exit(code),
            None => process::exit(code),
        }
    }
}

struct Failure {
    step: &'static str,
    error: AppError,
}

fn log_failure(result: &Result<(), Failure>) {
    if let Err(Failure { step, error }) = result {
        let cause = error.cause_text();
        tracing::error!(step, ?cause, "shutdown failed");
    }
}

/// All steps before the telemetry, up to the first one that fails.
async fn stop_work(
    server: Step,
    running_requests: RunningRequests,
    workers: Vec<Step>,
    pools: Vec<Step>,
) -> Result<(), Failure> {
    let requests = Box::pin(async move {
        // The server may have given up on a caller whose request is whole only now.
        running_requests.close();
        running_requests.wait_until_idle().await;
        Ok(())
    });
    run_step("server", SERVER_LIMIT, server).await?;
    run_step("requests", REQUESTS_LIMIT, requests).await?;
    run_together("worker", WORKERS_LIMIT, workers).await?;
    run_together("pool", POOLS_LIMIT, pools).await
}

/// Starts all steps at the same time and waits for each of them, also when one fails. Gives the
/// first error in the order of the list.
async fn run_together(
    name: &'static str,
    limit: Duration,
    steps: Vec<Step>,
) -> Result<(), Failure> {
    let start = |step| tokio::spawn(run_step(name, limit, step));
    let tasks: Vec<_> = steps.into_iter().map(start).collect();
    let mut result = Ok(());
    for task in tasks {
        let ended = task.await.unwrap_or_else(|_| {
            let error = AppError::internal("cancelled".into());
            Err(Failure { step: name, error })
        });
        result = result.and(ended);
    }
    result
}

/// A step that is over its limit is no failure.
async fn run_step(name: &'static str, limit: Duration, step: Step) -> Result<(), Failure> {
    let Ok(result) = timeout(limit, guarded(step)).await else {
        tracing::warn!(step = name, "shutdown step is over its limit");
        return Ok(());
    };
    result.map_err(|error| Failure { step: name, error })
}

/// Runs the shutdown at the first SIGTERM or SIGINT. Listens as soon as it returns, and needs a
/// runtime. An error when the system refuses the listener. `main` must wait for ever afterwards: when
/// it returns, the runtime ends in the middle of the shutdown.
pub fn listen_for_shutdown(shutdown: Arc<Shutdown>) -> io::Result<()> {
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    tokio::spawn(async move {
        let reason = tokio::select! {
            _ = terminate.recv() => "SIGTERM",
            _ = interrupt.recv() => "SIGINT",
        };
        shutdown.run(reason, 0).await;
    });
    Ok(())
}
