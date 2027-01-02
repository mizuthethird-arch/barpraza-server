//! Which events of a queue run at once, and which ones wait for each other.

mod common;
#[allow(dead_code)] // Each test program uses only a part of these.
mod consumer_tools;
#[allow(dead_code)]
mod relay_tools;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{run, texts};
use consumer_tools::{
    AT_REST, Calls, TRIES, WAITING, add, add_at_once, add_row, consumer_stage, envelope, id,
    name_of, queue, statements_in_2_seconds, subscriber, wait_for_lines, wait_until, wake,
};
use kernel::db::{create_bus_pool, create_pool};
use kernel::error::AppError;
use kernel::messaging::consumer::{Mode, Queue, Subscriber, consume};
use kernel::workers::lock;
use relay_tools::{Stage, wait_for};
use tokio::sync::Semaphore;
use tokio::time::sleep;

/// The queue of a test with enough connections for more events than the mode allows, so that only
/// the mode holds them back.
fn wide_queue(stage: &Stage, mode: Mode) -> Queue {
    Queue {
        pool: create_pool(&stage.db.config(8)),
        bus: create_bus_pool(&stage.bus_db.config(8)),
        ..queue(stage, mode)
    }
}

/// Puts events with their orders into the queue, before its worker starts.
async fn add_orders(stage: &Stage, events: &[(usize, Option<&str>)]) {
    for (number, order) in events {
        add(stage, &[*number]).await;
        set_order(stage, *number, *order).await;
    }
}

async fn set_order(stage: &Stage, number: usize, order: Option<&str>) {
    sqlx::query("UPDATE queue_messages SET order_key = ? WHERE message_id = ?")
        .bind(order)
        .bind(id(number))
        .execute(&stage.bus)
        .await
        .expect("the event has its order");
}

/// A subscriber whose events end one by one, as the test says.
#[derive(Clone, Default)]
struct Gate {
    calls: Calls,
    gates: Arc<Mutex<HashMap<String, Arc<Semaphore>>>>,
}

impl Gate {
    fn of(&self, id: &str) -> Arc<Semaphore> {
        let mut gates = lock(&self.gates);
        let gate = gates.entry(id.to_string());
        gate.or_insert_with(|| Arc::new(Semaphore::new(0))).clone()
    }

    fn open(&self, number: usize) {
        self.of(&id(number)).add_permits(1);
    }

    fn subscriber(&self) -> Subscriber {
        let gate = self.clone();
        Arc::new(move |event, _| {
            let gate = gate.clone();
            Box::pin(async move {
                gate.calls.add(&event.id);
                gate.of(&event.id)
                    .acquire()
                    .await
                    .expect("it stays open")
                    .forget();
                Ok(())
            })
        })
    }

    /// The events that have come, by their number.
    fn sorted(&self) -> Vec<String> {
        let mut ids = self.calls.ids();
        ids.sort_unstable();
        ids
    }
}

#[tokio::test]
async fn one_never_overlaps_and_follows_seq() {
    let stage = consumer_stage(file!(), "one").await;
    // The ids have another order than seq, and every third event has the same order.
    let numbers: Vec<usize> = (0..20).map(|place| (place * 7) % 20 + 1).collect();
    add(&stage, &numbers).await;
    run(
        &stage.bus,
        "UPDATE queue_messages SET order_key = 'a' WHERE seq % 3 = 0",
    )
    .await;
    let calls = Calls::default();
    let noted = calls.clone();
    let subscriber: Subscriber = Arc::new(move |event, _| {
        let calls = noted.clone();
        Box::pin(async move {
            calls.add(&format!("{} starts", event.id));
            // Later events are often faster than the ones before them.
            let time = event.id.bytes().last().unwrap_or_default() % 7;
            sleep(Duration::from_millis(u64::from(time) * 3)).await;
            calls.add(&format!("{} ends", event.id));
            Ok(())
        })
    });

    let consumer = consume(wide_queue(&stage, Mode::One), subscriber);
    calls.wait_for(40).await;
    consumer.stop().await;
    let expected: Vec<String> = numbers
        .iter()
        .flat_map(|number| {
            [
                format!("{} starts", id(*number)),
                format!("{} ends", id(*number)),
            ]
        })
        .collect();
    assert_eq!(calls.ids(), expected);
}

