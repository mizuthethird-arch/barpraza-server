//! The worker of a queue whose subscriber remembers the ids by itself.

mod common;
#[allow(dead_code)] // Each test program uses only a part of these.
mod consumer_tools;
#[allow(dead_code)]
mod proxy;
#[allow(dead_code)]
mod relay_tools;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use common::{run, texts};
use consumer_tools::{
    Calls, TRIES, WAITING, add, add_row, consumer_stage, envelope, id, log, name_of, wait_until,
    wake,
};
use kernel::db::{DbPool, create_bus_pool};
use kernel::error::AppError;
use kernel::messaging::consumer::Consumer;
use kernel::messaging::no_inbox::{PlainQueue, PlainSubscriber, consume_without_inbox};
use proxy::Proxy;
use relay_tools::{Stage, lines_of, wait_for};
use serde_json::json;
use tokio::sync::Semaphore;
use tokio::time::{sleep, timeout};

/// A subscriber that notes the id of the event and then gives this answer. It gets the id and how
/// often this event has come.
fn plain_subscriber(
    calls: &Calls,
    answer: impl Fn(&str, usize) -> Result<(), AppError> + Send + Sync + 'static,
) -> PlainSubscriber {
    let (calls, answer) = (calls.clone(), Arc::new(answer));
    Arc::new(move |event| {
        let (calls, answer) = (calls.clone(), answer.clone());
        Box::pin(async move { answer(&event.id, calls.add(&event.id)) })
    })
}

fn plain_queue(stage: &Stage, bus: DbPool, retry_every: Duration) -> PlainQueue {
    PlainQueue {
        name: name_of(stage),
        bus,
        retry_every,
        is_paused: false,
    }
}

/// The worker of the test, with one connection: one that needs two of them stands still.
fn start(stage: &Stage, subscriber: PlainSubscriber, retry_every: Duration) -> Consumer {
    let bus = create_bus_pool(&stage.bus_db.config(1));
    consume_without_inbox(plain_queue(stage, bus, retry_every), subscriber, || {})
}

#[tokio::test]
async fn a_subscriber_that_fails_8_times_gets_the_event_9_times_and_holds_nobody_up() {
    let stage = consumer_stage(file!(), "eight_failures").await;
    add(&stage, &[1, 2]).await;
    let calls = Calls::default();
    let fails = plain_subscriber(&calls, |event, run| {
        if event == id(2) || run > 8 {
            return Ok(());
        }
        assert!(run > 1, "a panic is a failure too");
        Err(AppError::internal("not yet".into()))
    });

    let consumer = start(&stage, fails, Duration::from_millis(50));
    calls.wait_for(10).await;
    wait_for(&stage.bus, WAITING, &[]).await;
    // No inbox: the subscriber itself knows a repeat.
    add(&stage, &[2]).await;
    wake(&stage);
    calls.wait_for(11).await;
    wait_for(&stage.bus, WAITING, &[]).await;
    consumer.stop().await;

    let ids = calls.ids();
    assert!(ids[..9].contains(&id(2)), "the next event does not wait");
    assert_eq!(ids.iter().filter(|event| **event == id(1)).count(), 9);
    assert_eq!(ids.last(), Some(&id(2)), "a repeat comes again");
    let mut tries = vec!["1 panic waiting".to_string()];
    tries.extend((2..=8).map(|number| format!("{number} internal waiting")));
    assert_eq!(texts(&stage.bus, TRIES).await, tries, "it is never dead");
}

