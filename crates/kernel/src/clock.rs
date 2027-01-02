//! The time of day, which a test can set.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use time::{OffsetDateTime, UtcOffset};

use crate::workers::lock;

#[derive(Clone)]
pub enum Clock {
    System,
    Fixed(FixedClock),
}

impl Clock {
    /// The time in UTC.
    pub fn now(&self) -> OffsetDateTime {
        match self {
            Self::System => OffsetDateTime::now_utc(),
            Self::Fixed(clock) => lock(&clock.now).to_offset(UtcOffset::UTC),
        }
    }
}

/// A clock that stands still until somebody moves it. A copy shares its time.
#[derive(Clone)]
pub struct FixedClock {
    now: Arc<Mutex<OffsetDateTime>>,
}

impl FixedClock {
    pub fn new(now: OffsetDateTime) -> Self {
        Self {
            now: Arc::new(Mutex::new(now)),
        }
    }

    pub fn set(&self, now: OffsetDateTime) {
        *lock(&self.now) = now;
    }

    pub fn advance(&self, by: Duration) {
        *lock(&self.now) += by;
    }
}
