//! Jobs that run once a day, and the time of day that the server gives them.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Map, Value};
use time::{OffsetDateTime, Time};
use tokio::sync::OnceCell;
use tokio::time::{Instant, timeout};

use super::moments::{DailyMoments, time_of_day, wait_until_due};
use super::{DATABASE_LIMIT, JobRun, run_once, start_job};
use crate::clock::Clock;
use crate::db::DbPool;
use crate::error::AppError;
use crate::workers::lock;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// What a daily job counted.
pub type Counts = Vec<(&'static str, u64)>;

/// The setting of `first_run_at` for the next daily job. None until somebody calls it.
static NEXT_PLACE: Mutex<Option<Place>> = Mutex::new(None);

/// When a daily job of the server runs, and where its last run is written.
#[derive(Clone)]
struct Place {
    time: Time,
    /// From the start to the first run of a job without a run in the last day.
    wait: time::Duration,
    clock: Clock,
    bus_pool: DbPool,
}

/// Gives the daily jobs a time of day in Madrid: the first one that is on runs at this time, and
/// each further one a minute after the one before. Without a good run in the last 24 hours a job also
/// runs an hour after the start, plus the same minutes. When its time comes first, that run is the
/// only one.
///
/// It is a setting of the whole process: call it in `main` before the jobs start. A job that was
/// made before keeps what it has. A second call replaces the first and begins to count again.
pub fn first_run_at(hour: u8, minute: u8, clock: Clock, bus_pool: DbPool) {
    *lock(&NEXT_PLACE) = Some(Place {
        time: time_of_day(hour, minute),
        wait: time::Duration::HOUR,
        clock,
        bus_pool,
    });
}

/// The place of this job. The next one gets a minute more.
fn take_place() -> Option<Place> {
    let mut next = lock(&NEXT_PLACE);
    let next = next.as_mut()?;
    let place = next.clone();
    next.time += time::Duration::MINUTE;
    next.wait += time::Duration::MINUTE;
    Some(place)
}

/// Runs `run` once a day and logs what it counted. After `first_run_at` it has a time of day.
/// Without that it runs at once and then 24 h after the start of the run before. A run that fails
/// waits for the next day.
pub fn daily_job<R>(name: &str, is_on: bool, run: impl Fn() -> R + Send + Sync + 'static) -> JobRun
where
    R: Future<Output = Result<Counts, AppError>> + Send + 'static,
{
    if !is_on {
        tracing::warn!(job = name, "daily job is off");
        return JobRun { running: None };
    }
    match take_place() {
        Some(place) => run_at_place(name, place, Arc::new(run)),
        None => run_from_now_on(name, Arc::new(run)),
    }
}

/// Runs the job once and logs how it went. True when it ended well.
async fn run_and_log<R>(job: &str, run: Arc<impl Fn() -> R + Send + Sync + 'static>) -> bool
where
    R: Future<Output = Result<Counts, AppError>> + Send + 'static,
{
    match run_once(run).await {
        Ok(counts) => {
            let counts = counts.into_iter();
            let counts: Map<_, _> = counts
                .map(|(what, n)| (what.to_string(), n.into()))
                .collect();
            let counts = Value::Object(counts);
            // The logger writes a text that is a JSON object as that object.
            tracing::info!(job, %counts, "daily job ran");
            true
        }
        Err(error) => {
            // The code and not the text, which can hold personal data.
            tracing::error!(job, error = error.code.as_str(), "daily job failed");
            false
        }
    }
}

/// The form without `first_run_at`, by the clock of tokio.
fn run_from_now_on<R>(name: &str, run: Arc<impl Fn() -> R + Send + Sync + 'static>) -> JobRun
where
    R: Future<Output = Result<Counts, AppError>> + Send + 'static,
{
    let job = name.to_string();
    let next_run = Arc::new(Mutex::new(Instant::now()));
    start_job(name, move |stop| {
        let (job, run, next_run) = (job.clone(), run.clone(), next_run.clone());
        async move {
            // Zero when the run before lasted longer than a day.
            let wait = lock(&next_run).duration_since(Instant::now());
            if !stop.wait(wait).await {
                return;
            }
            *lock(&next_run) = Instant::now() + DAY;
            run_and_log(&job, run).await;
        }
    })
}

/// When a daily job of the server is due.
struct Days {
    moments: DailyMoments,
    /// The run an hour after the start. None when the job does not need it, and after its first run.
    extra_run: Option<OffsetDateTime>,
}

impl Days {
    fn is_due(&mut self, now: OffsetDateTime) -> bool {
        let is_daily = self.moments.look(now).is_some();
        let is_extra = self.extra_run.is_some_and(|time| time <= now);
        let is_due = is_daily || is_extra;
        if is_due {
            self.extra_run = None;
        }
        is_due
    }
}

/// The form after `first_run_at`.
fn run_at_place<R>(
    name: &str,
    place: Place,
    run: Arc<impl Fn() -> R + Send + Sync + 'static>,
) -> JobRun
where
    R: Future<Output = Result<Counts, AppError>> + Send + 'static,
{
    let Place {
        time,
        wait,
        clock,
        bus_pool,
    } = place;
    let start = clock.now();
    let job = name.to_string();
    let days = Arc::new(Mutex::new(Days {
        moments: DailyMoments::new(time, start),
        extra_run: Some(start + wait),
    }));
    let bus_is_read = Arc::new(OnceCell::new());
    start_job(name, move |stop| {
        let (job, run, days) = (job.clone(), run.clone(), days.clone());
        let (clock, bus_pool) = (clock.clone(), bus_pool.clone());
        let bus_is_read = bus_is_read.clone();
        async move {
            // Only once: later the row tells of the runs of this process too.
            let read_bus = async || {
                if ran_in_the_last_day(&bus_pool, &job, start).await {
                    lock(&days).extra_run = None;
                }
            };
            bus_is_read.get_or_init(read_bus).await;

            if !wait_until_due(&clock, &stop, |now| lock(&days).is_due(now)).await {
                return;
            }
            let run_start = clock.now();
            if run_and_log(&job, run).await {
                write_last_run(&bus_pool, &job, run_start).await;
            }
            lock(&days).moments.end_run(clock.now());
        }
    })
}

/// A row later than `start` counts as none, because a clock that was wrong can have written it. So
/// does a row that cannot be read.
async fn ran_in_the_last_day(bus: &DbPool, job: &str, start: OffsetDateTime) -> bool {
    let read =
        sqlx::query_scalar::<_, OffsetDateTime>("SELECT last_run_at FROM job_runs WHERE name = ?")
            .bind(job)
            .fetch_optional(bus);
    match timeout(DATABASE_LIMIT, read).await {
        Ok(Ok(Some(last_run))) => start - time::Duration::DAY <= last_run && last_run <= start,
        Ok(Ok(None)) => false,
        _ => {
            tracing::warn!(job, "the last run of the job cannot be read");
            false
        }
    }
}

/// Without this row the job can run once too often after the next start. That does less harm than a
/// job that ends, so an error is only logged.
async fn write_last_run(bus: &DbPool, job: &str, run_start: OffsetDateTime) {
    let write = sqlx::query(
        "INSERT INTO job_runs (name, last_run_at) VALUES (?, ?) AS new
         ON DUPLICATE KEY UPDATE last_run_at = new.last_run_at",
    )
    .bind(job)
    .bind(run_start)
    .execute(bus);
    if !matches!(timeout(DATABASE_LIMIT, write).await, Ok(Ok(_))) {
        tracing::warn!(job, "the last run of the job cannot be written");
    }
}