#[tokio::test]
async fn per_order_runs_four_at_once_and_never_two_of_one_order() {
    let stage = consumer_stage(file!(), "per_order").await;
    add_orders(
        &stage,
        &[
            (1, Some("a")),
            (2, Some("a")),
            (3, Some("b")),
            (4, Some("b")),
            (5, Some("c")),
            (6, None),
            (7, None),
            (8, None),
        ],
    )
    .await;
    // The same order is in work in another queue.
    add_row(
        &stage,
        "other.events",
        &id(9),
        "venue.status",
        &envelope(&id(9)),
    )
    .await;
    set_order(&stage, 9, Some("c")).await;
    run(
        &stage.bus,
        "UPDATE queue_messages SET leased_until = NOW(3) + INTERVAL 60 SECOND
         WHERE queue = 'other.events'",
    )
    .await;
    let gate = Gate::default();
    let consumer = consume(wide_queue(&stage, Mode::PerOrder(4)), gate.subscriber());

    // The first events of a and b hang. The one of a third order and one without an order pass.
    gate.calls.wait_for(4).await;
    sleep(Duration::from_millis(100)).await;
    assert_eq!(
        gate.sorted(),
        [1, 3, 5, 6].map(id),
        "no fifth one and none beside its order"
    );
    gate.open(5);
    gate.open(6);
    gate.calls.wait_for(6).await;
    sleep(Duration::from_millis(100)).await;
    assert_eq!(
        gate.sorted(),
        [1, 3, 5, 6, 7, 8].map(id),
        "two without an order run at once, and 2 and 4 wait"
    );
    gate.open(7);
    wait_for(
        &stage.bus,
        WAITING,
        &[1, 2, 3, 4, 8, 9].map(id).each_ref().map(String::as_str),
    )
    .await;
    sleep(Duration::from_millis(100)).await;
    assert_eq!(
        gate.calls.ids().len(),
        6,
        "a place is free, and 2 and 4 still wait"
    );

    gate.open(1);
    gate.calls.wait_for(7).await;
    assert_eq!(gate.calls.ids().last(), Some(&id(2)), "a is free again");
    for number in [2, 3, 4, 8] {
        gate.open(number);
    }
    gate.calls.wait_for(8).await;
    wait_for(&stage.bus, WAITING, &[&id(9)]).await;
    consumer.stop().await;
}

/// Two places that look for an event at the same moment must not take two of one order.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn per_order_never_runs_two_of_one_order_also_with_many_short_events() {
    let stage = consumer_stage(file!(), "many_short").await;
    add_at_once(&stage, 1..=200).await;
    run(
        &stage.bus,
        "UPDATE queue_messages SET order_key = RIGHT(message_id, 3) % 3",
    )
    .await;
    let (calls, overlaps) = (Calls::default(), Calls::default());
    let in_work = Arc::<[AtomicBool; 3]>::default();
    let (noted, beside) = (calls.clone(), overlaps.clone());
    let subscriber: Subscriber = Arc::new(move |event, _| {
        let (calls, overlaps, in_work) = (noted.clone(), beside.clone(), in_work.clone());
        Box::pin(async move {
            let number: usize = event.id[33..].parse().expect("the id ends with its number");
            let order = &in_work[number % 3];
            if order.swap(true, Ordering::SeqCst) {
                overlaps.add(&event.id);
            }
            sleep(Duration::from_millis(3)).await;
            order.store(false, Ordering::SeqCst);
            calls.add(&event.id);
            Ok(())
        })
    });

    let consumer = consume(wide_queue(&stage, Mode::PerOrder(4)), subscriber);
    calls.wait_for(200).await;
    consumer.stop().await;
    assert_eq!(overlaps.ids(), [""; 0], "beside another one of their order");
}

