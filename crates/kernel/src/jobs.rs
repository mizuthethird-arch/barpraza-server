//! Repeated jobs, and a lock for work that only one server may do.

use std::time::Duration;

use crate::clock::Clock;
use crate::db::DbPool;
use crate::error::AppError;

/// What a daily job counted.
pub type Counts = Vec<(&'static str, u64)>;

/// The handle of a job.
pub struct JobRun;

impl JobRun {
    pub async fn stop(&self) {}
}

pub fn daily_job<R>(name: &str, is_on: bool, run: impl Fn() -> R + Send + Sync + 'static) -> JobRun
where
    R: Future<Output = Result<Counts, AppError>> + Send + 'static,
{
    let _ = (name, is_on, run);
    JobRun
}

pub fn worker<R>(
    name: &str,
    interval: Duration,
    run: impl Fn() -> R + Send + Sync + 'static,
) -> JobRun
where
    R: Future<Output = Result<(), AppError>> + Send + 'static,
{
    let _ = (name, interval, run);
    JobRun
}

/// A job at a time of Madrid that has not started.
pub struct NightJob;

pub fn at_madrid_time<R>(
    hour: u8,
    minute: u8,
    name: &str,
    work: impl Fn() -> R + Send + Sync + 'static,
) -> NightJob
where
    R: Future<Output = Result<(), AppError>> + Send + 'static,
{
    let _ = (hour, minute, name, work);
    NightJob
}

impl NightJob {
    pub fn start(self, clock: Clock) -> JobRun {
        let _ = clock;
        JobRun
    }
}

pub fn first_run_at(hour: u8, minute: u8, clock: Clock, bus_pool: DbPool) {
    let _ = (hour, minute, clock, bus_pool);
}

pub async fn with_lock<T>(
    pool: &DbPool,
    name: &str,
    work: impl Future<Output = Result<T, AppError>>,
) -> Result<Option<T>, AppError> {
    let _ = (pool, name);
    drop(work);
    Ok(None)
}
