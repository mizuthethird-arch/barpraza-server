//! Copies the events of an outbox to the queues on the bus.
//!
//! The bus commits first, then the events are marked as published. The other way round a crash
//! between the two would lose an event. This way the same events are copied again: a message that is
//! still there stays as it is, and one that its worker has removed comes a second time.
//!
//! The relay does not step over an event that the bus refuses and never gives one up. It holds up
//! its whole batch and all later events of the module, and the log names the cause once. The relay
//! calls no subscriber: that is the worker of each queue.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use sqlx::mysql::{MySql, MySqlConnection};
use sqlx::{Connection, QueryBuilder};
use tokio::sync::Notify;
use tokio::time::{Instant, sleep};

use crate::db::DbPool;
use crate::error::{AppError, ErrorCode};
use crate::workers::{Worker, lock, supervise};

/// The pause between two rounds.
const PAUSE: Duration = Duration::from_millis(250);
const CLEAN_UP_EVERY: Duration = Duration::from_secs(60 * 60);

const MYSQL_NO_SUCH_TABLE: u16 = 1146;

/// Each statement deletes one portion of a table and runs until nothing is left.
const CLEAN_UPS: [&str; 3] = [
    "DELETE FROM outbox WHERE published_at < NOW(3) - INTERVAL 7 DAY LIMIT 1000",
    "DELETE FROM inbox WHERE received_at < NOW(3) - INTERVAL 30 DAY LIMIT 1000",
    "DELETE FROM idempotency_keys WHERE expires_at < NOW(3) LIMIT 1000",
];

/// The running relay of one module.
pub struct Relay {
    worker: Worker,
}

/// Starts the worker `relay.<module>`. `subscriptions` maps an event type to its queues.
pub fn start_relay(
    module: &str,
    pool: DbPool,
    bus: DbPool,
    subscriptions: HashMap<String, Vec<String>>,
) -> Relay {
    let copier = Arc::new(Copier {
        pool,
        bus,
        subscriptions,
        progress: Mutex::default(),
    });
    let worker = supervise(&format!("relay.{module}"), move || {
        let copier = copier.clone();
        async move { copier.run_round().await }
    });
    Relay { worker }
}

impl Relay {
    /// Ends the relay after the round in progress.
    pub async fn stop(&self) {
        self.worker.stop().await;
    }
}

/// Wakes the worker of a queue when the relay has copied an event to it. A signal is kept until a
/// worker waits for it.
pub fn signal(queue: &str) -> Arc<Notify> {
    static SIGNALS: Mutex<BTreeMap<String, Arc<Notify>>> = Mutex::new(BTreeMap::new());
    lock(&SIGNALS).entry(queue.to_string()).or_default().clone()
}

/// What all rounds of one relay share.
struct Copier {
    pool: DbPool,
    bus: DbPool,
    subscriptions: HashMap<String, Vec<String>>,
    progress: Mutex<Progress>,
}

#[derive(Default)]
struct Progress {
    /// The newest batch failed.
    is_down: bool,
    cleaned_at: Option<Instant>,
}

/// A row of the outbox.
struct Event {
    id: String,
    event_type: String,
    payload: Value,
}

impl Copier {
    async fn run_round(&self) {
        let result = self.copy_batch().await;
        self.log_change(&result);
        // After an error the clean-up stays due. When the database of the module is lost, it would
        // wait 5 seconds more, and `stop()` with it.
        if result.is_ok() && self.starts_clean_up() {
            clean_up(&self.pool).await;
        }
        sleep(PAUSE).await;
    }

    /// Copies up to 100 events. READ COMMITTED, because the gap locks of the default level would
    /// make the writers of the module wait.
    async fn copy_batch(&self) -> Result<(), AppError> {
        let mut connection = self.pool.acquire().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL READ COMMITTED")
            .execute(&mut *connection)
            .await?;
        let mut transaction = connection.begin().await?;
        let events = read_batch(&mut transaction).await?;
        if events.is_empty() {
            return Ok(());
        }

        if let Err(error) = self.publish(&mut transaction, &events).await {
            // The error of the batch is the one to tell. When this fails too, only the count of the
            // attempts is lost.
            let _ = count_attempt(&mut transaction, &events).await;
            let _ = transaction.commit().await;
            return Err(error);
        }
        transaction.commit().await?;
        for queue in self.queues_of(&events) {
            signal(queue).notify_one();
        }
        Ok(())
    }

    /// Copies the events and marks them, in this order.
    async fn publish(
        &self,
        outbox: &mut MySqlConnection,
        events: &[Event],
    ) -> Result<(), AppError> {
        if !self.queues_of(events).is_empty() {
            self.copy_to_bus(events).await?;
        }
        let statement = "UPDATE outbox SET published_at = NOW(3), attempts = attempts + 1";
        update_events(outbox, statement, events).await
    }

    async fn copy_to_bus(&self, events: &[Event]) -> Result<(), AppError> {
        let mut transaction = self.bus.begin().await?;
        for event in events {
            for queue in self.queues(event) {
                insert_message(&mut transaction, queue, event).await?;
            }
        }
        // An error here is an error too: nobody knows whether the rows are there.
        transaction.commit().await?;
        Ok(())
    }

