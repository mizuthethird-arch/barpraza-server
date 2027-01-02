//! What the worker of a queue reads and writes in the table `queue_messages` of the bus.

use std::sync::Mutex;
use std::time::Duration;

use serde_json::Value;
use sqlx::QueryBuilder;
use sqlx::mysql::{MySql, MySqlConnection};
use time::PrimitiveDateTime;
use tokio::time::Instant;

use super::consumer::Mode;
use crate::db::DbPool;
use crate::error::AppError;
use crate::workers::lock;

/// How long an event belongs to the place that took it. The taking and the subscriber have 50 s
/// together, and the last step on the bus has 5 s.
const LEASE: Duration = Duration::from_secs(60);

/// When an event comes again after an error that was not the one of its subscriber. Later than the
/// other events, so that one that always fails there does not stop its queue.
const WAIT_AFTER_OWN_ERROR: Duration = Duration::from_secs(2);

/// The same for an event whose subscriber could not start in time. It held its place for 5 s, and the
/// place rests 1 s after it: with a wait of 2 s, two such events would take all the time of a queue.
pub(super) const WAIT_AFTER_NO_START: Duration = Duration::from_secs(30);

/// An event that a place has taken.
pub(super) struct Message {
    pub lease: Lease,
    pub event_type: String,
    pub payload: Value,
    /// The failed tries before this one.
    pub attempts: u32,
    /// By the clock of this process, a moment before the lease began.
    pub taken_at: Instant,
}

/// Names an event and the place that has it: after the end of a lease another place writes its own.
#[derive(Clone)]
pub(super) struct Lease {
    pub message_id: String,
    until: PrimitiveDateTime,
}

/// The event that a place has in work.
#[derive(Clone)]
pub(super) struct Taken {
    lease: Lease,
    /// When the event comes again after the place has given it back.
    pub wait: Duration,
}

pub(super) enum Next {
    Event(Message),
    /// No event may run now. The next one is due after this time, when there is one.
    Nothing(Option<Duration>),
}

/// Takes the next event of a queue. `taken` gets it before the COMMIT: when the answer of that is lost,
/// the place still knows what to give back.
pub(super) async fn take_next(
    bus: &DbPool,
    queue: &str,
    mode: Mode,
    taken: &Mutex<Option<Taken>>,
) -> Result<Next, AppError> {
    let taken_at = Instant::now();
    let mut transaction = bus.begin().await?;
    // One time for all statements: an event is due now or later, and never neither of the two.
    let now: PrimitiveDateTime = sqlx::query_scalar("SELECT NOW(3)")
        .fetch_one(&mut *transaction)
        .await?;
    let Some(message_id) = find_due(&mut transaction, queue, mode, now).await? else {
        let wait = wait_for_next(&mut transaction, queue, now).await?;
        return Ok(Next::Nothing(wait));
    };

    // Only now the payload: MySQL cannot sort a large one (error 1038).
    let (event_type, payload, attempts) = sqlx::query_as(
        "SELECT type, payload, attempts FROM queue_messages WHERE queue = ? AND message_id = ?",
    )
    .bind(queue)
    .bind(&message_id)
    .fetch_one(&mut *transaction)
    .await?;
    let lease = Lease {
        message_id,
        until: now + LEASE,
    };
    sqlx::query("UPDATE queue_messages SET leased_until = ? WHERE queue = ? AND message_id = ?")
        .bind(lease.until)
        .bind(queue)
        .bind(&lease.message_id)
        .execute(&mut *transaction)
        .await?;
    *lock(taken) = Some(Taken {
        lease: lease.clone(),
        wait: WAIT_AFTER_OWN_ERROR,
    });
    transaction.commit().await?;

    Ok(Next::Event(Message {
        lease,
        event_type,
        payload,
        attempts,
        taken_at,
    }))
}

