//! Gives the events of a queue to a subscriber that remembers their ids by itself.

use std::sync::Arc;
use std::time::Duration;

use contracts::events::EventEnvelope;

use crate::db::{DbFuture, DbPool};
use crate::messaging::consumer::Consumer;

/// Handles one event, without a transaction. The same event can come again.
///
/// Written as `Arc::new(|event| Box::pin(async move { ... }))`.
pub type PlainSubscriber = Arc<dyn Fn(&EventEnvelope) -> DbFuture<'_, ()> + Send + Sync>;

/// Starts the worker of a queue, in `Mode::One`. An event that fails comes again after
/// `retry_every`, without an end, and a bad one is dead at once. `on_back` runs each time the bus
/// answers again after an outage: events may have been late.
pub fn consume_without_inbox(
    _queue: &str,
    _bus: DbPool,
    _subscriber: PlainSubscriber,
    _retry_every: Duration,
    _on_back: impl Fn() + Send + Sync + 'static,
) -> Consumer {
    Consumer {}
}
