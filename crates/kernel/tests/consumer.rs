//! Each event of a queue reaches its subscriber once, in the transaction that also writes the inbox
//! row. The first eight cases are those of `consume.integration`, `consumer-stop` and `ping-broker`.

mod common;
#[allow(dead_code)] // Each test program uses only a part of these.
mod consumer_tools;
#[allow(dead_code)]
mod proxy;
#[allow(dead_code)]
mod relay_tools;

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use common::{run, texts};
use consumer_tools::{
    Calls, INBOX, SAVED, TRIES, WAITING, add, add_row, consumer_stage, envelope, held_subscriber,
    id, log, name_of, queue, save, subscriber, wait_for_lines, wake,
};
use contracts::events::EventEnvelope;
use kernel::config::load_config;
use kernel::db::{create_bus_pool, create_pool};
use kernel::error::AppError;
use kernel::messaging::consumer::{Mode, Queue, Subscriber, clear_leases, consume};
use kernel::messaging::ping::ping;
use proxy::Proxy;
use relay_tools::{lines_of, wait_for};
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::{Semaphore, mpsc};
use tokio::time::{Instant, sleep, timeout};

const LEASED: &str =
    "SELECT message_id FROM queue_messages WHERE leased_until IS NOT NULL ORDER BY seq";

#[tokio::test]
async fn consume_declares_a_quorum_queue_delivers_the_envelope_and_stores_the_message_id_in_the_handler_transaction()
 {
    let stage = consumer_stage(file!(), "delivers").await;
    let (sender, mut got) = mpsc::unbounded_channel();
    let permits = Arc::new(Semaphore::new(0));
    let held = permits.clone();
    let subscriber: Subscriber = Arc::new(move |event, tx| {
        let (sender, held) = (sender.clone(), held.clone());
        Box::pin(async move {
            let inbox: Vec<String> = sqlx::query_scalar(INBOX).fetch_all(&mut **tx).await?;
            save(&event.id, tx).await?;
            sender.send((event.clone(), inbox)).expect("the test waits");
            held.acquire().await.expect("it stays open").forget();
            Ok(())
        })
    });
    add(&stage, &[1]).await;

    let consumer = consume(queue(&stage, Mode::One), subscriber);
    let (event, inbox) = timeout(Duration::from_secs(5), got.recv())
        .await
        .expect("the subscriber gets the event")
        .expect("the worker runs");
    let expected = EventEnvelope::deserialize(envelope(&id(1))).expect("it is an envelope");
    assert_eq!(event, expected);
    assert_eq!(inbox, [id(1)], "the inbox row is the first statement");

    // While the subscriber works: nothing is saved yet, and the bus row is leased but not locked.
    assert!(texts(&stage.pool, INBOX).await.is_empty());
    let leased = "SELECT message_id FROM queue_messages
                  WHERE leased_until BETWEEN NOW(3) + INTERVAL 50 SECOND AND NOW(3) + INTERVAL 60 SECOND
                  FOR UPDATE NOWAIT";
    assert_eq!(texts(&stage.bus, leased).await, [id(1)]);

    permits.add_permits(1);
    wait_for(&stage.bus, WAITING, &[]).await;
    consumer.stop().await;
    assert_eq!(texts(&stage.pool, INBOX).await, [id(1)]);
    assert_eq!(texts(&stage.pool, SAVED).await, [id(1)]);
    assert_eq!(log(&stage), [""; 0]);
}

