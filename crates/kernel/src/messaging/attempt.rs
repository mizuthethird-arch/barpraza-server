//! One try of a subscriber: its limit, and which errors count as a failed try.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use contracts::events::EventError;
use tokio::time::{Instant, timeout_at};

use crate::error::AppError;
use crate::events::UnknownEvent;
use crate::workers::{guarded, lock};

/// From the taking of the event to the end of its transaction. With the two steps on the bus it stays
/// under the lease.
const LIMIT: Duration = Duration::from_secs(50);

pub(super) const INVALID_EVENT: &str = "invalid_event";
pub(super) const UNKNOWN_EVENT: &str = "unknown_event";

/// Why a try failed.
pub(super) struct Failure {
    /// For the bus. It is never a text of an error, which can hold personal data.
    pub kind: &'static str,
    /// For the log.
    pub cause: String,
}

/// The end of a try that counts. An error of our own steps is an `AppError` beside it.
pub(super) type Tried = Result<(), Failure>;

impl Failure {
    fn of(error: &AppError) -> Self {
        let is_unknown = error
            .cause()
            .is_some_and(|cause| cause.is::<UnknownEvent>());
        let kind = if is_unknown {
            UNKNOWN_EVENT
        } else {
            error.code.as_str()
        };
        Self {
            kind,
            cause: error.cause_text(),
        }
    }

    /// An event that does not fit the contracts.
    pub fn of_bad_event(error: &EventError) -> Self {
        let kind = match error {
            EventError::UnknownType(_) | EventError::NoStruct(_) => UNKNOWN_EVENT,
            _ => INVALID_EVENT,
        };
        Self {
            kind,
            cause: error.to_string(),
        }
    }
}

/// How far the work on an event has come.
#[derive(Clone, Copy, Default)]
enum Phase {
    /// The subscriber was not called yet.
    #[default]
    Before,
    Runs,
    Failed,
    /// The subscriber has done its part, and what it wrote is not saved yet.
    Done,
}

/// Runs the subscriber and remembers its phase for `run_attempt`.
#[derive(Clone, Default)]
pub(super) struct Watch(Arc<Mutex<Phase>>);

impl Watch {
    pub async fn run(
        &self,
        subscriber: impl Future<Output = Result<(), AppError>>,
    ) -> Result<(), AppError> {
        *lock(&self.0) = Phase::Runs;
        let result = subscriber.await;
        *lock(&self.0) = if result.is_ok() {
            Phase::Done
        } else {
            Phase::Failed
        };
        result
    }
}

/// Runs `work`, which calls the subscriber through its `Watch`.
///
/// The limit ends the work from outside. Inside of the transaction a ROLLBACK would follow, and that
/// waits for a statement that hangs.
pub(super) async fn run_attempt<W>(
    taken_at: Instant,
    work: impl FnOnce(Watch) -> W,
) -> Result<Tried, AppError>
where
    W: Future<Output = Result<(), AppError>> + Send + 'static,
{
    let watch = Watch::default();
    let result = timeout_at(taken_at + LIMIT, guarded(work(watch.clone()))).await;
    let phase = *lock(&watch.0);
    match (result, phase) {
        (Ok(Ok(())), _) => Ok(Ok(())),
        // It was called and never returned.
        (Ok(Err(_)), Phase::Runs) => Ok(Err(Failure {
            kind: "panic",
            cause: "panic".to_string(),
        })),
        (Ok(Err(error)), Phase::Failed) => Ok(Err(Failure::of(&error))),
        (Err(_), Phase::Runs | Phase::Failed) => Ok(Err(Failure {
            kind: "timeout",
            cause: format!("no end after {LIMIT:?}"),
        })),
        (Ok(Err(error)), Phase::Before | Phase::Done) => Err(error),
        (Err(_), Phase::Before | Phase::Done) => {
            let cause = format!("the database of the module gave no answer for {LIMIT:?}");
            Err(AppError::internal(cause.into()))
        }
    }
}