    /// The queues that listen to this event.
    fn queues(&self, event: &Event) -> &[String] {
        self.subscriptions
            .get(&event.event_type)
            .map_or(&[], Vec::as_slice)
    }

    fn queues_of(&self, events: &[Event]) -> BTreeSet<&String> {
        events.iter().flat_map(|event| self.queues(event)).collect()
    }

    /// One line at the start of an outage and one at its end, not one for each round.
    fn log_change(&self, result: &Result<(), AppError>) {
        let was_down = std::mem::replace(&mut lock(&self.progress).is_down, result.is_err());
        match result {
            Err(error) if !was_down => {
                tracing::error!(cause = cause_of(error), "the relay cannot copy events");
            }
            Ok(()) if was_down => tracing::info!("the relay works again"),
            _ => {}
        }
    }

    /// True at the first call and then once an hour.
    fn starts_clean_up(&self) -> bool {
        let mut progress = lock(&self.progress);
        let is_due = progress
            .cleaned_at
            .is_none_or(|time| time.elapsed() >= CLEAN_UP_EVERY);
        if is_due {
            progress.cleaned_at = Some(Instant::now());
        }
        is_due
    }
}

/// Locks the oldest events that wait. A row that somebody else holds is for a later round.
///
/// The ids come first and the payloads after them: MySQL cannot sort a payload that is larger than
/// its sort buffer (256 KB, error 1038), and then no event of the module would leave any more.
async fn read_batch(outbox: &mut MySqlConnection) -> Result<Vec<Event>, AppError> {
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM outbox WHERE published_at IS NULL
         ORDER BY occurred_at, id LIMIT 100 FOR UPDATE SKIP LOCKED",
    )
    .fetch_all(&mut *outbox)
    .await?;
    if ids.is_empty() {
        return Ok(Vec::new());
    }

    let rows: Vec<(String, String, Value)> = with_ids("SELECT id, type, payload FROM outbox", &ids)
        .build_query_as()
        .fetch_all(outbox)
        .await?;
    let mut events: Vec<Event> = rows
        .into_iter()
        .map(|(id, event_type, payload)| Event {
            id,
            event_type,
            payload,
        })
        .collect();
    events.sort_by_key(|event| ids.iter().position(|id| *id == event.id));
    Ok(events)
}

/// A row that is there already stays as it is. Not INSERT IGNORE: that would also cut a value that
/// is too long.
async fn insert_message(
    bus: &mut MySqlConnection,
    queue: &str,
    event: &Event,
) -> Result<(), AppError> {
    let mut envelope = event.payload.clone();
    // It stands beside the envelope in the outbox and has its own column here.
    let traceparent = envelope
        .as_object_mut()
        .and_then(|fields| fields.remove("traceparent"));
    sqlx::query(
        "INSERT INTO queue_messages
         (queue, message_id, type, payload, traceparent, next_attempt_at, order_key, state)
         VALUES (?, ?, ?, ?, ?, NOW(3), ?, 'waiting')
         ON DUPLICATE KEY UPDATE message_id = message_id",
    )
    .bind(queue)
    .bind(&event.id)
    .bind(&event.event_type)
    .bind(&envelope)
    .bind(traceparent.as_ref().and_then(Value::as_str))
    .bind(envelope["data"]["order_id"].as_str())
    .execute(bus)
    .await?;
    Ok(())
}

async fn count_attempt(outbox: &mut MySqlConnection, events: &[Event]) -> Result<(), AppError> {
    let statement = "UPDATE outbox SET attempts = attempts + 1";
    update_events(outbox, statement, events).await
}

/// Runs an UPDATE without its WHERE on these events.
async fn update_events(
    outbox: &mut MySqlConnection,
    statement: &str,
    events: &[Event],
) -> Result<(), AppError> {
    let ids = events.iter().map(|event| &event.id);
    with_ids(statement, ids).build().execute(outbox).await?;
    Ok(())
}

/// Adds the WHERE for these ids to a statement. There must be one at least.
fn with_ids<'a>(statement: &str, ids: impl IntoIterator<Item = &'a String>) -> QueryBuilder<MySql> {
    let mut query = QueryBuilder::new(statement);
    query.push(" WHERE id IN (");
    let mut list = query.separated(", ");
    for id in ids {
        list.push_bind(id.clone());
    }
    query.push(")");
    query
}

/// After an error in one table it goes on with the next. `Unavailable` ends it: most often the
/// database is lost, and every further statement would wait too. A deadlock (1213) or a lock that
/// was not free (1205) ends it as well, and the rest waits for the next hour.
async fn clean_up(pool: &DbPool) {
    for statement in CLEAN_UPS {
        if let Err(error) = delete_old_rows(pool, statement).await {
            // Not every module has all three tables.
            if error.mysql_code() == Some(MYSQL_NO_SUCH_TABLE) {
                continue;
            }
            tracing::error!(cause = cause_of(&error), "the clean-up failed");
            if error.code == ErrorCode::Unavailable {
                return;
            }
        }
    }
}

async fn delete_old_rows(pool: &DbPool, statement: &'static str) -> Result<(), AppError> {
    while sqlx::query(statement).execute(pool).await?.rows_affected() > 0 {}
    Ok(())
}

/// For example `mysql 1146`. It has no value of a row.
fn cause_of(error: &AppError) -> Option<String> {
    error.cause().map(ToString::to_string)
}