#[tokio::test]
async fn consume_acks_a_duplicate_message_id_without_running_the_handler_again() {
    let stage = consumer_stage(file!(), "duplicate").await;
    // The delivery before was saved, and then its bus row stayed.
    run(
        &stage.pool,
        &format!("INSERT INTO inbox (message_id) VALUES ('{}')", id(1)),
    )
    .await;
    add(&stage, &[1, 2]).await;
    let calls = Calls::default();

    let consumer = consume(queue(&stage, Mode::One), subscriber(&calls, |_, _| Ok(())));
    calls.wait_for(1).await;
    wait_for(&stage.bus, WAITING, &[]).await;
    // The relay copies the same event a second time.
    add(&stage, &[2, 3]).await;
    wake(&stage);
    calls.wait_for(2).await;
    wait_for(&stage.bus, WAITING, &[]).await;
    consumer.stop().await;

    assert_eq!(calls.ids(), [id(2), id(3)]);
    assert!(texts(&stage.bus, TRIES).await.is_empty());
    assert_eq!(log(&stage), [""; 0], "a repeat is no error");
}

#[tokio::test]
async fn consume_rolls_back_the_inbox_row_when_the_handler_fails() {
    let stage = consumer_stage(file!(), "rolls_back").await;
    add(&stage, &[1]).await;
    let calls = Calls::default();
    let queue = Queue {
        waits: vec![Duration::from_secs(60)],
        ..queue(&stage, Mode::One)
    };

    let failing = subscriber(&calls, |_, _| {
        Err(AppError::internal("handler failed".into()))
    });
    let consumer = consume(queue, failing);
    calls.wait_for(1).await;
    wait_for(&stage.bus, TRIES, &["1 internal waiting"]).await;
    consumer.stop().await;

    assert!(texts(&stage.pool, INBOX).await.is_empty());
    assert!(texts(&stage.pool, SAVED).await.is_empty());
    assert_eq!(texts(&stage.bus, WAITING).await, [id(1)]);
    assert!(texts(&stage.bus, LEASED).await.is_empty());
}

#[tokio::test]
async fn stopping_a_consumer_takes_no_new_messages_and_acknowledges_the_one_in_progress_before_it_closes()
 {
    let stage = consumer_stage(file!(), "stops").await;
    add(&stage, &[1, 2, 3, 4, 5, 6]).await;
    let calls = Calls::default();
    let permits = Arc::new(Semaphore::new(0));

    let consumer = consume(
        queue(&stage, Mode::PerOrder(4)),
        held_subscriber(&calls, &permits),
    );
    calls.wait_for(4).await;
    let mut stopping = tokio::spawn(async move { consumer.stop().await });
    let early = timeout(Duration::from_millis(100), &mut stopping).await;
    assert!(early.is_err(), "four events are in work");
    // Enough for all six.
    permits.add_permits(6);
    let stopped = timeout(Duration::from_secs(3), stopping).await;
    stopped.expect("it stops").expect("no panic");

    let mut ids = calls.ids();
    ids.sort_unstable();
    assert_eq!(ids, [id(1), id(2), id(3), id(4)]);
    assert_eq!(texts(&stage.pool, SAVED).await, ids);
    assert_eq!(texts(&stage.bus, WAITING).await, [id(5), id(6)]);
    assert!(texts(&stage.bus, LEASED).await.is_empty());
    assert!(texts(&stage.bus, TRIES).await.is_empty());
}

#[tokio::test]
async fn stopping_a_consumer_closes_at_once_when_nothing_is_in_progress() {
    let stage = consumer_stage(file!(), "stops_at_once").await;
    add(&stage, &[1]).await;
    let calls = Calls::default();
    let consumer = consume(
        queue(&stage, Mode::PerOrder(4)),
        subscriber(&calls, |_, _| Ok(())),
    );
    calls.wait_for(1).await;
    wait_for(&stage.bus, WAITING, &[]).await;

    let started = Instant::now();
    consumer.stop().await;
    consumer.stop().await;
    let time = started.elapsed();
    assert!(time < Duration::from_secs(1), "{time:?}");

    add(&stage, &[2]).await;
    wake(&stage);
    sleep(Duration::from_millis(100)).await;
    assert_eq!(calls.ids(), [id(1)], "it has ended");
}

