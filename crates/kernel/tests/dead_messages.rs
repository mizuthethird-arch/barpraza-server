//! A dead message stays until a person decides, and an erasure empties the events of a person.

mod common;
#[allow(dead_code)] // Each test program uses only a part of these.
mod consumer_tools;
#[allow(dead_code)]
mod relay_tools;

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{run, texts};
use consumer_tools::{
    Calls, TRIES, WAITING, add, add_row, consumer_stage, envelope, id, name_of, queue, subscriber,
    wake,
};
use contracts::events::{asyncapi, parse};
use kernel::error::{AppError, ErrorCode};
use kernel::messaging::consumer::{Mode, Queue, Subscriber, consume};
use kernel::messaging::dead::{DeadMessage, count, list, remove, retry};
use kernel::messaging::forget_person;
use kernel::workers::lock;
use relay_tools::{Stage, wait_for};
use serde_json::{Value, json};
use time::macros::datetime;
use tokio::sync::Semaphore;
use tokio::time::{Instant, sleep, timeout};

/// What an erasure empties.
const PERSONAL: [&str; 5] = [
    "customer_name",
    "customer_phone",
    "customer_email",
    "email",
    "export_url",
];
const OWNERS: [&str; 4] = ["customer_id", "user_id", "order_id", "order_ids"];

const ROSA: &str = "rosa-id";
const ORDER: &str = "order-of-rosa";

/// Everything but the payload.
const COLUMNS: &str = "SELECT CONCAT_WS(' ', queue, message_id, type, attempts, next_attempt_at,
        seq, COALESCE(order_key, '-'), state, COALESCE(last_error, '-'), COALESCE(died_at, '-'))
    FROM queue_messages ORDER BY seq";
const PAYLOADS: &str = "SELECT CAST(payload AS CHAR) FROM queue_messages ORDER BY seq";

#[tokio::test]
async fn a_dead_message_survives_the_clean_up_and_a_year() {
    let stage = consumer_stage(file!(), "a_year").await;
    assert_eq!(count(&stage.bus).await.expect("count answers"), 0);
    add(&stage, &[1]).await;
    let calls = Calls::default();
    let queue = Queue {
        waits: Vec::new(),
        ..queue(&stage, Mode::One)
    };
    let fails = subscriber(&calls, |_, _| Err(AppError::internal("no".into())));
    let consumer = consume(queue, fails);
    wait_for(&stage.bus, TRIES, &["1 internal dead"]).await;

    // For a row, a year has passed when its times are a year old.
    let year = "- INTERVAL 366 DAY";
    run(
        &stage.bus,
        &format!("UPDATE queue_messages SET died_at = died_at {year}, next_attempt_at = next_attempt_at {year}"),
    )
    .await;
    let before = texts(&stage.bus, COLUMNS).await;
    stage.add(&id(2)).await;
    run(
        &stage.pool,
        &format!("UPDATE outbox SET published_at = NOW(3) {year}"),
    )
    .await;
    let relay = stage.start(&[("venue.status", &[&name_of(&stage)])]);
    // The clean-up of the relay has run when this old event is gone.
    wait_for(&stage.pool, "SELECT id FROM outbox", &[]).await;
    add(&stage, &[3]).await;
    wake(&stage);
    calls.wait_for(2).await;
    wait_for(&stage.bus, TRIES, &["1 internal dead"; 2]).await;
    relay.stop().await;
    consumer.stop().await;

    assert_eq!(calls.ids(), [id(1), id(3)], "the worker leaves it alone");
    assert_eq!(
        texts(&stage.bus, COLUMNS).await[..1],
        before,
        "the old one stays"
    );
    assert_eq!(count(&stage.bus).await.expect("count answers"), 2);
}

