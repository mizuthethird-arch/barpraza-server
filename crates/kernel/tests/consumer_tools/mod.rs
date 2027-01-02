//! What the tests of the consumer share: a queue with its events, and a subscriber that notes them.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kernel::db::{Tx, create_bus_pool, create_pool};
use kernel::error::AppError;
use kernel::messaging::consumer::{Mode, Queue, Subscriber};
use kernel::messaging::relay::signal;
use kernel::workers::lock;
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use tokio::time::{Instant, sleep};

use crate::common::run;
use crate::relay_tools::{Stage, lines_of, stage};

/// Every free worker takes an event that is due at once, or 5 s after an outage.
const WAIT: Duration = Duration::from_secs(7);

pub const WAITING: &str = "SELECT message_id FROM queue_messages ORDER BY seq";
pub const INBOX: &str = "SELECT message_id FROM inbox ORDER BY message_id";
/// What the subscribers have saved.
pub const SAVED: &str = "SELECT message_id FROM saved ORDER BY message_id";
/// Every counted try: number, kind and state, in the order of time.
pub const TRIES: &str = "SELECT CONCAT_WS(' ', attempts, last_error, state) FROM tries ORDER BY id";

/// A module with the table `saved`, and a bus that notes each counted try in `tries`.
pub async fn consumer_stage(file: &str, module: &str) -> Stage {
    let stage = stage(file, module).await;
    run(
        &stage.pool,
        "CREATE TABLE saved (message_id CHAR(36) NOT NULL)",
    )
    .await;
    run(
        &stage.bus,
        "CREATE TABLE tries (
             id INT NOT NULL AUTO_INCREMENT PRIMARY KEY, message_id CHAR(36) NOT NULL,
             attempts INT NOT NULL, last_error VARCHAR(64) NULL, state VARCHAR(10) NOT NULL,
             wait_seconds DECIMAL(10, 1) NOT NULL);
         CREATE TRIGGER note_try AFTER UPDATE ON queue_messages FOR EACH ROW
             INSERT INTO tries (message_id, attempts, last_error, state, wait_seconds)
             SELECT NEW.message_id, NEW.attempts, NEW.last_error, NEW.state,
                 TIMESTAMPDIFF(MICROSECOND, NOW(3), NEW.next_attempt_at) / 1000000
             WHERE NEW.attempts <> OLD.attempts OR NEW.state <> OLD.state",
    )
    .await;
    stage
}

/// Each test has its own queue, so it finds the lines of its own worker.
pub fn name_of(stage: &Stage) -> String {
    format!("{}.events", stage.module)
}

/// The queue of a test with short waits. The pools have one connection for each place: a worker that
/// needs two of them at once stands still.
pub fn queue(stage: &Stage, mode: Mode) -> Queue {
    let places = if mode == Mode::PerOrder(4) { 4 } else { 1 };
    let pool = create_pool(&stage.db.config(places));
    let bus = create_bus_pool(&stage.bus_db.config(places));
    Queue {
        waits: vec![Duration::from_millis(10); 4],
        ..Queue::new(&name_of(stage), pool, bus, mode)
    }
}

/// Wakes the worker, as the relay does after it has copied an event.
pub fn wake(stage: &Stage) {
    signal(&name_of(stage)).notify_one();
}

/// The id of the event with this number.
pub fn id(number: usize) -> String {
    format!("00000000-0000-7000-8000-{number:012}")
}

pub fn envelope(id: &str) -> Value {
    json!({
        "id": id,
        "type": "venue.status",
        "occurred_at": "2027-01-01T12:00:00.000Z",
        "producer": "venue",
        "venue_id": "bar-praza",
        "data": {
            "venue_id": "bar-praza",
            "accepting_orders": true,
            "paused_until": null,
            "reason": null,
        },
    })
}

/// Puts good events with these numbers into the queue of the test, as the relay does.
pub async fn add(stage: &Stage, numbers: &[usize]) {
    for number in numbers {
        let id = id(*number);
        add_row(stage, &name_of(stage), &id, "venue.status", &envelope(&id)).await;
    }
}

pub async fn add_row(stage: &Stage, queue: &str, id: &str, event_type: &str, payload: &Value) {
    sqlx::query(
        "INSERT INTO queue_messages (queue, message_id, type, payload, next_attempt_at, state)
         VALUES (?, ?, ?, ?, NOW(3), 'waiting')",
    )
    .bind(queue)
    .bind(id)
    .bind(event_type)
    .bind(payload)
    .execute(&stage.bus)
    .await
    .expect("the event is in the queue");
}

/// The ids of the events that a subscriber got, one for each call.
#[derive(Clone, Default)]
pub struct Calls(Arc<Mutex<Vec<String>>>);

impl Calls {
    pub fn ids(&self) -> Vec<String> {
        lock(&self.0).clone()
    }