/// The trigger of the bus notes the wait, so the test does not wait for it.
#[tokio::test]
async fn each_try_comes_after_the_same_wait_and_one_event_is_in_work_at_a_time() {
    let stage = consumer_stage(file!(), "waits").await;
    add(&stage, &[2, 1]).await;
    run(
        &stage.bus,
        &format!(
            "UPDATE queue_messages SET attempts = 99 WHERE message_id = '{}';
             DELETE FROM tries",
            id(1)
        ),
    )
    .await;
    let calls = Calls::default();
    let permits = Arc::new(Semaphore::new(0));
    let (noted, held) = (calls.clone(), permits.clone());
    let fails: PlainSubscriber = Arc::new(move |event| {
        let (calls, permits) = (noted.clone(), held.clone());
        Box::pin(async move {
            calls.add(&event.id);
            permits.acquire().await.expect("it stays open").forget();
            Err(AppError::internal("no".into()))
        })
    });

    // Enough connections for two events at once.
    let bus = create_bus_pool(&stage.bus_db.config(4));
    let queue = plain_queue(&stage, bus, Duration::from_secs(30));
    let consumer = consume_without_inbox(queue, fails, || {});
    calls.wait_for(1).await;
    sleep(Duration::from_millis(100)).await;
    assert_eq!(calls.ids(), [id(2)], "the first one by seq, alone");
    let leased = "SELECT message_id FROM queue_messages
                  WHERE leased_until BETWEEN NOW(3) + INTERVAL 50 SECOND AND NOW(3) + INTERVAL 60 SECOND
                  FOR UPDATE NOWAIT";
    assert_eq!(
        texts(&stage.bus, leased).await,
        [id(2)],
        "no lock stays on it"
    );
    permits.add_permits(2);
    let waits = "SELECT CONCAT_WS(' ', attempts, state, wait_seconds) FROM tries ORDER BY id";
    wait_for(&stage.bus, waits, &["1 waiting 30.0", "100 waiting 30.0"]).await;
    consumer.stop().await;
}

#[tokio::test]
async fn a_bad_event_is_dead_at_once() {
    let stage = consumer_stage(file!(), "bad_event").await;
    let mut bad = envelope(&id(1));
    bad["data"] = json!({ "reason": "Jane Roe" });
    let name = name_of(&stage);
    add_row(&stage, &name, &id(1), "venue.status", &bad).await;
    add_row(&stage, &name, &id(2), "unknown.thing", &json!("no event")).await;
    add(&stage, &[3]).await;
    let calls = Calls::default();

    let consumer = start(
        &stage,
        plain_subscriber(&calls, |_, _| Ok(())),
        Duration::from_millis(10),
    );
    calls.wait_for(1).await;
    wait_for(&stage.bus, WAITING, &[&id(1), &id(2)]).await;
    consumer.stop().await;

    assert_eq!(calls.ids(), [id(3)], "only the good one");
    assert_eq!(
        texts(&stage.bus, TRIES).await,
        ["1 invalid_event dead", "1 unknown_event dead"]
    );
    let died = "SELECT message_id FROM queue_messages WHERE leased_until IS NULL
                    AND died_at BETWEEN NOW(3) - INTERVAL 10 SECOND AND NOW(3) ORDER BY seq";
    assert_eq!(texts(&stage.bus, died).await, [id(1), id(2)]);
    let lines = log(&stage);
    for id in [id(1), id(2)] {
        let is_told = |line: &String| line.contains("ERROR ") && line.contains(&id);
        assert!(lines.iter().any(is_told), "{id} is missing: {lines:#?}");
    }
    assert!(!lines.concat().contains("Jane"), "{lines:#?}");
}

#[tokio::test]
async fn on_back_is_called_once_after_an_outage_and_not_at_the_start() {
    let stage = consumer_stage(file!(), "on_back").await;
    let proxy = Proxy::start(&stage.bus_db).await;
    add(&stage, &[1]).await;
    let calls = Calls::default();
    let back = Arc::new(AtomicUsize::new(0));
    let noted = back.clone();
    // A subscriber that fails is no outage.
    let fails_once = plain_subscriber(&calls, |_, run| {
        if run == 1 {
            return Err(AppError::internal("no".into()));
        }
        Ok(())
    });

    let consumer = consume_without_inbox(
        plain_queue(
            &stage,
            create_bus_pool(&proxy.config(&stage.bus_db)),
            Duration::from_millis(10),
        ),
        fails_once,
        move || {
            noted.fetch_add(1, Ordering::SeqCst);
        },
    );
    calls.wait_for(2).await;
    wait_for(&stage.bus, WAITING, &[]).await;
    assert_eq!(back.load(Ordering::SeqCst), 0, "not at the start");

    for outage in 1..=2 {
        proxy.down();
        wake(&stage);
        proxy.wait_for_refused(2).await;
        assert_eq!(
            back.load(Ordering::SeqCst),
            outage - 1,
            "the bus is still down"
        );
        proxy.up();
        wait_until("the call of on_back", || {
            back.load(Ordering::SeqCst) == outage
        })
        .await;
        // More rounds that go well, one of them with a failure.
        add(&stage, &[outage + 1]).await;
        wake(&stage);
        calls.wait_for(2 + 2 * outage).await;
        wait_for(&stage.bus, WAITING, &[]).await;
        assert_eq!(back.load(Ordering::SeqCst), outage, "once for each outage");
    }
    consumer.stop().await;
}

