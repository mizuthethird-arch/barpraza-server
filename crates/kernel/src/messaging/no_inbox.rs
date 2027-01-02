//! Gives the events of a queue to a subscriber that remembers their ids by itself.

use std::sync::Arc;
use std::time::Duration;

use contracts::events::EventEnvelope;

use crate::db::{DbFuture, DbPool};
use crate::messaging::consumer::{Consumer, Mode, Queue, consume};

/// Handles one event, without a transaction. The same event can come again.
///
/// Written as `Arc::new(|event| Box::pin(async move { ... }))`.
pub type PlainSubscriber = Arc<dyn Fn(&EventEnvelope) -> DbFuture<'_, ()> + Send + Sync>;

/// A queue whose module has no inbox.
pub struct PlainQueue {
    /// For example `realtime.events`.
    pub name: String,
    /// From `create_bus_pool`.
    pub bus: DbPool,
    /// The wait after each failed try.
    pub retry_every: Duration,
    /// From `BUS_PAUSED_QUEUES`: the worker takes nothing, and the events wait.
    pub is_paused: bool,
}

/// Starts the worker of a queue, in `Mode::One`. An event that fails comes again after
/// `retry_every`, without an end, and a bad one is dead at once. `on_back` runs each time the bus
/// answers again after an outage, also after one at the start: events may have been late.
pub fn consume_without_inbox(
    queue: PlainQueue,
    _subscriber: PlainSubscriber,
    _on_back: impl Fn() + Send + Sync + 'static,
) -> Consumer {
    // Not built: a worker that takes nothing.
    let queue = Queue {
        is_paused: true,
        ..Queue::new(&queue.name, queue.bus.clone(), queue.bus, Mode::One)
    };
    consume(queue, Arc::new(|_, _| Box::pin(async { Ok(()) })))
}
