//! Gives the events of a queue to its subscriber, each one in a transaction of its own.

use std::sync::Arc;
use std::time::Duration;

use contracts::events::EventEnvelope;

use super::attempt::{Failure, Tried, run_attempt};
use super::queue_rows;
pub use super::queue_worker::Consumer;
use super::queue_worker::{self, Delivery, Handler};
use crate::db::{DbFuture, DbPool, Tx, with_transaction};
use crate::error::AppError;

const MYSQL_DOUBLE_KEY: u16 = 1062;

/// The waits of a queue in seconds. An order that holds its later events back must not wait long.
const WAITS: [u64; 4] = [1, 10, 60, 300];
const WAITS_OF_HOLD_ORDER: [u64; 4] = [1, 2, 5, 10];

/// Handles one event. What it writes in `tx` is kept together with the note that the event was
/// handled, or not at all. The text of its error goes to the log, so it holds no data of a person.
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
        let waits = match mode {
            Mode::One | Mode::PerOrder(_) => WAITS,
            Mode::HoldOrder => WAITS_OF_HOLD_ORDER,
        };
        Self {
            name: name.to_string(),
            pool,
            bus,
            mode,
            waits: waits.map(Duration::from_secs).into(),
            is_paused: false,
        }
    }
}

/// Starts the worker of a queue.
pub fn consume(queue: Queue, subscriber: Subscriber) -> Consumer {
    let handler = WithInbox {
        pool: queue.pool,
        waits: queue.waits,
        subscriber,
    };
    queue_worker::start(&queue.name, queue.bus, queue.mode, queue.is_paused, handler)
}

/// Gives every event back that the process before had in work. For the server, before it starts the
/// first worker.
pub async fn clear_leases(bus: &DbPool) -> Result<(), AppError> {
    queue_rows::clear_leases(bus).await
}

/// Calls the subscriber in a transaction that also notes the event in the inbox of the module.
struct WithInbox {
    pool: DbPool,
    waits: Vec<Duration>,
    subscriber: Subscriber,
}

impl Handler for WithInbox {
    fn handle(&self, delivery: Delivery) -> DbFuture<'static, Tried> {
        let (pool, subscriber) = (self.pool.clone(), self.subscriber.clone());
        let Delivery {
            message_id,
            event,
            taken_at,
        } = delivery;
        Box::pin(run_attempt(taken_at, move |watch| async move {
            with_transaction(&pool, |tx| {
                Box::pin(async move {
                    if is_repeat(&message_id, tx).await? {
                        return Ok(());
                    }
                    watch.run(async { subscriber(&event, tx).await }).await
                })
            })
            .await
        }))
    }

    fn wait_after(&self, _: &Failure, attempts: u32) -> Option<Duration> {
        let number = usize::try_from(attempts).ok()?;
        self.waits.get(number).copied()
    }
}

/// Notes the event in the inbox. True when it was there already: a delivery before this one was saved.
///
/// Not `INSERT IGNORE` with the number of changed rows: sqlx asks MySQL for the found rows, so a
/// repeat counts as one too.
async fn is_repeat(message_id: &str, tx: &mut Tx<'_>) -> Result<bool, AppError> {
    let result = sqlx::query("INSERT INTO inbox (message_id) VALUES (?)")
        .bind(message_id)
        .execute(&mut **tx)
        .await
        .map_err(AppError::from);
    match result {
        Ok(_) => Ok(false),
        Err(error) if error.mysql_code() == Some(MYSQL_DOUBLE_KEY) => Ok(true),
        Err(error) => Err(error),
    }
}
