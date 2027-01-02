//! What the tests of the jobs share: a clock that they set, and a list of the runs.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kernel::clock::FixedClock;
use kernel::workers::lock;
use kernel::{AppError, Clock};
use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio::time::sleep;

/// In the text of every error and panic of the tests. It must not be in the log.
pub const SECRET: &str = "leak-me";
pub const WARN: u64 = 40;
pub const ERROR: u64 = 50;

pub fn at(text: &str) -> OffsetDateTime {
    OffsetDateTime::parse(text, &Rfc3339).expect("the time is RFC 3339")
}

/// A clock that the test sets, and the runs of its jobs: the name and the time of this clock.
#[derive(Clone)]
pub struct Stage {
    pub clock: FixedClock,
    runs: Arc<Mutex<Vec<(String, OffsetDateTime)>>>,
}

impl Stage {
    pub fn new(start: &str) -> Self {
        Self {
            clock: FixedClock::new(at(start)),
            runs: Arc::default(),
        }
    }

    pub fn clock(&self) -> Clock {
        Clock::Fixed(self.clock.clone())
    }

    /// Notes a run that begins now.
    pub fn note(&self, name: &str) {
        let now = self.clock().now();
        lock(&self.runs).push((name.to_string(), now));
    }

    pub fn runs(&self) -> Vec<(String, OffsetDateTime)> {
        lock(&self.runs).clone()
    }

    /// Sets the clock and waits a little longer than a second, so that each job looks at it.
    pub async fn look_at(&self, time: &str) {
        self.clock.set(at(time));
        a_look().await;
    }
}

/// A job looks at its clock once a second.
pub async fn a_look() {
    sleep(Duration::from_millis(1_100)).await;
}

/// An error with the secret in its cause.
pub fn broken() -> AppError {
    AppError::internal(SECRET.into())
}

/// The lines with this message and this job.
pub fn lines_of<'a>(lines: &'a [Value], message: &str, job: &str) -> Vec<&'a Value> {
    let of_job = |line: &&Value| line["msg"] == message && line["job"] == job;
    lines.iter().filter(of_job).collect()
}

/// For each of these lines its level and the code of its error.
pub fn failures(lines: &[Value], message: &str, job: &str) -> Vec<(Value, Value)> {
    let lines = lines_of(lines, message, job).into_iter();
    lines
        .map(|line| (line["level"].clone(), line["error"].clone()))
        .collect()
}

pub fn has_secret(lines: &[Value]) -> bool {
    lines.iter().any(|line| line.to_string().contains(SECRET))
}