/// Locks the first event that may run now, and returns its id.
async fn find_due(
    bus: &mut MySqlConnection,
    queue: &str,
    mode: Mode,
    now: PrimitiveDateTime,
) -> Result<Option<String>, AppError> {
    let mut query = QueryBuilder::<MySql>::new(
        "SELECT message_id FROM queue_messages message WHERE state = 'waiting' AND queue = ",
    );
    query.push_bind(queue);
    query.push(" AND next_attempt_at <= ").push_bind(now);
    query.push(" AND COALESCE(leased_until, next_attempt_at) <= ");
    query.push_bind(now);
    // Without an order key the comparison is never true, so such an event waits for no other one.
    match mode {
        Mode::One => {}
        Mode::PerOrder(_) => {
            query.push(
                " AND NOT EXISTS (SELECT 1 FROM queue_messages other
                     WHERE other.queue = message.queue AND other.order_key = message.order_key
                       AND other.state = 'waiting' AND other.leased_until > ",
            );
            query.push_bind(now).push(")");
        }
        Mode::HoldOrder => {
            query.push(
                " AND NOT EXISTS (SELECT 1 FROM queue_messages other
                     WHERE other.queue = message.queue AND other.order_key = message.order_key
                       AND other.state = 'waiting' AND other.seq < message.seq)",
            );
        }
    }
    query.push(" ORDER BY seq LIMIT 1 FOR UPDATE OF message SKIP LOCKED");
    Ok(query.build_query_scalar().fetch_optional(bus).await?)
}

/// The time until the next event becomes due. One that is due already and held back by its order does
/// not count: the worker would not rest.
async fn wait_for_next(
    bus: &mut MySqlConnection,
    queue: &str,
    now: PrimitiveDateTime,
) -> Result<Option<Duration>, AppError> {
    let due_at: Option<PrimitiveDateTime> = sqlx::query_scalar(
        "SELECT MIN(due_at) FROM (
             SELECT GREATEST(next_attempt_at, COALESCE(leased_until, next_attempt_at)) AS due_at
             FROM queue_messages WHERE queue = ? AND state = 'waiting') AS waiting
         WHERE due_at > ?",
    )
    .bind(queue)
    .bind(now)
    .fetch_one(bus)
    .await?;
    Ok(due_at.map(|due_at| (due_at - now).unsigned_abs()))
}

/// The event is done.
pub(super) async fn remove(bus: &DbPool, queue: &str, lease: &Lease) -> Result<(), AppError> {
    sqlx::query(
        "DELETE FROM queue_messages WHERE queue = ? AND message_id = ? AND leased_until = ?",
    )
    .bind(queue)
    .bind(&lease.message_id)
    .bind(lease.until)
    .execute(bus)
    .await?;
    Ok(())
}

/// The try has failed, and the event comes again after `wait`.
pub(super) async fn retry_after(
    bus: &DbPool,
    queue: &str,
    lease: &Lease,
    kind: &str,
    wait: Duration,
) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE queue_messages SET attempts = attempts + 1, last_error = ?,
             next_attempt_at = NOW(3) + INTERVAL ? SECOND, leased_until = NULL
         WHERE queue = ? AND message_id = ? AND leased_until = ?",
    )
    .bind(kind)
    .bind(wait.as_secs_f64())
    .bind(queue)
    .bind(&lease.message_id)
    .bind(lease.until)
    .execute(bus)
    .await?;
    Ok(())
}

/// The last try has failed: from now on the event waits for a person.
pub(super) async fn set_dead(
    bus: &DbPool,
    queue: &str,
    lease: &Lease,
    kind: &str,
) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE queue_messages SET attempts = attempts + 1, last_error = ?,
             state = 'dead', died_at = NOW(3), leased_until = NULL
         WHERE queue = ? AND message_id = ? AND leased_until = ?",
    )
    .bind(kind)
    .bind(queue)
    .bind(&lease.message_id)
    .bind(lease.until)
    .execute(bus)
    .await?;
    Ok(())
}

/// After an error of our own steps: the event comes again, and no try is counted.
pub(super) async fn give_back(bus: &DbPool, queue: &str, taken: &Taken) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE queue_messages
         SET next_attempt_at = NOW(3) + INTERVAL ? SECOND, leased_until = NULL
         WHERE queue = ? AND message_id = ? AND leased_until = ?",
    )
    .bind(taken.wait.as_secs())
    .bind(queue)
    .bind(&taken.lease.message_id)
    .bind(taken.lease.until)
    .execute(bus)
    .await?;
    Ok(())
}

pub(super) async fn clear_leases(bus: &DbPool) -> Result<(), AppError> {
    sqlx::query("UPDATE queue_messages SET leased_until = NULL WHERE leased_until IS NOT NULL")
        .execute(bus)
        .await?;
    Ok(())
}
