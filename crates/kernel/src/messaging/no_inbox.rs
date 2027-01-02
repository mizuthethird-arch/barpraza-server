//! Gives the events of a queue to a subscriber that remembers their ids by itself.

use std::sync::Arc;
use std::time::Duration;

use contracts::events::EventEnvelope;

use super::attempt::{Failure, INVALID_EVENT, Tried, UNKNOWN_EVENT, run_attempt};
use super::consumer::{Consumer, Mode};
use super::queue_worker::{self, Delivery, Handler};
use crate::db::{DbFuture, DbPool};

/// Handles one event, without a transaction. The same event can come again. The text of its error goes
/// to the log, so it holds no data of a person.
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
    subscriber: PlainSubscriber,
    on_back: impl Fn() + Send + Sync + 'static,
) -> Consumer {
    let handler = WithoutInbox {
        subscriber,
        retry_every: queue.retry_every,
        on_back,
    };
    queue_worker::start(&queue.name, queue.bus, Mode::One, queue.is_paused, handler)
}

struct WithoutInbox<F> {
    subscriber: PlainSubscriber,
    retry_every: Duration,
    on_back: F,
}

impl<F: Fn() + Send + Sync + 'static> Handler for WithoutInbox<F> {
    fn handle(&self, delivery: Delivery) -> DbFuture<'static, Tried> {
        let subscriber = self.subscriber.clone();
        let Delivery {
            event, taken_at, ..
        } = delivery;
        Box::pin(run_attempt(taken_at, move |watch| async move {
            watch.run(async { subscriber(&event).await }).await
        }))
    }

    fn wait_after(&self, failure: &Failure, _: u32) -> Option<Duration> {
        let is_bad_event = [INVALID_EVENT, UNKNOWN_EVENT].contains(&failure.kind);
        (!is_bad_event).then_some(self.retry_every)
    }

    fn on_back(&self) {
        (self.on_back)();
    }
}
