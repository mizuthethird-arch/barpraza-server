//! The subscriptions of a module, and the work that waits for a commit.

mod common;
#[allow(dead_code)] // Each test program uses only a part of these.
mod consumer_tools;
#[allow(dead_code)]
mod proxy;
#[allow(dead_code)]
mod relay_tools;

use std::sync::Arc;
use std::time::Duration;

use common::texts;
use consumer_tools::{
    Calls, SAVED, TRIES, WAITING, add, consumer_stage, id, log, name_of, queue, save, subscriber,
    wait_until,
};
use kernel::db::{DbPool, create_bus_pool, create_pool, with_transaction};
use kernel::error::AppError;
use kernel::events::{Listener, Subscriptions, after_commit, routes};
use kernel::messaging::consumer::{Mode, Queue, Subscriber, consume};
use kernel::messaging::outbox::create_outbox;
use kernel::messaging::relay::start_relay;
use proxy::Proxy;
use relay_tools::{Stage, lines_of, wait_for};
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use tokio::time::{sleep, timeout};

#[tokio::test]
async fn a_module_gets_each_event_in_its_own_function() {
    let stage = consumer_stage(file!(), "own_function").await;
    let (created, cancelled) = (Calls::default(), Calls::default());
    let subscriptions = Subscriptions::new(&name_of(&stage), Mode::HoldOrder)
        .on("order.created", subscriber(&created, |_, _| Ok(())))
        .on("order.cancelled", subscriber(&cancelled, |_, _| Ok(())));
    assert_eq!(subscriptions.queue, name_of(&stage));
    assert_eq!(subscriptions.mode, Mode::HoldOrder);

    let order = json!({
        "order_id": "a", "number": 1, "channel": "web", "total_cents": 100,
        "pickup_at": "2027-01-01T13:00:00Z",
    });
    let mut ids = Vec::new();
    for (event_type, data) in [
        ("order.created", order.clone()),
        (
            "order.cancelled",
            json!({ "order_id": "a", "reason": null, "cancelled_by": null }),
        ),
        ("order.created", order),
        // Nobody has asked for this one.
        (
            "order.items_sent",
            json!({ "order_id": "a", "item_ids": [], "station": "bar" }),
        ),
    ] {
        ids.push(write(&stage, event_type, data).await);
    }

    let consumer = consume(
        queue(&stage, subscriptions.mode),
        subscriptions.subscriber(),
    );
    let routes = routes(&[vec![subscriptions.listener()]]).expect("the subscriptions are good");
    let pool = create_pool(&stage.db.config(4));
    let bus = create_bus_pool(&stage.bus_db.config(4));
    let relay = start_relay(&stage.module, pool, bus, routes);
    wait_for(&stage.pool, SAVED, &[&ids[0], &ids[1], &ids[2]]).await;
    wait_for(&stage.bus, WAITING, &[]).await;
    consumer.stop().await;
    relay.stop().await;

    assert_eq!(created.ids(), [ids[0].clone(), ids[2].clone()]);
    assert_eq!(cancelled.ids(), [ids[1].clone()]);
    assert_eq!(log(&stage), [""; 0]);
}

/// Writes an event as the module `ordering` does, and returns its id.
async fn write(stage: &Stage, event_type: &'static str, data: Value) -> String {
    let outbox = create_outbox("ordering", "bar-praza");
    with_transaction(&stage.pool, |tx| {
        Box::pin(async move { outbox.enqueue(tx, event_type, &data).await })
    })
    .await
    .expect("the event fits its contract")
}