    /// Notes a call and returns how often this event has come.
    pub fn add(&self, id: &str) -> usize {
        let mut ids = lock(&self.0);
        ids.push(id.to_string());
        ids.iter().filter(|other| *other == id).count()
    }

    /// Waits until the subscriber was called this often.
    #[track_caller]
    pub fn wait_for(&self, number: usize) -> impl Future<Output = ()> {
        let calls = self.clone();
        wait_until("the calls of the subscriber", move || {
            calls.ids().len() >= number
        })
    }
}

/// Waits until this is true. The message of the failure names it.
#[track_caller]
pub fn wait_until(what: &str, is_true: impl Fn() -> bool) -> impl Future<Output = ()> {
    let caller = std::panic::Location::caller();
    async move {
        let started = Instant::now();
        while !is_true() {
            assert!(started.elapsed() < WAIT, "{caller}: {what} do not come");
            sleep(Duration::from_millis(10)).await;
        }
    }
}

/// A subscriber that saves the id of the event and then gives this answer. It gets the id and how
/// often this event has come.
pub fn subscriber(
    calls: &Calls,
    answer: impl Fn(&str, usize) -> Result<(), AppError> + Send + Sync + 'static,
) -> Subscriber {
    let calls = calls.clone();
    let answer = Arc::new(answer);
    Arc::new(move |event, tx| {
        let (calls, answer) = (calls.clone(), answer.clone());
        Box::pin(async move {
            let run = calls.add(&event.id);
            save(&event.id, tx).await?;
            answer(&event.id, run)
        })
    })
}

/// A subscriber that saves the id of the event and then needs a permit to end.
pub fn held_subscriber(calls: &Calls, permits: &Arc<Semaphore>) -> Subscriber {
    let (calls, permits) = (calls.clone(), permits.clone());
    Arc::new(move |event, tx| {
        let (calls, permits) = (calls.clone(), permits.clone());
        Box::pin(async move {
            save(&event.id, tx).await?;
            calls.add(&event.id);
            permits.acquire().await.expect("it stays open").forget();
            Ok(())
        })
    })
}

pub async fn save(id: &str, tx: &mut Tx<'_>) -> Result<(), AppError> {
    sqlx::query("INSERT INTO saved (message_id) VALUES (?)")
        .bind(id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// The lines that the worker of this test has logged.
pub fn log(stage: &Stage) -> Vec<String> {
    lines_of(&worker(stage))
}

/// The start of the name of each place.
pub fn worker(stage: &Stage) -> String {
    format!("worker{{name=\"consumer.{}.", name_of(stage))
}

/// Waits until the worker has logged this many lines, and returns them.
#[track_caller]
pub fn wait_for_lines(stage: &Stage, number: usize) -> impl Future<Output = Vec<String>> {
    let worker = worker(stage);
    let enough = wait_until("the lines of the log", {
        let worker = worker.clone();
        move || lines_of(&worker).len() >= number
    });
    async move {
        enough.await;
        lines_of(&worker)
    }
}

/// In one statement, so that no place finds the first of them before the others are there.
pub async fn add_at_once(stage: &Stage, numbers: impl IntoIterator<Item = usize>) {
    let rows: Vec<String> = numbers
        .into_iter()
        .map(|number| {
            let id = id(number);
            let payload: Value = envelope(&id);
            format!(
                "('{}', '{id}', 'venue.status', '{payload}', NOW(3), 'waiting')",
                name_of(stage)
            )
        })
        .collect();
    let statement = format!(
        "INSERT INTO queue_messages (queue, message_id, type, payload, next_attempt_at, state)
         VALUES {}",
        rows.join(", ")
    );
    run(&stage.bus, &statement).await;
}

/// A worker at rest stays below this number, and one that does not rest is far above it: 0 to 20
/// against 3,000 or more in 2 seconds.
pub const AT_REST: i64 = 50;

/// How many statements the open connections to the schema of the bus run in 2 seconds.
pub async fn statements_in_2_seconds(stage: &Stage) -> i64 {
    let before = statements(stage).await;
    assert!(before > 0, "MySQL does not count for this schema");
    sleep(Duration::from_secs(2)).await;
    statements(stage).await - before
}

/// Counted by connection: the table that counts by the text of a statement is full at 10,000 rows, and
/// dropped schemas keep theirs. Asked from the schema of the module, so it does not count itself.
async fn statements(stage: &Stage) -> i64 {
    sqlx::query_scalar(
        "SELECT CAST(COALESCE(SUM(count_star), 0) AS SIGNED)
         FROM performance_schema.events_statements_summary_by_thread_by_event_name
         JOIN performance_schema.threads USING (thread_id) WHERE processlist_db = ?",
    )
    .bind(&stage.bus_db.name)
    .fetch_one(&stage.pool)
    .await
    .expect("MySQL counts its statements")
}