#[tokio::test]
async fn count_and_list_show_the_dead_messages_without_their_payload() {
    let stage = consumer_stage(file!(), "lists").await;
    for (number, queue) in [
        (3, "a.events"),
        (1, "a.events"),
        (2, "a.events"),
        (4, "b.events"),
    ] {
        let mut payload = envelope(&id(number));
        payload["data"]["reason"] = json!("Rosa");
        add_row(&stage, queue, &id(number), "venue.status", &payload).await;
    }
    run(
        &stage.bus,
        &format!(
            "UPDATE queue_messages SET state = 'dead', attempts = 5, last_error = 'timeout',
                 died_at = '2027-01-01 12:00:00.250' WHERE message_id <> '{}';
             UPDATE queue_messages SET order_key = '{ORDER}' WHERE message_id = '{}'",
            id(2),
            id(3)
        ),
    )
    .await;
    let dead = |number: usize, order_key: Option<&str>| DeadMessage {
        queue: "a.events".to_string(),
        id: id(number),
        event_type: "venue.status".to_string(),
        order_key: order_key.map(ToString::to_string),
        attempts: 5,
        last_error: Some("timeout".to_string()),
        died_at: datetime!(2027-01-01 12:00:00.250 UTC),
    };

    assert_eq!(
        count(&stage.bus).await.expect("count answers"),
        3,
        "in all queues"
    );
    let found = list(&stage.bus, "a.events").await.expect("list answers");
    assert_eq!(found, [dead(3, Some(ORDER)), dead(1, None)]);
    assert!(!format!("{found:?}").contains("Rosa"));
    let none = list(&stage.bus, "c.events").await.expect("list answers");
    assert_eq!(none, []);
}

#[tokio::test]
async fn retry_gives_a_dead_message_to_its_subscriber_again_with_all_its_tries() {
    let stage = consumer_stage(file!(), "retry").await;
    add(&stage, &[1, 2]).await;
    add_row(
        &stage,
        "other.events",
        &id(1),
        "venue.status",
        &envelope(&id(1)),
    )
    .await;
    kill_all(&stage).await;
    retry(&stage.bus, "other.events", &id(1))
        .await
        .expect("retry takes a dead message");
    let fresh = "SELECT queue FROM queue_messages WHERE state = 'waiting' AND attempts = 0
                     AND died_at IS NULL AND leased_until IS NULL
                     AND next_attempt_at BETWEEN NOW(3) - INTERVAL 10 SECOND AND NOW(3)";
    assert_eq!(
        texts(&stage.bus, fresh).await,
        ["other.events"],
        "it is as new"
    );

    let calls = Calls::default();
    let fails_once = subscriber(&calls, |event, run| {
        if event == id(1) && run == 1 {
            return Err(AppError::internal("no".into()));
        }
        Ok(())
    });
    let consumer = consume(queue(&stage, Mode::One), fails_once);
    add(&stage, &[3]).await;
    wake(&stage);
    calls.wait_for(1).await;
    wait_for(&stage.bus, WAITING, &[&id(1), &id(2), &id(1)]).await;

    // The worker waits now, and by itself it looks again only in 4 seconds.
    sleep(Duration::from_secs(1)).await;
    let started = Instant::now();
    retry(&stage.bus, &name_of(&stage), &id(1))
        .await
        .expect("retry takes a dead message");
    calls.wait_for(3).await;
    let time = started.elapsed();
    wait_for(&stage.bus, WAITING, &[&id(2), &id(1)]).await;
    consumer.stop().await;
    assert!(
        time < Duration::from_secs(2),
        "retry wakes the worker: {time:?}"
    );
    assert_eq!(calls.ids(), [id(3), id(1), id(1)]);
    let tries = "SELECT CONCAT(attempts, ' ', state) FROM tries WHERE attempts > 0";
    assert_eq!(
        texts(&stage.bus, tries).await,
        ["1 waiting"],
        "it starts at 0"
    );
}