#[test]
fn wrong_subscriptions_are_refused_at_the_start() {
    let longest = "a".repeat(100);
    let too_long = "a".repeat(101);
    // As `realtime.events` has it, without an inbox.
    let queue = |name: &str, types: &[&str]| Listener {
        queue: name.to_string(),
        types: types.iter().map(ToString::to_string).collect(),
    };
    let status = ["venue.status"];
    let mut faults = Vec::new();

    // What the message must name, and the queues of one module.
    let wrong = [
        (
            "order.unknown",
            vec![queue("x.events", &["venue.status", "order.unknown"])],
        ),
        ("order.*", vec![queue("x.events", &["order.*"])]),
        ("#", vec![queue("x.events", &["#"])]),
        ("Venue.status", vec![queue("x.events", &["Venue.status"])]),
        (
            "venue.status",
            vec![queue("x.events", &["venue.status", "venue.status"])],
        ),
        (
            "venue.status",
            vec![
                queue("x.events", &status),
                queue("x.other", &["order.created", "venue.status"]),
            ],
        ),
        ("queue", vec![queue("", &status)]),
        ("X.events", vec![queue("X.events", &status)]),
        ("x-events", vec![queue("x-events", &status)]),
        ("x events", vec![queue("x events", &status)]),
        ("x.events\n", vec![queue("x.events\n", &status)]),
        ("ñ.events", vec![queue("ñ.events", &status)]),
        (&too_long, vec![queue(&too_long, &status)]),
        // Two workers of one queue would lose events.
        (
            "good.events",
            vec![queue("good.events", &["order.created"])],
        ),
        (
            "x.events",
            vec![
                queue("x.events", &status),
                queue("x.events", &["order.created"]),
            ],
        ),
    ];
    for (name, module) in wrong {
        // Behind a good module, so that it is not enough to look at the first one.
        match routes(&[vec![queue("good.events", &status)], module]) {
            Ok(_) => faults.push(format!("{name:?} is not refused")),
            Err(error) => {
                let cause = error.cause().map(ToString::to_string).unwrap_or_default();
                if !cause.contains(name) {
                    faults.push(format!("{name:?} is not named: {cause}"));
                }
            }
        }
    }

    // Two modules have two inboxes, so both get the event.
    let good = routes(&[
        vec![queue(&longest, &status)],
        vec![
            queue("a_1.events", &["order.created", "venue.status"]),
            queue("b.events", &["order.cancelled"]),
        ],
    ]);
    match good {
        Ok(mut routes) => {
            let mut both = routes.remove("venue.status").unwrap_or_default();
            both.sort_unstable();
            if both != ["a_1.events", &longest]
                || routes.remove("order.created") != Some(vec!["a_1.events".to_string()])
                || routes.remove("order.cancelled") != Some(vec!["b.events".to_string()])
                || !routes.is_empty()
            {
                faults.push(format!("the routes are {both:?} and {routes:?}"));
            }
        }
        Err(error) => faults.push(format!("good ones are refused: {:?}", error.cause())),
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

/// `routes` sees a fault only when the listener keeps it.
#[test]
fn a_listener_has_every_type_of_its_subscriptions_as_it_was_given() {
    let types = ["order.created", "order.*", "order.created"];
    let calls = Calls::default();
    let subscriptions = types.iter().fold(
        Subscriptions::new("X events", Mode::One),
        |subscriptions, event_type| subscriptions.on(event_type, subscriber(&calls, |_, _| Ok(()))),
    );
    let mut listener = subscriptions.listener();
    listener.types.sort_unstable();
    let expected = Listener {
        queue: "X events".to_string(),
        types: ["order.*", "order.created", "order.created"]
            .map(String::from)
            .into(),
    };
    assert_eq!(listener, expected);
}

/// The type is in the contracts, but the module has no function for it any more.
#[tokio::test]
async fn an_event_without_a_function_in_its_queue_fails_as_unknown_event() {
    let stage = consumer_stage(file!(), "no_function").await;
    add(&stage, &[1]).await;
    let calls = Calls::default();
    let subscriptions = Subscriptions::new(&name_of(&stage), Mode::One)
        .on("order.created", subscriber(&calls, |_, _| Ok(())));
    let queue = Queue {
        waits: vec![Duration::from_millis(10)],
        ..queue(&stage, Mode::One)
    };

    let consumer = consume(queue, subscriptions.subscriber());
    let tries = ["1 unknown_event waiting", "2 unknown_event dead"];
    wait_for(&stage.bus, TRIES, &tries).await;
    consumer.stop().await;
    assert_eq!(calls.ids(), [""; 0]);
}

/// Notes the rows that somebody else can see, then its own name.
async fn look(pool: DbPool, calls: Calls, name: &'static str) {
    for id in texts(&pool, SAVED).await {
        calls.add(&id);
    }
    calls.add(name);
}

#[tokio::test]
async fn after_commit_runs_after_the_commit_and_a_panic_in_it_harms_nobody() {
    let stage = consumer_stage(file!(), "after_commit").await;
    let (pool, calls) = (stage.pool.clone(), Calls::default());
    let noted = calls.clone();

    let answer = with_transaction(&stage.pool, |tx| {
        Box::pin(async move {
            after_commit(tx, async { panic!("a name of a guest") });
            after_commit(tx, look(pool, noted.clone(), "work"));
            save(&id(1), tx).await?;
            // Time for work that does not wait.
            sleep(Duration::from_millis(50)).await;
            noted.add("end");
            Ok("answer")
        })
    })
    .await;
    assert_eq!(
        answer.expect("the panic is not the one of the caller"),
        "answer"
    );
    calls.wait_for(3).await;

    assert_eq!(calls.ids(), ["end".to_string(), id(1), "work".to_string()]);
    // No other test of this program panics.
    let panics = || lines_of("guarded work panicked");
    wait_until("the line of the panic", || !panics().is_empty()).await;
    assert_eq!(panics().len(), 1, "{:#?}", panics());
    assert!(panics()[0].contains(file!()), "its place: {}", panics()[0]);
    assert_eq!(lines_of("a name of a guest"), [""; 0]);
}

#[tokio::test]
async fn with_transaction_answers_before_the_work_after_the_commit_ends() {
    let stage = consumer_stage(file!(), "not_awaited").await;
    let calls = Calls::default();
    let permits = Arc::new(Semaphore::new(0));
    let (noted, held) = (calls.clone(), permits.clone());

    let answer = with_transaction(&stage.pool, |tx| {
        Box::pin(async move {
            after_commit(tx, async move {
                noted.add("starts");
                held.acquire().await.expect("it stays open").forget();
                noted.add("ends");
            });
            save(&id(1), tx).await
        })
    });
    let answer = timeout(Duration::from_secs(1), answer).await;
    answer
        .expect("the caller does not wait for the work")
        .expect("the transaction is saved");
    calls.wait_for(1).await;
    assert_eq!(calls.ids(), ["starts"]);
    permits.add_permits(1);
    calls.wait_for(2).await;
}

/// The guard stands for a lock: it is free when the work is dropped.
#[tokio::test]
async fn after_commit_drops_its_work_and_what_it_holds_when_nothing_was_saved() {
    let stage = consumer_stage(file!(), "rollback").await;
    let proxy = Proxy::start(&stage.db).await;
    let pool = create_pool(&proxy.config(&stage.db));
    let calls = Calls::default();

    for (case, fails) in [("rollback", true), ("lost commit", false)] {
        let guard = Arc::new(());
        let (held, noted, proxy) = (guard.clone(), calls.clone(), &proxy);
        let watched = &guard;
        let answer = with_transaction(&pool, |tx| {
            Box::pin(async move {
                after_commit(tx, async move {
                    noted.add(case);
                    drop(held);
                });
                save(&id(1), tx).await?;
                assert_eq!(Arc::strong_count(watched), 2, "{case}: the work waits");
                if fails {
                    return Err(AppError::internal("no".into()));
                }
                // What goes out next is the COMMIT.
                proxy.cut_at_the_next_statement();
                Ok(())
            })
        })
        .await;
        assert!(answer.is_err(), "{case} is an error");
        wait_until("the end of the guard", || Arc::strong_count(&guard) == 1).await;
    }

    assert_eq!(calls.ids(), [""; 0], "no work runs");
    assert!(texts(&stage.pool, SAVED).await.is_empty());
}

#[tokio::test]
async fn after_commit_works_in_a_subscriber() {
    let stage = consumer_stage(file!(), "in_a_subscriber").await;
    add(&stage, &[1]).await;
    let calls = Calls::default();
    let (pool, noted) = (stage.pool.clone(), calls.clone());
    let subscriber: Subscriber = Arc::new(move |event, tx| {
        let (pool, calls) = (pool.clone(), noted.clone());
        Box::pin(async move {
            after_commit(tx, look(pool, calls.clone(), "work"));
            save(&event.id, tx).await?;
            if calls.add("try") == 1 {
                return Err(AppError::internal("not yet".into()));
            }
            Ok(())
        })
    });

    let consumer = consume(queue(&stage, Mode::One), subscriber);
    calls.wait_for(4).await;
    wait_for(&stage.bus, WAITING, &[]).await;
    consumer.stop().await;

    let expected = [
        "try".to_string(),
        "try".to_string(),
        id(1),
        "work".to_string(),
    ];
    assert_eq!(calls.ids(), expected, "the failed try starts no work");
    assert_eq!(texts(&stage.bus, TRIES).await, ["1 internal waiting"]);
}
