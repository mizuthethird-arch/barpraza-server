//! The rule of a daily moment, for the night jobs and for the daily jobs with `first_run_at`.

use std::time::Duration;

use time::{OffsetDateTime, Time};

use super::StopSignal;
use crate::clock::Clock;
use crate::time::{madrid_date, madrid_instant};

/// How often a job looks at its clock. One long sleep would miss a clock that is set, and a machine
/// that sleeps.
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// A time of day in Madrid, and what a job has seen of it.
pub(super) struct DailyMoments {
    time: Time,
    last_look: OffsetDateTime,
}

impl DailyMoments {
    /// `start` counts as the first look, so a server that starts at 06:01 waits for the next 06:00.
    pub(super) fn new(time: Time, start: OffsetDateTime) -> Self {
        Self {
            time,
            last_look: start,
        }
    }

    /// The newest moment, when it has come since the last look. Of several ones that a machine has
    /// slept through, this is the last. `now` becomes the last look, also when the clock went back.
    pub(super) fn look(&mut self, now: OffsetDateTime) -> Option<OffsetDateTime> {
        let newest = self.newest_moment(now);
        let has_come = newest > self.last_look;
        self.last_look = now;
        has_come.then_some(newest)
    }

    /// Leaves out the moments that passed during a run.
    pub(super) fn end_run(&mut self, now: OffsetDateTime) {
        self.last_look = now;
    }

    /// The newest moment at or before `now`.
    fn newest_moment(&self, now: OffsetDateTime) -> OffsetDateTime {
        let today = madrid_date(now);
        let moment = madrid_instant(today, self.time);
        if moment <= now {
            return moment;
        }
        madrid_instant(today.saturating_sub(time::Duration::DAY), self.time)
    }
}

/// The time of day that a job names. It has no error: 24:10 is 00:10.
pub(super) fn time_of_day(hour: u8, minute: u8) -> Time {
    Time::MIDNIGHT + time::Duration::hours(hour.into()) + time::Duration::minutes(minute.into())
}

/// Shows `is_due` the clock every second until it says yes. False when the job should stop.
pub(super) async fn wait_until_due(
    clock: &Clock,
    stop: &StopSignal,
    is_due: impl Fn(OffsetDateTime) -> bool,
) -> bool {
    while stop.wait(LOOK_EVERY).await {
        if is_due(clock.now()) {
            return true;
        }
    }
    false
}