#[tokio::test]
async fn remove_takes_away_one_dead_message() {
    let stage = consumer_stage(file!(), "remove").await;
    add(&stage, &[1, 2]).await;
    add_row(
        &stage,
        "other.events",
        &id(1),
        "venue.status",
        &envelope(&id(1)),
    )
    .await;
    kill_all(&stage).await;

    remove(&stage.bus, &name_of(&stage), &id(1))
        .await
        .expect("remove takes a dead message");
    let left = "SELECT CONCAT(queue, ' ', message_id) FROM queue_messages ORDER BY seq";
    let expected = [
        format!("{} {}", name_of(&stage), id(2)),
        format!("other.events {}", id(1)),
    ];
    assert_eq!(texts(&stage.bus, left).await, expected, "one is gone");
}

#[tokio::test]
async fn retry_and_remove_refuse_a_waiting_message_and_an_unknown_one() {
    let stage = consumer_stage(file!(), "refuse").await;
    add(&stage, &[1]).await;
    kill_all(&stage).await;
    add(&stage, &[2]).await;
    run(
        &stage.bus,
        &format!(
            "UPDATE queue_messages SET attempts = 3, next_attempt_at = NOW(3) + INTERVAL 1 HOUR
             WHERE message_id = '{}'",
            id(2)
        ),
    )
    .await;
    let before = texts(&stage.bus, COLUMNS).await;
    let name = name_of(&stage);

    let mut faults = Vec::new();
    for (case, queue, id) in [
        ("waiting", name.as_str(), id(2)),
        ("unknown", &name, id(3)),
        ("dead in another queue", "other.events", id(1)),
        ("no id", &name, String::new()),
    ] {
        for (function, answer) in [
            ("retry", retry(&stage.bus, queue, &id).await),
            ("remove", remove(&stage.bus, queue, &id).await),
        ] {
            match answer {
                Err(error) if error.code == ErrorCode::NotFound => {}
                other => faults.push(format!("{function}, {case}: {other:?}")),
            }
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
    assert_eq!(texts(&stage.bus, COLUMNS).await, before);
}

/// An `order.created` of this person, with the dish Vino rosado.
fn order(number: usize, customer_id: Option<&str>, order_id: &str, name: &str) -> Value {
    json!({
        "id": id(number),
        "type": "order.created",
        "occurred_at": "2027-01-01T12:00:00.000Z",
        "producer": "ordering",
        "venue_id": "bar-praza",
        "data": {
            "order_id": order_id, "number": number, "channel": "web", "total_cents": 1250,
            "pickup_at": "2027-01-01T13:00:00Z",
            "customer_id": customer_id,
            "customer_name": name,
            "customer_phone": "+34600000000",
            "customer_email": "rosa@example.com",
            "items": [{ "variant_id": "v1", "name": "Vino rosado", "qty": 2 }],
        },
    })
}

#[tokio::test]
async fn forget_person_empties_the_events_of_these_ids_and_nothing_else() {
    let stage = consumer_stage(file!(), "forget").await;
    let cancelled = json!({ "order_id": ORDER, "reason": "Rosa", "cancelled_by": null });
    let other = json!({ "user_id": "other-id", "email": "rosa@example.com" });
    let rows = [
        // By the customer, in an order that is not in the list.
        (
            "order.created",
            order(1, Some(ROSA), "an old order", "Rosa"),
        ),
        // As a guest, by the order.
        ("order.created", order(2, None, ORDER, "Rosa")),
        // Somebody else, once with texts that look like her.
        (
            "order.created",
            order(3, Some("other-id"), "other order", "Rosa"),
        ),
        ("order.created", order(4, None, "another order", ROSA)),
        ("order.created", order(5, Some("ROSA-ID-2"), "rosa", ORDER)),
        ("customer.registered", json!({ "data": other })),
        // Hers, but without one of the five fields.
        ("order.cancelled", json!({ "data": cancelled })),
        ("venue.status", json!("Rosa, not an event")),
    ];
    for (number, (event_type, payload)) in (1..).zip(&rows) {
        add_row(&stage, &name_of(&stage), &id(number), event_type, payload).await;
    }
    // Every second one is dead.
    run(
        &stage.bus,
        "UPDATE queue_messages SET state = 'dead', attempts = 5, last_error = 'internal',
             died_at = NOW(3) WHERE RIGHT(message_id, 1) % 2 = 1",
    )
    .await;
    let columns = texts(&stage.bus, COLUMNS).await;
    let payloads = texts(&stage.bus, PAYLOADS).await;

    let changed = forget_person(&stage.bus, None, &[]).await;
    assert_eq!(changed.expect("without an id there is nothing to do"), 0);
    let changed = forget_person(&stage.bus, None, &["x' OR '1'='1".to_string()]).await;
    assert_eq!(changed.expect("an unknown order is no error"), 0);
    assert_eq!(
        texts(&stage.bus, PAYLOADS).await,
        payloads,
        "nobody is meant"
    );

    let orders = ["unknown".to_string(), ORDER.to_string()];
    let changed = forget_person(&stage.bus, Some(ROSA), &orders).await;
    assert_eq!(
        changed.expect("her events are emptied"),
        2,
        "changed events"
    );

    assert_eq!(
        texts(&stage.bus, COLUMNS).await,
        columns,
        "no event is gone"
    );
    let found = texts(&stage.bus, PAYLOADS).await;
    for (found, (_, payload)) in found.iter().zip(&rows).take(2) {
        let mut expected = payload.clone();
        for field in ["customer_name", "customer_phone", "customer_email"] {
            expected["data"][field] = Value::Null;
        }
        let found: Value = serde_json::from_str(found).expect("it is JSON");
        assert_eq!(found, expected);
    }
    assert_eq!(found[2..], payloads[2..], "the events of the others");
    let again = forget_person(&stage.bus, Some(ROSA), &orders).await;
    assert_eq!(again.expect("a second call is no error"), 0, "nothing left");
}

/// MySQL cannot sort a payload over 256 KB (error 1038). Without these keys it must sort.
#[tokio::test]
async fn forget_person_empties_large_events_too() {
    let stage = consumer_stage(file!(), "large").await;
    run(
        &stage.bus,
        "ALTER TABLE queue_messages ALTER INDEX uq_queue_messages_seq INVISIBLE,
             ALTER INDEX idx_queue_messages_state INVISIBLE,
             ALTER INDEX idx_queue_messages_order INVISIBLE",
    )
    .await;
    for number in 1..=10 {
        let mut payload = order(number, Some(ROSA), ORDER, "Rosa");
        if number % 5 == 0 {
            payload["data"]["items"][0]["name"] = json!("x".repeat(300 * 1024));
        }
        add_row(
            &stage,
            &name_of(&stage),
            &id(number),
            "order.created",
            &payload,
        )
        .await;
    }

    let changed = forget_person(&stage.bus, Some(ROSA), &[]).await;
    assert_eq!(changed.expect("a large event is no error"), 10);
    let left = "SELECT message_id FROM queue_messages
                WHERE payload->>'$.data.customer_name' <> 'null'";
    assert_eq!(texts(&stage.bus, left).await, [""; 0]);
}

#[tokio::test]
async fn forget_person_knows_every_event_type_of_the_contracts_with_personal_data() {
    let stage = consumer_stage(file!(), "every_type").await;
    // A new type of asyncapi.yaml with one of the five fields needs a row here.
    let registered = json!({
        "user_id": ROSA, "venue_id": "bar-praza", "email": "rosa@example.com", "consents": "[]",
    });
    let export_ready = json!({
        "customer_id": ROSA, "email": "rosa@example.com", "export_url": "https://example.com/rosa",
        "expires_at": "2027-01-02T12:00:00Z", "locale": "gl",
    });
    let rows = [
        (
            "order.created",
            "ordering",
            order(1, Some(ROSA), ORDER, "Rosa")["data"].take(),
        ),
        ("customer.registered", "identity", registered),
        ("customer.export_ready", "customers", export_ready),
    ];
    let contracts = asyncapi().expect("the contracts are there");
    let messages = &contracts["components"]["messages"];
    let mut expected_types = BTreeSet::new();
    for (event_type, message) in messages.as_object().expect("there are events") {
        let fields = fields_of(&message["payload"]);
        if PERSONAL.iter().any(|name| fields.contains(*name))
            && OWNERS.iter().any(|name| fields.contains(*name))
        {
            expected_types.insert(event_type.as_str());
        }
    }
    let types: BTreeSet<&str> = rows.iter().map(|(event_type, ..)| *event_type).collect();
    assert_eq!(types, expected_types, "one row for each type");

    let mut expected = Vec::new();
    for (number, (event_type, producer, data)) in (1..).zip(rows) {
        let mut payload = envelope(&id(number));
        payload["type"] = json!(event_type);
        payload["producer"] = json!(producer);
        payload["data"] = data;
        parse(event_type, &payload).expect("the row fits its contract");
        add_row(&stage, &name_of(&stage), &id(number), event_type, &payload).await;

        let contract = &messages[event_type]["payload"]["properties"]["data"]["properties"];
        for name in PERSONAL {
            let types = &contract[name]["type"];
            if types.is_null() {
                continue;
            }
            assert!(
                payload["data"][name].is_string(),
                "{event_type} fills {name}"
            );
            let allows_null = types
                .as_array()
                .is_some_and(|types| types.contains(&json!("null")));
            payload["data"][name] = if allows_null { Value::Null } else { json!("") };
        }
        expected.push((event_type, payload));
    }

    let changed = forget_person(&stage.bus, Some(ROSA), &[ORDER.to_string()]).await;
    assert_eq!(
        changed.expect("her events are emptied"),
        3,
        "changed events"
    );
    let found = texts(&stage.bus, PAYLOADS).await;
    for (found, (event_type, expected)) in found.iter().zip(&expected) {
        let found: Value = serde_json::from_str(found).expect("it is JSON");
        assert_eq!(&found, expected, "{event_type}");
        parse(event_type, &found).expect("the event still fits its contract");
    }
}

/// The names of all fields of a schema, at every depth.
fn fields_of(schema: &Value) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    if let Some(properties) = schema["properties"].as_object() {
        names.extend(properties.keys().cloned());
    }
    let inner: Vec<&Value> = match schema {
        Value::Object(object) => object.values().collect(),
        Value::Array(items) => items.iter().collect(),
        _ => Vec::new(),
    };
    names.extend(inner.into_iter().flat_map(fields_of));
    names
}

#[tokio::test]
async fn forget_person_does_not_skip_an_event_that_is_in_work() {
    let stage = consumer_stage(file!(), "in_work").await;
    // Another worker locks this row while it takes it.
    let payload = order(1, Some(ROSA), ORDER, "Rosa");
    add_row(&stage, "other.events", &id(1), "order.created", &payload).await;
    let mut lock_of_worker = stage.bus.begin().await.expect("the bus answers");
    sqlx::query("SELECT seq FROM queue_messages FOR UPDATE")
        .execute(&mut *lock_of_worker)
        .await
        .expect("the row is locked");
    let bus = stage.bus.clone();
    let mut forgets = tokio::spawn(async move {
        forget_person(&bus, Some(ROSA), &[])
            .await
            .map_err(|error| error.code)
    });
    let early = timeout(Duration::from_millis(200), &mut forgets).await;
    lock_of_worker.rollback().await.expect("the lock ends");
    let changed = match early {
        Ok(answer) => answer,
        Err(_) => timeout(Duration::from_secs(10), forgets)
            .await
            .expect("it goes on after the lock"),
    };
    assert_eq!(
        changed.expect("no panic"),
        Ok(1),
        "the locked event is not skipped"
    );

    // The subscriber of this one has it in its hands, and then it fails.
    let payload = order(2, Some(ROSA), ORDER, "Rosa");
    add_row(&stage, &name_of(&stage), &id(2), "order.created", &payload).await;
    let calls = Calls::default();
    let permits = Arc::new(Semaphore::new(0));
    let (noted, held) = (calls.clone(), permits.clone());
    let subscriber: Subscriber = Arc::new(move |event, _| {
        let (calls, permits) = (noted.clone(), held.clone());
        Box::pin(async move {
            calls.add(&event.data["customer_name"].to_string());
            permits.acquire().await.expect("it stays open").forget();
            Err(AppError::internal("no".into()))
        })
    });
    let queue = Queue {
        waits: vec![Duration::from_secs(60)],
        ..queue(&stage, Mode::One)
    };
    let consumer = consume(queue, subscriber);
    calls.wait_for(1).await;
    let bus = stage.bus.clone();
    let mut forgets = tokio::spawn(async move { forget_person(&bus, Some(ROSA), &[]).await });
    // It may end now or wait for the subscriber.
    let early = timeout(Duration::from_millis(200), &mut forgets).await;
    permits.add_permits(2);
    wait_for(&stage.bus, TRIES, &["1 internal waiting"]).await;
    let answer = match early {
        Ok(answer) => answer,
        Err(_) => timeout(Duration::from_secs(10), forgets)
            .await
            .expect("it goes on after the subscriber"),
    };
    answer.expect("no panic").expect("the events are emptied");
    run(
        &stage.bus,
        "UPDATE queue_messages SET next_attempt_at = NOW(3)",
    )
    .await;
    wake(&stage);
    calls.wait_for(2).await;
    consumer.stop().await;
    assert_eq!(
        calls.ids(),
        ["\"Rosa\"", "null"],
        "the next try has no name"
    );
}

/// The erasure of the customers runs in a subscriber, and its own event names the person.
#[tokio::test]
async fn forget_person_can_be_called_by_the_subscriber_of_the_erasure() {
    let stage = consumer_stage(file!(), "erasure").await;
    let mut event = envelope(&id(1));
    event["type"] = json!("customer.erasure_requested");
    event["producer"] = json!("customers");
    event["data"] = json!({
        "customer_id": ROSA, "request_id": "r1", "due_at": "2027-02-01T12:00:00Z",
        "order_ids": [ORDER],
    });
    parse("customer.erasure_requested", &event).expect("the event fits its contract");
    add_row(
        &stage,
        &name_of(&stage),
        &id(1),
        "customer.erasure_requested",
        &event,
    )
    .await;
    let waiting = order(2, None, ORDER, "Rosa");
    add_row(&stage, "other.events", &id(2), "order.created", &waiting).await;
    let changed = Arc::new(Mutex::new(Vec::new()));
    let (bus, noted) = (stage.bus.clone(), changed.clone());
    let subscriber: Subscriber = Arc::new(move |_, _| {
        let (bus, changed) = (bus.clone(), noted.clone());
        Box::pin(async move {
            let number = forget_person(&bus, Some(ROSA), &[ORDER.to_string()]).await?;
            lock(&changed).push(number);
            Ok(())
        })
    });

    let consumer = consume(queue(&stage, Mode::One), subscriber);
    wait_for(&stage.bus, WAITING, &[&id(2)]).await;
    consumer.stop().await;
    assert_eq!(*lock(&changed), [1], "it does not wait for itself");
}

/// Makes every event in the queues dead, after five tries.
async fn kill_all(stage: &Stage) {
    run(
        &stage.bus,
        "UPDATE queue_messages SET state = 'dead', attempts = 5, last_error = 'internal',
             died_at = NOW(3) - INTERVAL 1 DAY, next_attempt_at = NOW(3) - INTERVAL 1 DAY;
         DELETE FROM tries",
    )
    .await;
}
