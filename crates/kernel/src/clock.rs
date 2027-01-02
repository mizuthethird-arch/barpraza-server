//! The time of day, which a test can set.

use std::time::Duration;

use time::OffsetDateTime;

#[derive(Clone)]
pub enum Clock {
    System,
    Fixed(FixedClock),
}

impl Clock {
    /// The time in UTC.
    pub fn now(&self) -> OffsetDateTime {
        OffsetDateTime::UNIX_EPOCH
    }
}

/// A clock that stands still until somebody moves it. A copy shares its time.
#[derive(Clone)]
pub struct FixedClock;

impl FixedClock {
    pub fn new(now: OffsetDateTime) -> Self {
        let _ = now;
        Self
    }

    pub fn set(&self, now: OffsetDateTime) {
        let _ = now;
    }

    pub fn advance(&self, by: Duration) {
        let _ = by;
    }
}