#[tokio::test]
async fn stopping_a_consumer_still_closes_when_the_broker_no_longer_knows_the_consumer() {
    let stage = consumer_stage(file!(), "bus_is_gone").await;
    add(&stage, &[1]).await;
    let calls = Calls::default();
    let permits = Arc::new(Semaphore::new(0));
    let consumer = consume(queue(&stage, Mode::One), held_subscriber(&calls, &permits));
    calls.wait_for(1).await;

    // The event in work can be saved, but its bus row is gone with the schema.
    run(&stage.pool, &format!("DROP DATABASE {}", stage.bus_db.name)).await;
    permits.add_permits(1);
    wait_for_lines(&stage, 1).await;
    let stopped = timeout(Duration::from_secs(3), consumer.stop()).await;

    assert!(stopped.is_ok(), "it stops");
    assert_eq!(texts(&stage.pool, SAVED).await, [id(1)]);
}

#[tokio::test]
async fn pingbroker_is_true_when_a_channel_opens_and_closes_that_channel() {
    let stage = consumer_stage(file!(), "ping_is_true").await;
    let bus = create_bus_pool(&stage.bus_db.config(1));

    for _ in 0..3 {
        assert!(ping(&bus).await, "the only connection is free again");
    }
}

#[tokio::test]
async fn pingbroker_is_false_when_the_broker_cannot_be_reached() {
    let stage = consumer_stage(file!(), "ping_is_false").await;
    let proxy = Proxy::start(&stage.bus_db).await;
    let bus = create_bus_pool(&proxy.config(&stage.bus_db));

    assert!(ping(&bus).await, "before the outage");
    proxy.down();
    assert!(!ping(&bus).await, "in the outage");
    proxy.up();
    assert!(ping(&bus).await, "after the outage");
    let closed = timeout(Duration::from_secs(5), bus.close()).await;
    assert!(closed.is_ok(), "no ping keeps a connection");
    assert!(!ping(&bus).await, "the pool is closed");
}

/// The ids and the order of copying differ. MySQL cannot sort a payload over 256 KB (error 1038).
#[tokio::test]
async fn one_event_at_a_time_in_the_order_of_seq_also_with_a_large_one() {
    let stage = consumer_stage(file!(), "in_order").await;
    // With these keys MySQL sorts only when its statistics say so. Without them it must.
    run(
        &stage.bus,
        "ALTER TABLE queue_messages ALTER INDEX uq_queue_messages_seq INVISIBLE,
             ALTER INDEX idx_queue_messages_state INVISIBLE,
             ALTER INDEX idx_queue_messages_order INVISIBLE",
    )
    .await;
    add(&stage, &[9, 3, 7]).await;
    let mut large = envelope(&id(5));
    large["data"]["reason"] = Value::from("x".repeat(300 * 1024));
    add_row(&stage, &name_of(&stage), &id(5), "venue.status", &large).await;
    add(&stage, &[8, 1, 6, 2, 4]).await;
    let calls = Calls::default();
    let in_work = Arc::new(AtomicUsize::new(0));
    let noted = calls.clone();
    let subscriber: Subscriber = Arc::new(move |event, _| {
        let (calls, in_work) = (noted.clone(), in_work.clone());
        Box::pin(async move {
            let others = in_work.fetch_add(1, Ordering::SeqCst);
            sleep(Duration::from_millis(10)).await;
            in_work.fetch_sub(1, Ordering::SeqCst);
            calls.add(&format!("{} beside {others}", event.id));
            Ok(())
        })
    });

    let queue = Queue {
        // Enough connections for a second event, so that only the mode holds it back.
        pool: create_pool(&stage.db.config(4)),
        bus: create_bus_pool(&stage.bus_db.config(4)),
        ..queue(&stage, Mode::One)
    };
    let consumer = consume(queue, subscriber);
    calls.wait_for(9).await;
    consumer.stop().await;

    let expected = [9, 3, 7, 5, 8, 1, 6, 2, 4].map(|number| format!("{} beside 0", id(number)));
    assert_eq!(calls.ids(), expected);
}