#[tokio::test]
async fn hold_order_lets_later_events_of_an_order_wait_for_the_next_try() {
    let stage = consumer_stage(file!(), "hold_order").await;
    // In another queue an event of the order b waits. It counts only there.
    add_row(
        &stage,
        "other.events",
        &id(9),
        "venue.status",
        &envelope(&id(9)),
    )
    .await;
    set_order(&stage, 9, Some("b")).await;
    add_orders(
        &stage,
        &[
            (5, Some("a")),
            (1, Some("a")),
            (2, Some("b")),
            (3, None),
            (4, None),
        ],
    )
    .await;
    let calls = Calls::default();
    // 5 is the first one of its order, and 3 has no order.
    let fail_once = subscriber(&calls, |event, run| {
        if run == 1 && (event == id(5) || event == id(3)) {
            return Err(AppError::internal("no".into()));
        }
        Ok(())
    });
    let queue = Queue {
        waits: vec![Duration::from_secs(60)],
        ..wide_queue(&stage, Mode::HoldOrder)
    };

    let consumer = consume(queue, fail_once);
    calls.wait_for(4).await;
    sleep(Duration::from_millis(100)).await;
    assert_eq!(
        calls.ids(),
        [5, 2, 3, 4].map(id),
        "only 1 waits for its order"
    );
    // Now only the order holds 1 back, not its time.
    wake(&stage);
    sleep(Duration::from_millis(100)).await;
    assert_eq!(calls.ids().len(), 4, "1 still waits");

    due(&stage).await;
    calls.wait_for(7).await;
    wait_for(&stage.bus, WAITING, &[&id(9)]).await;
    consumer.stop().await;
    let mut of_order = calls.ids();
    of_order.retain(|event| *event == id(5) || *event == id(1));
    assert_eq!(of_order, [5, 5, 1].map(id), "1 comes after the second try");
}

/// Ends every wait now.
async fn due(stage: &Stage) {
    run(
        &stage.bus,
        "UPDATE queue_messages SET next_attempt_at = NOW(3) WHERE next_attempt_at > NOW(3)",
    )
    .await;
    wake(stage);
}

#[tokio::test]
async fn hold_order_goes_on_after_18_seconds_when_the_first_event_is_dead() {
    let stage = consumer_stage(file!(), "hold_and_die").await;
    add_orders(&stage, &[(2, Some("a")), (1, Some("a"))]).await;
    let calls = Calls::default();
    let first_fails = subscriber(&calls, |event, _| {
        if event == id(2) {
            return Err(AppError::internal("no".into()));
        }
        Ok(())
    });
    // With the waits of its mode.
    let queue = Queue::new(
        &name_of(&stage),
        create_pool(&stage.db.config(1)),
        create_bus_pool(&stage.bus_db.config(1)),
        Mode::HoldOrder,
    );

    let consumer = consume(queue, first_fails);
    let all = [
        "1 internal waiting",
        "2 internal waiting",
        "3 internal waiting",
        "4 internal waiting",
        "5 internal dead",
    ];
    for number in 1..=4 {
        wait_for(&stage.bus, TRIES, &all[..number]).await;
        assert_eq!(calls.ids(), vec![id(2); number], "1 waits for its order");
        due(&stage).await;
    }
    wait_for(&stage.bus, TRIES, &all).await;
    calls.wait_for(6).await;
    wait_for(&stage.bus, WAITING, &[&id(2)]).await;
    consumer.stop().await;

    assert_eq!(calls.ids(), [2, 2, 2, 2, 2, 1].map(id));
    let waits = "SELECT CAST(SUM(wait_seconds) AS CHAR) FROM tries WHERE state = 'waiting'";
    assert_eq!(texts(&stage.bus, waits).await, ["18.0"]);
}

