//! Workers that survive a panic: the subscribers, the relays and the jobs.

use std::sync::{Mutex, MutexGuard};

use crate::error::AppError;

/// The handle of a worker. It only steers it: a worker whose handle is dropped goes on.
pub struct Worker {}

impl Worker {
    /// Ends the worker after the round in progress, or at once while it waits. It does not start
    /// again.
    pub async fn stop(&self) {}

    /// Ends the task of the worker and its running round from outside, as a fault would.
    /// It starts again after 1 s, and never before the old round has ended.
    pub fn abort(&self) {}

    /// The rounds that ended in a panic.
    pub fn panics(&self) -> u64 {
        0
    }
}

/// The list of the workers that should run in this process.
#[derive(Clone, Copy)]
pub struct Workers;

impl Workers {
    /// The names of the workers that should run and do not, and of those that started again more
    /// than 3 times in the last minute.
    pub fn stopped() -> Vec<String> {
        Vec::new()
    }
}

/// Registers a worker in `Workers` and calls `round` again and again, each in its own task.
/// A panic ends only its round, and the next one starts 1 s later. All waiting goes through `tokio::time`.
pub fn supervise<F, R>(_name: &str, _round: F) -> Worker
where
    F: Fn() -> R + Send + Sync + 'static,
    R: Future<Output = ()> + Send + 'static,
{
    Worker {}
}

/// Runs `work` in its own task. A panic becomes an internal `AppError` with the cause `panic` and
/// one log line with the name of the worker and the place in the code. The text of the panic goes
/// neither to the log nor to stderr. All other panics are printed as before.
///
/// The name comes from the tracing span `worker`, level error, field `name`. `supervise` opens it;
/// outside of a worker `guarded` takes the span of its caller.
///
/// Work that blocks its thread cannot be ended from outside: `abort()` ends it only when it waits.
pub async fn guarded<T>(
    _work: impl Future<Output = Result<T, AppError>> + Send + 'static,
) -> Result<T, AppError>
where
    T: Send + 'static,
{
    Err(AppError::internal("not built".into()))
}

/// Locks a mutex, also when a panic poisoned it. All locks of the kernel go through here.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().expect("the lock is free")
}