#[tokio::test]
async fn a_leased_event_waits_until_its_lease_ends_or_clear_leases_gives_it_back() {
    let stage = consumer_stage(file!(), "leases").await;
    let calls = Calls::default();
    add(&stage, &[1]).await;
    let consumer = consume(queue(&stage, Mode::One), subscriber(&calls, |_, _| Ok(())));
    calls.wait_for(1).await;

    // Hidden under another name until the leases are set.
    for number in [2, 3, 4] {
        let id = id(number);
        add_row(&stage, "hidden", &id, "venue.status", &envelope(&id)).await;
    }
    run(
        &stage.bus,
        &format!(
            "UPDATE queue_messages SET queue = 'leases.events', leased_until = CASE message_id
                 WHEN '{}' THEN NOW(3) + INTERVAL 60 SECOND
                 WHEN '{}' THEN NOW(3) - INTERVAL 1 SECOND END",
            id(2),
            id(3)
        ),
    )
    .await;
    wake(&stage);
    calls.wait_for(3).await;
    consumer.stop().await;
    assert_eq!(
        calls.ids(),
        [id(1), id(3), id(4)],
        "the second one is leased"
    );

    let in_another = envelope(&id(5));
    add_row(&stage, "other.events", &id(5), "venue.status", &in_another).await;
    run(
        &stage.bus,
        "UPDATE queue_messages SET leased_until = NOW(3) + INTERVAL 60 SECOND",
    )
    .await;
    clear_leases(&stage.bus)
        .await
        .expect("the leases are cleared");
    assert!(texts(&stage.bus, LEASED).await.is_empty(), "in every queue");
    assert_eq!(texts(&stage.bus, WAITING).await, [id(2), id(5)]);
}

#[tokio::test]
async fn a_queue_of_bus_paused_queues_takes_nothing_and_production_refuses_the_setting() {
    let stage = consumer_stage(file!(), "paused").await;
    let mut settings: HashMap<String, String> = [
        ("SERVICE_NAME", "test"),
        ("DB_HOST", "db"),
        ("DB_NAME", "bus"),
        ("DB_USER", "bus"),
        ("DB_PASSWORD", "password"),
        ("BUS_PAUSED_QUEUES", "other.events, paused.events"),
    ]
    .map(|(name, value)| (name.to_string(), value.to_string()))
    .into();
    let paused = load_config(&settings)
        .expect("it is allowed here")
        .bus_paused_queues;
    assert_eq!(paused, ["other.events", "paused.events"]);
    settings.insert("NODE_ENV".to_string(), "production".to_string());
    let error = load_config(&settings).err().expect("production refuses it");
    assert!(error.to_string().contains("BUS_PAUSED_QUEUES"), "{error}");
    settings.remove("BUS_PAUSED_QUEUES");
    let config = load_config(&settings).expect("production needs no such setting");
    assert!(config.bus_paused_queues.is_empty());

    add(&stage, &[1]).await;
    add_row(
        &stage,
        "free.events",
        &id(2),
        "venue.status",
        &envelope(&id(2)),
    )
    .await;
    let calls = Calls::default();
    let start = |name: &str| {
        let queue = Queue {
            name: name.to_string(),
            is_paused: paused.iter().any(|paused| paused == name),
            ..queue(&stage, Mode::PerOrder(4))
        };
        consume(queue, subscriber(&calls, |_, _| Ok(())))
    };
    let (waits, free) = (start("paused.events"), start("free.events"));
    wake(&stage);
    calls.wait_for(1).await;
    waits.stop().await;
    free.stop().await;
    assert_eq!(calls.ids(), [id(2)]);
    assert_eq!(texts(&stage.bus, WAITING).await, [id(1)]);
    let lines = lines_of("paused.events");
    assert_eq!(
        lines.len(),
        1,
        "one line, not one for each place: {lines:#?}"
    );
    assert!(lines[0].contains(" WARN "), "{}", lines[0]);
    let lines = lines_of("free.events");
    assert!(lines.is_empty(), "it is not paused: {lines:#?}");
}
