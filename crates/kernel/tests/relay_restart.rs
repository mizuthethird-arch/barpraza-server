//! The relay goes on after an outage and a panic, and it keeps the trace. The first six cases are
//! those of `relay-mysql-restart` and `tracing.integration.test.ts`.

mod common;
#[path = "common/relay_tools.rs"]
mod relay_tools;

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use common::{TestDb, run, texts};
use contracts::events::venue::VenueStatus;
use kernel::config::BaseConfig;
use kernel::db::{create_bus_pool, create_pool, with_transaction};
use kernel::messaging::outbox::create_outbox;
use opentelemetry::Context;
use opentelemetry::trace::{SpanContext, SpanId, TraceContextExt, TraceFlags, TraceId, TraceState};
use relay_tools::{COPIED, PUBLISHED, Stage, UNPUBLISHED, break_bus, mend_bus, stage, wait_for};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{Instant, sleep, timeout};

const ONE_QUEUE: &[(&str, &[&str])] = &[("venue.status", &["ops.events"])];
const TRACE_ID: &str = "4bf92f3577b34da6a3ce929d0e0e4736";
const SPAN_ID: &str = "00f067aa0ba902b7";

#[tokio::test]
async fn relay_when_mysql_drops_publishes_new_rows_after_mysql_comes_back_without_a_restart() {
    let stage = stage(file!(), "comes_back").await;
    let proxy = Proxy::start(&stage.db).await;
    let pool = create_pool(&proxy.config(&stage.db));
    let bus = create_bus_pool(&proxy.config(&stage.bus_db));
    stage.add("before").await;

    let relay = stage.start_with(pool, bus, ONE_QUEUE);
    wait_for(&stage.pool, PUBLISHED, &["before"]).await;
    // A second round: the clean-up of the first one is over.
    stage.add("warm").await;
    wait_for(&stage.pool, PUBLISHED, &["before", "warm"]).await;
    proxy.down();
    proxy.wait_for_refused(5).await;
    let lines = stage.wait_for_lines(1).await;
    assert_eq!(lines.len(), 1, "one line for the outage: {lines:#?}");

    proxy.up();
    stage.add("after").await;
    wait_for(&stage.pool, PUBLISHED, &["before", "warm", "after"]).await;
    let lines = stage.wait_for_lines(2).await;
    relay.stop().await;

    assert!(lines[1].contains("the relay works again"), "{lines:#?}");
    assert_eq!(texts(&stage.bus, COPIED).await, ["before", "warm", "after"]);
    assert_eq!(stage.log().len(), 2, "{:#?}", stage.log());
}

#[tokio::test]
async fn relay_when_mysql_drops_publishes_the_row_again_when_mysql_drops_in_the_middle_of_its_batch()
 {
    let stage = stage(file!(), "middle_of_its_batch").await;
    let proxy = Proxy::start(&stage.db).await;
    let pool = create_pool(&proxy.config(&stage.db));
    let bus = create_bus_pool(&proxy.config(&stage.bus_db));
    // The mark waits for this lock, so the connection ends between the copy and the mark.
    let holder = stage.db.pool(1);
    run(
        &holder,
        "CREATE TRIGGER hold BEFORE UPDATE ON outbox FOR EACH ROW DO GET_LOCK(DATABASE(), 30);
         DO GET_LOCK(DATABASE(), 0)",
    )
    .await;
    stage.add("halfway").await;

    let relay = stage.start_with(pool, bus, ONE_QUEUE);
    wait_for(&stage.bus, COPIED, &["halfway"]).await;
    proxy.down();
    run(&holder, "DO RELEASE_LOCK(DATABASE()); DROP TRIGGER hold").await;
    assert_eq!(texts(&stage.pool, UNPUBLISHED).await, ["halfway"]);

    proxy.up();
    wait_for(&stage.pool, PUBLISHED, &["halfway"]).await;
    relay.stop().await;
    assert_eq!(texts(&stage.bus, COPIED).await, ["halfway"]);
}

