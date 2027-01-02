//! Jobs at a time of Madrid.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use time::{Date, OffsetDateTime, Time};

use super::moments::{DailyMoments, time_of_day, wait_until_due};
use super::{JobRun, run_once, start_job};
use crate::clock::Clock;
use crate::error::AppError;
use crate::time::madrid_date;
use crate::workers::lock;

/// A job at a time of Madrid that has not started.
pub struct NightJob {
    start: Box<dyn FnOnce(Clock) -> JobRun + Send>,
}

impl NightJob {
    /// `clock` says when it is time. This call is the first look at it.
    pub fn start(self, clock: Clock) -> JobRun {
        (self.start)(clock)
    }
}

/// Runs `work` every day at this time of Madrid, and never twice for one date while the server runs.
/// A server that starts later waits for the next day. After a run that fails the next one comes at
/// the next day too. A machine that slept through the time runs the job once when it wakes, and a
/// time that passes during a run is left out.
pub fn at_madrid_time<R>(
    hour: u8,
    minute: u8,
    name: &str,
    work: impl Fn() -> R + Send + Sync + 'static,
) -> NightJob
where
    R: Future<Output = Result<(), AppError>> + Send + 'static,
{
    let time = time_of_day(hour, minute);
    let name = name.to_string();
    NightJob {
        start: Box::new(move |clock| start_night_job(time, &name, clock, Arc::new(work))),
    }
}

struct Nights {
    moments: DailyMoments,
    /// The dates in Madrid whose run has started. All of them and not only the last: a clock can go
    /// back by more than a day. It grows by one date a day.
    dates: HashSet<Date>,
}

impl Nights {
    fn is_due(&mut self, now: OffsetDateTime) -> bool {
        // The date of the moment and not of the run: a run that is made up later must not take the
        // place of the one of that day.
        let moment = self.moments.look(now);
        moment.is_some_and(|moment| self.dates.insert(madrid_date(moment)))
    }
}

fn start_night_job<R>(
    time: Time,
    name: &str,
    clock: Clock,
    work: Arc<impl Fn() -> R + Send + Sync + 'static>,
) -> JobRun
where
    R: Future<Output = Result<(), AppError>> + Send + 'static,
{
    let job = name.to_string();
    let nights = Arc::new(Mutex::new(Nights {
        moments: DailyMoments::new(time, clock.now()),
        dates: HashSet::new(),
    }));
    start_job(name, move |stop| {
        let (job, work) = (job.clone(), work.clone());
        let (clock, nights) = (clock.clone(), nights.clone());
        async move {
            if !wait_until_due(&clock, &stop, |now| lock(&nights).is_due(now)).await {
                return;
            }
            if let Err(error) = run_once(work).await {
                // The code and not the text, which can hold personal data.
                tracing::error!(job, error = error.code.as_str(), "night job failed");
            }
            lock(&nights).moments.end_run(clock.now());
        }
    })
}