#[tokio::test]
async fn stop_ends_the_event_in_work_and_takes_no_new_one() {
    let stage = consumer_stage(file!(), "stops").await;
    add(&stage, &[1, 2]).await;
    let calls = Calls::default();
    let permits = Arc::new(Semaphore::new(0));
    let (noted, held) = (calls.clone(), permits.clone());
    let subscriber: PlainSubscriber = Arc::new(move |event| {
        let (calls, permits) = (noted.clone(), held.clone());
        Box::pin(async move {
            calls.add(&event.id);
            permits.acquire().await.expect("it stays open").forget();
            Ok(())
        })
    });

    let consumer = start(&stage, subscriber, Duration::from_millis(10));
    calls.wait_for(1).await;
    let mut stopping = tokio::spawn(async move { consumer.stop().await });
    let early = timeout(Duration::from_millis(100), &mut stopping).await;
    assert!(early.is_err(), "one event is in work");
    permits.add_permits(2);
    let stopped = timeout(Duration::from_secs(3), stopping).await;
    stopped.expect("it stops").expect("no panic");

    assert_eq!(calls.ids(), [id(1)], "no new one starts");
    let free = "SELECT message_id FROM queue_messages WHERE leased_until IS NULL ORDER BY seq";
    assert_eq!(
        texts(&stage.bus, free).await,
        [id(2)],
        "1 is done, and 2 waits"
    );
    assert_eq!(texts(&stage.bus, WAITING).await, [id(2)]);
}

/// Before the start the screens may have missed events too.
#[tokio::test]
async fn on_back_is_called_once_after_a_start_in_an_outage() {
    let stage = consumer_stage(file!(), "starts_in_an_outage").await;
    let proxy = Proxy::start(&stage.bus_db).await;
    proxy.down();
    add(&stage, &[1]).await;
    let calls = Calls::default();
    let back = Arc::new(AtomicUsize::new(0));
    let noted = back.clone();

    let bus = create_bus_pool(&proxy.config(&stage.bus_db));
    let consumer = consume_without_inbox(
        plain_queue(&stage, bus, Duration::from_millis(10)),
        plain_subscriber(&calls, |_, _| Ok(())),
        move || {
            noted.fetch_add(1, Ordering::SeqCst);
        },
    );
    proxy.wait_for_refused(2).await;
    assert_eq!(back.load(Ordering::SeqCst), 0, "the bus is still down");
    proxy.up();
    calls.wait_for(1).await;
    wait_until("the call of on_back", || back.load(Ordering::SeqCst) == 1).await;
    wait_for(&stage.bus, WAITING, &[]).await;
    consumer.stop().await;
    assert_eq!(back.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_paused_queue_takes_nothing_and_its_events_wait() {
    let stage = consumer_stage(file!(), "paused_plain").await;
    add(&stage, &[1]).await;
    let calls = Calls::default();
    let start = |is_paused| {
        let bus = create_bus_pool(&stage.bus_db.config(1));
        let queue = PlainQueue {
            is_paused,
            ..plain_queue(&stage, bus, Duration::from_millis(10))
        };
        consume_without_inbox(queue, plain_subscriber(&calls, |_, _| Ok(())), || {})
    };

    let paused = start(true);
    wake(&stage);
    sleep(Duration::from_millis(300)).await;
    paused.stop().await;
    assert!(calls.ids().is_empty(), "it is paused");
    let free = start(false);
    calls.wait_for(1).await;
    wait_for(&stage.bus, WAITING, &[]).await;
    free.stop().await;
    let lines = lines_of(&name_of(&stage));
    assert_eq!(lines.len(), 1, "only the paused one: {lines:#?}");
    assert!(lines[0].contains(" WARN "), "{}", lines[0]);
}