#[tokio::test]
async fn relay_when_mysql_drops_stops_while_mysql_is_down() {
    let stage = stage(file!(), "stops_while_down").await;
    let proxy = Proxy::start(&stage.db).await;
    let pool = create_pool(&proxy.config(&stage.db));
    let bus = create_bus_pool(&proxy.config(&stage.bus_db));
    // Nobody listens any more: the pool tries again until its 5 seconds are over.
    drop(proxy);

    let started = Instant::now();
    let relay = stage.start_with(pool, bus, ONE_QUEUE);
    stage.wait_for_lines(1).await;
    relay.stop().await;

    // The batch waits 5 seconds. The clean-up would wait 5 more, so it must not run.
    let time = started.elapsed();
    assert!(time < Duration::from_secs(8), "{time:?}");
    assert_eq!(stage.log().len(), 1, "{:#?}", stage.log());
}

#[tokio::test]
async fn nothing_is_marked_when_the_bus_has_no_commit() {
    let stage = stage(file!(), "no_commit").await;
    let proxy = Proxy::start(&stage.bus_db).await;
    let pool = create_pool(&stage.db.config(4));
    let bus = create_bus_pool(&proxy.config(&stage.bus_db));
    // The copy waits for this lock. What the relay sends after it is the COMMIT.
    let holder = stage.bus_db.pool(1);
    run(
        &holder,
        "CREATE TRIGGER hold BEFORE INSERT ON queue_messages FOR EACH ROW DO GET_LOCK(DATABASE(), 30);
         DO GET_LOCK(DATABASE(), 0)",
    )
    .await;
    stage.add("event").await;

    let relay = stage.start_with(pool, bus, ONE_QUEUE);
    let waiting = "SELECT STATE FROM information_schema.PROCESSLIST
                   WHERE DB = DATABASE() AND STATE = 'User lock'";
    wait_for(&stage.bus, waiting, &["User lock"]).await;
    proxy.cut_at_the_next_statement();
    run(&holder, "DO RELEASE_LOCK(DATABASE())").await;

    wait_for(&stage.pool, PUBLISHED, &["event"]).await;
    assert_eq!(texts(&stage.bus, COPIED).await, ["event"]);
    let lines = stage.wait_for_lines(2).await;
    relay.stop().await;
    // One round failed, and the next one worked.
    let attempts = "SELECT CAST(attempts AS CHAR) FROM outbox";
    assert_eq!(texts(&stage.pool, attempts).await, ["2"]);
    assert!(lines[1].contains("the relay works again"), "{lines:#?}");
}

#[tokio::test]
async fn trace_across_the_outbox_and_rabbitmq_keeps_one_trace_id_from_the_request_through_the_outbox_the_relay_and_the()
 {
    let stage = stage(file!(), "one_trace_id").await;
    enqueue_in_span(&stage, TraceFlags::SAMPLED).await;
    enqueue(&stage).await;

    let relay = stage.start(ONE_QUEUE);
    let traces = "SELECT COALESCE(traceparent, 'none') FROM queue_messages ORDER BY seq";
    let traceparent = format!("00-{TRACE_ID}-{SPAN_ID}-01");
    wait_for(&stage.bus, traces, &[&traceparent, "none"]).await;
    relay.stop().await;

    // The envelope of the contract has no such field.
    let inside = "SELECT message_id FROM queue_messages WHERE JSON_CONTAINS_PATH(payload, 'one', '$.traceparent')";
    assert!(texts(&stage.bus, inside).await.is_empty());
}

#[tokio::test]
async fn trace_across_the_outbox_and_rabbitmq_stores_the_trace_context_beside_the_envelope() {
    let stage = stage(file!(), "beside_the_envelope").await;
    enqueue_in_span(&stage, TraceFlags::SAMPLED).await;
    enqueue_in_span(&stage, TraceFlags::NOT_SAMPLED).await;

    let traces = "SELECT payload->>'$.traceparent' FROM outbox ORDER BY occurred_at, id";
    assert_eq!(
        texts(&stage.pool, traces).await,
        [
            format!("00-{TRACE_ID}-{SPAN_ID}-01"),
            format!("00-{TRACE_ID}-{SPAN_ID}-00")
        ]
    );
}

