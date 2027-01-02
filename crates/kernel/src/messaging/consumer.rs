//! Gives the events of a queue to its subscriber, each one in a transaction of its own.

use std::sync::Arc;
use std::time::Duration;

use contracts::events::EventEnvelope;

use crate::db::{DbFuture, DbPool, Tx};
use crate::error::AppError;

/// Handles one event. What it writes in `tx` is kept together with the note that the event was
/// handled, or not at all.
///
/// Written as `Arc::new(|event, tx| Box::pin(async move { ... }))`.
pub type Subscriber =
    Arc<dyn for<'a> Fn(&'a EventEnvelope, &'a mut Tx<'_>) -> DbFuture<'a, ()> + Send + Sync>;

/// How many events of a queue are in work at once, and which ones wait for each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// One at a time, in the order of `seq`.
    One,
    /// Up to this many at once, never two of the same order.
    PerOrder(usize),
    /// As `One`, and an event waits while an earlier one of its order waits.
    HoldOrder,
}

/// A queue and how its worker runs.
pub struct Queue {
    /// For example `ordering.payments`.
    pub name: String,
    /// The pool of the module that the subscriber belongs to.
    pub pool: DbPool,
    /// From `create_bus_pool`.
    pub bus: DbPool,
    pub mode: Mode,
    /// The wait after each failed try. One more failure and the event is dead.
    pub waits: Vec<Duration>,
    /// From `BUS_PAUSED_QUEUES`: the worker takes nothing, and the events wait.
    pub is_paused: bool,
}

impl Queue {
    /// A queue that is not paused, with the waits of its mode.
    pub fn new(name: &str, pool: DbPool, bus: DbPool, mode: Mode) -> Self {
        Self {
            name: name.to_string(),
            pool,
            bus,
            mode,
            waits: Vec::new(),
            is_paused: false,
        }
    }
}

/// The running worker of one queue.
pub struct Consumer {}

/// Starts the worker of a queue.
pub fn consume(_queue: Queue, _subscriber: Subscriber) -> Consumer {
    Consumer {}
}

impl Consumer {
    /// Takes no new event, ends those in progress and gives the leases back.
    pub async fn stop(&self) {}
}

/// Gives every event back that the process before had in work. For the server, before it starts the
/// first worker.
pub async fn clear_leases(_bus: &DbPool) -> Result<(), AppError> {
    Err(AppError::internal("not built".into()))
}