/// A payment that comes late must arrive before the refund that waits for it.
#[tokio::test]
async fn in_the_other_modes_a_waiting_event_holds_nobody_up() {
    for (name, mode) in [
        ("one_waits", Mode::One),
        ("per_order_waits", Mode::PerOrder(4)),
    ] {
        let stage = consumer_stage(file!(), name).await;
        add_orders(&stage, &[(2, Some("a")), (1, Some("a")), (3, Some("a"))]).await;
        let calls = Calls::default();
        let first_fails = subscriber(&calls, |event, _| {
            if event == id(2) {
                return Err(AppError::internal("no".into()));
            }
            Ok(())
        });
        let queue = Queue {
            waits: vec![Duration::from_secs(60)],
            ..wide_queue(&stage, mode)
        };

        let consumer = consume(queue, first_fails);
        wait_until("the later events of the order", || calls.ids().len() == 3).await;
        wait_for(&stage.bus, WAITING, &[&id(2)]).await;
        consumer.stop().await;
        assert_eq!(calls.ids(), [2, 1, 3].map(id), "{mode:?}");
        assert_eq!(
            texts(&stage.bus, TRIES).await,
            ["1 internal waiting"],
            "{mode:?}"
        );
    }
}

/// Event 2 is due and may not run: its order waits for the next try of event 1, or event 1 is in work.
#[tokio::test]
async fn a_worker_rests_while_an_order_holds_an_event_back() {
    let mut faults = Vec::new();
    for (name, mode, permits) in [
        ("hold_order_rests", Mode::HoldOrder, 1),
        ("per_order_rests", Mode::PerOrder(4), 0),
    ] {
        let stage = consumer_stage(file!(), name).await;
        add_orders(&stage, &[(1, Some("a")), (2, Some("a")), (3, None)]).await;
        let calls = Calls::default();
        let permits = Arc::new(Semaphore::new(permits));
        let (noted, held) = (calls.clone(), permits.clone());
        // With a permit event 1 fails at once, without one it stays in work.
        let subscriber: Subscriber = Arc::new(move |event, _| {
            let (calls, permits) = (noted.clone(), held.clone());
            Box::pin(async move {
                calls.add(&event.id);
                if event.id == id(1) {
                    permits.acquire().await.expect("it stays open").forget();
                    return Err(AppError::internal("no".into()));
                }
                Ok(())
            })
        });
        let queue = Queue {
            waits: vec![Duration::from_secs(60)],
            ..wide_queue(&stage, mode)
        };

        let consumer = consume(queue, subscriber);
        calls.wait_for(2).await;
        wait_for(&stage.bus, WAITING, &[&id(1), &id(2)]).await;
        sleep(Duration::from_millis(200)).await;
        let statements = statements_in_2_seconds(&stage).await;
        let mut ids = calls.ids();
        permits.add_permits(1);
        consumer.stop().await;

        ids.sort_unstable();
        assert_eq!(ids, [1, 3].map(id), "{mode:?}: 2 waits");
        if statements >= AT_REST {
            faults.push(format!("{mode:?}: {statements} statements in 2 s"));
        }
    }
    assert!(faults.is_empty(), "{faults:?}");
}

#[tokio::test]
async fn a_place_gives_back_only_its_own_event() {
    let stage = consumer_stage(file!(), "own_lease").await;
    let gate = Gate::default();
    gate.open(2);
    add(&stage, &[1]).await;
    let consumer = consume(wide_queue(&stage, Mode::PerOrder(4)), gate.subscriber());
    gate.calls.wait_for(1).await;
    let lease = "SELECT COALESCE(CAST(leased_until AS CHAR), 'none') FROM queue_messages
                 ORDER BY seq LIMIT 1";
    let taken = texts(&stage.bus, lease).await;

    // The last step of event 2 fails while event 1 is in work.
    run(
        &stage.bus,
        "CREATE TRIGGER refuse BEFORE DELETE ON queue_messages FOR EACH ROW
             SIGNAL SQLSTATE '45000' SET MESSAGE_TEXT = 'refused'",
    )
    .await;
    add(&stage, &[2]).await;
    wake(&stage);
    wait_for_lines(&stage, 1).await;
    run(&stage.bus, "DROP TRIGGER refuse").await;
    wait_for(&stage.bus, WAITING, &[&id(1)]).await;
    assert_eq!(
        texts(&stage.bus, lease).await,
        taken,
        "nobody else has taken event 1"
    );

    gate.open(1);
    wait_for(&stage.bus, WAITING, &[]).await;
    consumer.stop().await;
    assert_eq!(gate.calls.ids(), [1, 2].map(id), "each one runs once");
}