#[tokio::test]
async fn trace_across_the_outbox_and_rabbitmq_stores_no_trace_context_when_no_span_is_active() {
    let stage = stage(file!(), "no_span").await;
    enqueue(&stage).await;

    let fields = "SELECT CAST(JSON_KEYS(payload) AS CHAR) FROM outbox";
    let fields = texts(&stage.pool, fields).await.remove(0);
    assert!(fields.contains("venue_id"), "{fields}");
    assert!(!fields.contains("traceparent"), "{fields}");
}

#[tokio::test]
async fn relay_goes_on_after_a_panic() {
    let stage = stage(file!(), "after_a_panic").await;
    stage.add("first").await;
    break_bus(&stage).await;
    // The relay logs the error of the bus, and that panics.
    stage.panic_at_the_next_line();

    let relay = stage.start(ONE_QUEUE);
    let line = stage.wait_for_lines(1).await.remove(0);
    assert!(line.contains("guarded work panicked"), "{line}");
    mend_bus(&stage).await;
    wait_for(&stage.pool, PUBLISHED, &["first"]).await;
    stage.add("second").await;
    wait_for(&stage.pool, PUBLISHED, &["first", "second"]).await;
    relay.stop().await;

    assert_eq!(texts(&stage.bus, COPIED).await, ["first", "second"]);
}

#[tokio::test]
async fn the_row_waits_while_only_the_bus_is_down() {
    let stage = stage(file!(), "only_the_bus").await;
    let proxy = Proxy::start(&stage.bus_db).await;
    let pool = create_pool(&stage.db.config(4));
    let bus = create_bus_pool(&proxy.config(&stage.bus_db));
    proxy.down();
    stage.add("event").await;
    let old = "INSERT INTO inbox VALUES ('old', NOW(3) - INTERVAL 31 DAY)";
    run(&stage.pool, old).await;

    let relay = stage.start_with(pool, bus, ONE_QUEUE);
    let tried = "SELECT id FROM outbox WHERE published_at IS NULL AND attempts >= 2";
    wait_for(&stage.pool, tried, &["event"]).await;
    // The clean-up waits for a round that works, not for the next hour.
    let inbox = "SELECT message_id FROM inbox";
    assert_eq!(texts(&stage.pool, inbox).await, ["old"]);
    proxy.up();
    wait_for(&stage.pool, PUBLISHED, &["event"]).await;
    wait_for(&stage.pool, inbox, &[]).await;
    let lines = stage.wait_for_lines(2).await;
    relay.stop().await;

    assert_eq!(lines.len(), 2, "{lines:#?}");
    assert_eq!(texts(&stage.bus, COPIED).await, ["event"]);
}

#[tokio::test]
async fn the_row_waits_while_only_the_module_is_down() {
    let stage = stage(file!(), "only_the_module").await;
    let proxy = Proxy::start(&stage.db).await;
    let pool = create_pool(&proxy.config(&stage.db));
    let bus = create_bus_pool(&stage.bus_db.config(4));
    proxy.down();
    stage.add("event").await;

    let relay = stage.start_with(pool, bus, ONE_QUEUE);
    proxy.wait_for_refused(3).await;
    assert!(texts(&stage.bus, COPIED).await.is_empty());
    proxy.up();
    wait_for(&stage.pool, PUBLISHED, &["event"]).await;
    let lines = stage.wait_for_lines(2).await;
    relay.stop().await;

    assert_eq!(lines.len(), 2, "{lines:#?}");
    assert_eq!(texts(&stage.bus, COPIED).await, ["event"]);
}

/// Forwards a port to MySQL, so an outage needs no restart of the server.
struct Proxy {
    port: u16,
    is_up: watch::Sender<bool>,
    cuts: Arc<AtomicBool>,
    refused: Arc<AtomicUsize>,
    serves: JoinHandle<()>,
}

