//! What the tests of the relay share: an outbox, a bus, and the log of each relay.

use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::{Mutex, Once};
use std::time::Duration;

use kernel::db::{DbPool, create_bus_pool, create_pool};
use kernel::messaging::relay::{Relay, start_relay};
use kernel::migrate::run_migrations;
use kernel::workers::lock;
use serde_json::{Value, json};
use tokio::time::{Instant, sleep};

use crate::common::{TestDb, database, run, texts};

const MIGRATIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations");
pub const BUS_MIGRATIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations_bus");

const WAIT: Duration = Duration::from_secs(10);

pub const COPIED: &str = "SELECT message_id FROM queue_messages ORDER BY seq";
pub const PUBLISHED: &str =
    "SELECT id FROM outbox WHERE published_at IS NOT NULL ORDER BY occurred_at, id";
pub const UNPUBLISHED: &str =
    "SELECT id FROM outbox WHERE published_at IS NULL ORDER BY occurred_at, id";

/// The databases of one test. The pools are for the test, not for the relay.
pub struct Stage {
    /// Each test has its own module, so it finds the log lines of its own relay.
    pub module: String,
    pub db: TestDb,
    pub pool: DbPool,
    pub bus_db: TestDb,
    pub bus: DbPool,
}

pub async fn stage(file: &str, module: &str) -> Stage {
    listen_to_the_log();
    let db = database(file, module).await;
    let pool = create_pool(&db.config(4));
    run_migrations(&pool, Path::new(MIGRATIONS))
        .await
        .expect("the migrations run");
    let bus_db = database(file, &format!("{module} bus")).await;
    let bus = create_pool(&bus_db.config(4));
    run_migrations(&bus, Path::new(BUS_MIGRATIONS))
        .await
        .expect("migrations_bus makes the tables of the bus");
    Stage {
        module: module.to_string(),
        db,
        pool,
        bus_db,
        bus,
    }
}

impl Stage {
    /// Starts a relay with pools of its own.
    pub fn start(&self, subscriptions: &[(&str, &[&str])]) -> Relay {
        let pool = create_pool(&self.db.config(4));
        let bus = create_bus_pool(&self.bus_db.config(4));
        self.start_with(pool, bus, subscriptions)
    }

    pub fn start_with(
        &self,
        pool: DbPool,
        bus: DbPool,
        subscriptions: &[(&str, &[&str])],
    ) -> Relay {
        let subscriptions: HashMap<String, Vec<String>> = subscriptions
            .iter()
            .map(|(event_type, queues)| {
                let queues = queues.iter().map(ToString::to_string).collect();
                (event_type.to_string(), queues)
            })
            .collect();
        start_relay(&self.module, pool, bus, subscriptions)
    }

    /// Writes an event of the type `venue.status` into the outbox.
    pub async fn add(&self, id: &str) {
        self.add_event(id, "venue.status", json!({})).await;
    }

    pub async fn add_event(&self, id: &str, event_type: &str, data: Value) {
        let payload = json!({
            "id": id,
            "type": event_type,
            "occurred_at": "2027-01-01T12:00:00.000Z",
            "producer": "venue",
            "venue_id": "bar-praza",
            "data": data,
        });
        sqlx::query("INSERT INTO outbox (id, type, payload, occurred_at) VALUES (?, ?, ?, NOW(3))")
            .bind(id)
            .bind(event_type)
            .bind(payload)
            .execute(&self.pool)
            .await
            .expect("the event is written");
    }

    /// The lines that the relay of this test logged, without those of sqlx.
    pub fn log(&self) -> Vec<String> {
        lines_of(&self.worker())
    }

    /// Waits until the relay has logged this many lines, and returns them.
    pub async fn wait_for_lines(&self, number: usize) -> Vec<String> {
        let started = Instant::now();
        while self.log().len() < number {
            assert!(started.elapsed() < WAIT, "the log has {:#?}", self.log());
            sleep(Duration::from_millis(10)).await;
        }
        self.log()
    }

    /// The next line of this relay panics in the round that logs it.
    // Only one of the two programs needs it.
    #[allow(dead_code)]
    pub fn panic_at_the_next_line(&self) {
        panic_at_the_next_line_of(&self.worker());
    }

    fn worker(&self) -> String {
        format!("worker{{name=\"relay.{}\"}}", self.module)
    }
}

/// Waits until the query gives exactly these texts.
#[track_caller]
pub fn wait_for<'a>(
    pool: &'a DbPool,
    query: &'static str,
    expected: &'a [&'a str],
) -> impl Future<Output = ()> + 'a {
    let caller = std::panic::Location::caller();
    async move {
        let started = Instant::now();
        loop {
            let found = texts(pool, query).await;
            if found == expected {
                return;
            }
            assert!(
                started.elapsed() < WAIT,
                "{caller}: {found:?} is not {expected:?}, {query}"
            );
            sleep(Duration::from_millis(10)).await;
        }
    }
}

/// Makes the copy to the bus fail with 1146 until `mend_bus`.
pub async fn break_bus(stage: &Stage) {
    run(&stage.bus, "RENAME TABLE queue_messages TO hidden").await;
}

pub async fn mend_bus(stage: &Stage) {
    run(&stage.bus, "RENAME TABLE hidden TO queue_messages").await;
}

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());
static PANICS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The lines of the kernel with this text, for example the span of a worker.
pub fn lines_of(worker: &str) -> Vec<String> {
    let mut lines = lock(&LINES).clone();
    lines.retain(|line| line.contains(worker) && line.contains(" kernel::"));
    lines
}

/// The next line with this text panics where it is logged.
#[allow(dead_code)]
pub fn panic_at_the_next_line_of(worker: &str) {
    lock(&PANICS).push(worker.to_string());
}

/// One log for the whole program: each line has the name of its worker.
fn listen_to_the_log() {
    static LISTENS: Once = Once::new();
    LISTENS.call_once(|| {
        tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(|| Log)
            .init();
    });
}

struct Log;

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let line = String::from_utf8_lossy(bytes).into_owned();
        let panics = {
            let mut workers = lock(&PANICS);
            let before = workers.len();
            workers.retain(|worker| !line.contains(worker));
            workers.len() < before
        };
        assert!(!panics, "the log panics");
        lock(&LINES).push(line);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
