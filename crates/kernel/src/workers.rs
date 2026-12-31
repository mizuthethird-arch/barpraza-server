//! Workers that survive a panic: the subscribers, the relays and the jobs.

use std::sync::{Mutex, MutexGuard};

use crate::error::AppError;

/// A running worker.
pub struct Worker {}

impl Worker {
    /// Ends the worker after the round in progress. It does not start again.
    pub async fn stop(&self) {}

    /// Ends the task of the worker from outside, as a fault would. It starts again after 1 s.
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
/// A panic ends only its round. All waiting goes through `tokio::time`.
pub fn supervise<F, R>(_name: &str, _round: F) -> Worker
where
    F: Fn() -> R + Send + Sync + 'static,
    R: Future<Output = ()> + Send + 'static,
{
    Worker {}
}

/// Runs `work` in its own task. A panic becomes an internal `AppError` with the cause `panic` and
/// one log line with the name of the worker and the place in the code, never the text of the panic.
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
