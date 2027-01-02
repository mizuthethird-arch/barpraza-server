//! The dead messages: a person looks at them, tries them again or removes them.

use time::OffsetDateTime;

use crate::db::DbPool;
use crate::error::AppError;

/// A dead message without its payload, which can hold personal data.
#[derive(Debug, PartialEq)]
pub struct DeadMessage {
    pub queue: String,
    pub id: String,
    pub event_type: String,
    pub order_key: Option<String>,
    pub attempts: u32,
    /// The kind of the last error, for example `internal`.
    pub last_error: Option<String>,
    pub died_at: OffsetDateTime,
}

/// How many dead messages there are in all queues.
pub async fn count(_bus: &DbPool) -> Result<i64, AppError> {
    not_built()
}

/// The dead messages of a queue, in the order of `seq`.
pub async fn list(_bus: &DbPool, _queue: &str) -> Result<Vec<DeadMessage>, AppError> {
    not_built()
}

/// Gives a dead message to its subscriber again, with all its tries. `NotFound` when the queue has
/// no dead message with this id.
pub async fn retry(_bus: &DbPool, _queue: &str, _id: &str) -> Result<(), AppError> {
    not_built()
}

/// Deletes a dead message. `NotFound` when the queue has no dead message with this id.
pub async fn remove(_bus: &DbPool, _queue: &str, _id: &str) -> Result<(), AppError> {
    not_built()
}

/// Empties the name, the phone, the email and the link to the export in the waiting and the dead
/// events of a person. It compares ids and never text. A guest has only orders and no id.
/// Returns the number of changed events.
pub async fn forget_person(
    _bus: &DbPool,
    _customer_id: Option<&str>,
    _order_ids: &[String],
) -> Result<u64, AppError> {
    not_built()
}

fn not_built<T>() -> Result<T, AppError> {
    Err(AppError::internal("not built".into()))
}