impl Proxy {
    async fn start(db: &TestDb) -> Self {
        let config = db.config(1);
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port is free");
        let port = listener.local_addr().expect("it has a port").port();
        let (is_up, changes) = watch::channel(true);
        let refused = Arc::<AtomicUsize>::default();
        let cuts = Arc::<AtomicBool>::default();
        let server = (config.db_host, config.db_port);
        let serves = tokio::spawn(serve(
            listener,
            server,
            changes,
            refused.clone(),
            cuts.clone(),
        ));
        Self {
            port,
            is_up,
            cuts,
            refused,
            serves,
        }
    }

    /// The settings of a database behind this port.
    fn config(&self, db: &TestDb) -> BaseConfig {
        BaseConfig {
            db_host: "127.0.0.1".to_string(),
            db_port: self.port,
            ..db.config(4)
        }
    }

    /// Ends every connection, and each new one at once. It still listens: nobody else gets the
    /// port, and the pool does not try for 5 seconds.
    fn down(&self) {
        self.refused.store(0, Ordering::SeqCst);
        self.is_up.send_replace(false);
    }

    fn up(&self) {
        self.is_up.send_replace(true);
    }

    /// Ends the next connection that sends something, and MySQL does not get it.
    fn cut_at_the_next_statement(&self) {
        self.cuts.store(true, Ordering::SeqCst);
    }

    /// Waits until this many connections were refused since `down()`.
    async fn wait_for_refused(&self, number: usize) {
        let refused = async {
            while self.refused.load(Ordering::SeqCst) < number {
                sleep(Duration::from_millis(10)).await;
            }
        };
        let result = timeout(Duration::from_secs(10), refused).await;
        result.expect("the relay tries again");
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.serves.abort();
    }
}

async fn serve(
    listener: TcpListener,
    server: (String, u16),
    mut is_up: watch::Receiver<bool>,
    refused: Arc<AtomicUsize>,
    cuts: Arc<AtomicBool>,
) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            _ = is_up.changed() => {
                if !*is_up.borrow() {
                    connections.shutdown().await;
                }
            }
            client = listener.accept() => {
                let (client, _) = client.expect("a client connects");
                if *is_up.borrow() {
                    connections.spawn(forward(client, server.clone(), cuts.clone()));
                } else {
                    refused.fetch_add(1, Ordering::SeqCst);
                }
            }
        }
    }
}

async fn forward(
    mut client: TcpStream,
    server: (String, u16),
    cuts: Arc<AtomicBool>,
) -> io::Result<()> {
    let mut server = TcpStream::connect(server).await?;
    let (mut question, mut answer) = ([0; 4096], [0; 4096]);
    loop {
        tokio::select! {
            read = client.read(&mut question) => {
                let length = read?;
                if length == 0 || cuts.swap(false, Ordering::SeqCst) {
                    return Ok(());
                }
                server.write_all(&question[..length]).await?;
            }
            read = server.read(&mut answer) => {
                let length = read?;
                if length == 0 {
                    return Ok(());
                }
                client.write_all(&answer[..length]).await?;
            }
        }
    }
}

async fn enqueue(stage: &Stage) {
    let status = VenueStatus {
        venue_id: "bar-praza".to_string(),
        accepting_orders: true,
        paused_until: None,
        reason: None,
    };
    with_transaction(&stage.pool, |tx| {
        Box::pin(async move {
            let outbox = create_outbox("venue", "bar-praza");
            outbox.enqueue(tx, "venue.status", &status).await
        })
    })
    .await
    .expect("the event is saved");
}

/// As in a request: its span is active while the event is written.
async fn enqueue_in_span(stage: &Stage, flags: TraceFlags) {
    let span = SpanContext::new(
        TraceId::from_hex(TRACE_ID).expect("the trace id is valid"),
        SpanId::from_hex(SPAN_ID).expect("the span id is valid"),
        flags,
        true,
        TraceState::default(),
    );
    // The test runs on one thread, so the span stays active over the await.
    let _active = Context::new().with_remote_span_context(span).attach();
    enqueue(stage).await;
}
