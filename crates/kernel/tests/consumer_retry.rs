//! An event that fails is tried again and then set aside, and an outage counts no try. The first
//! twelve cases are those of `consume-lost-channel`, `consume-retry.integration` and
//! `edge-cases.integration`.

mod common;
#[allow(dead_code)] // Each test program uses only a part of these.
mod consumer_tools;
mod proxy;
#[allow(dead_code)]
mod relay_tools;

use std::sync::Arc;
use std::time::Duration;

use common::{run, texts};
use consumer_tools::{
    Calls, INBOX, SAVED, TRIES, WAITING, add, add_row, consumer_stage, envelope, held_subscriber,
    id, log, name_of, queue, save, subscriber, wait_for_lines, wake, worker,
};
use kernel::db::{create_bus_pool, create_pool};
use kernel::error::{AppError, ErrorCode};
use kernel::messaging::consumer::{Mode, Queue, Subscriber, consume};
use kernel::workers::Workers;
use proxy::Proxy;
use relay_tools::{Stage, break_bus, mend_bus, panic_at_the_next_line_of, wait_for};
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use tokio::time::{Instant, advance, pause, resume, sleep, timeout};

const WITHOUT_LEASE: &str =
    "SELECT message_id FROM queue_messages WHERE leased_until IS NULL ORDER BY seq";

#[tokio::test]
async fn reports_a_message_it_cannot_settle_and_subscribes_again_so_the_broker_delivers_it_once_more()
 {
    let stage = consumer_stage(file!(), "lost_channel").await;
    let proxy = Proxy::start(&stage.db).await;
    proxy.down();
    add(&stage, &[1]).await;
    let calls = Calls::default();
    let queue = Queue {
        pool: create_pool(&proxy.config(&stage.db)),
        ..queue(&stage, Mode::One)
    };

    // The bus gives the event, and the module has no connection for it.
    let consumer = consume(queue, subscriber(&calls, |_, _| Ok(())));
    wait_for_lines(&stage, 1).await;
    proxy.wait_for_refused(2).await;
    proxy.up();
    let started = Instant::now();
    calls.wait_for(1).await;
    let time = started.elapsed();
    wait_for(&stage.bus, WAITING, &[]).await;
    let lines = wait_for_lines(&stage, 2).await;
    consumer.stop().await;

    assert!(time < Duration::from_secs(6), "{time:?}");
    assert_outage(&lines);
    assert_eq!(calls.ids(), [id(1)]);
    assert!(texts(&stage.bus, TRIES).await.is_empty());
}

#[tokio::test]
async fn retry_and_dead_letter_queue_runs_a_poison_message_5_times_then_moves_it_to_queue_dlq_with_the_error_in_the()
 {
    let stage = consumer_stage(file!(), "poison").await;
    add(&stage, &[1]).await;
    let calls = Calls::default();
    let poison = subscriber(&calls, |event, _| {
        if event == id(1) {
            return Err(AppError::internal("boom".into()));
        }
        Ok(())
    });

    let consumer = consume(queue(&stage, Mode::One), poison);
    let tries = [
        "1 internal waiting",
        "2 internal waiting",
        "3 internal waiting",
        "4 internal waiting",
        "5 internal dead",
    ];
    wait_for(&stage.bus, TRIES, &tries).await;
    add(&stage, &[2]).await;
    wake(&stage);
    calls.wait_for(6).await;
    consumer.stop().await;

    // The dead one is not tried again, and the next event still comes.
    assert_eq!(calls.ids(), [id(1), id(1), id(1), id(1), id(1), id(2)]);
    assert_eq!(texts(&stage.pool, INBOX).await, [id(2)]);
    let dead = "SELECT message_id FROM queue_messages
                WHERE state = 'dead' AND leased_until IS NULL
                  AND died_at BETWEEN NOW(3) - INTERVAL 10 SECOND AND NOW(3)
                  AND CONCAT_WS(' ', queue, type, payload, traceparent, last_error) NOT LIKE '%boom%'";
    assert_eq!(texts(&stage.bus, dead).await, [id(1)]);

    let lines = log(&stage);
    assert_eq!(lines.len(), 6, "{lines:#?}");
    for (number, line) in (1..=5).zip(&lines) {
        assert!(line.contains(" WARN "), "{line}");
        for text in [
            &name_of(&stage),
            &id(1),
            "venue.status",
            &format!("attempt={number}"),
            "boom",
        ] {
            assert!(line.contains(text), "{text} is missing: {line}");
        }
    }
    assert!(lines[5].contains("ERROR "), "{}", lines[5]);
    assert!(lines[5].contains(&id(1)), "{}", lines[5]);
}

#[tokio::test]
async fn retry_and_dead_letter_queue_delivers_a_message_that_fails_twice_and_then_succeeds_and_keeps_the_dlq_empty()
 {
    let stage = consumer_stage(file!(), "fails_twice").await;
    add(&stage, &[1]).await;
    let calls = Calls::default();

    let flaky = subscriber(&calls, |_, run| {
        if run < 3 {
            return Err(AppError::internal("not yet".into()));
        }
        Ok(())
    });
    let consumer = consume(queue(&stage, Mode::One), flaky);
    calls.wait_for(3).await;
    wait_for(&stage.bus, WAITING, &[]).await;
    consumer.stop().await;

    assert_eq!(calls.ids().len(), 3);
    let tries = ["1 internal waiting", "2 internal waiting"];
    assert_eq!(texts(&stage.bus, TRIES).await, tries);
    assert_eq!(texts(&stage.pool, INBOX).await, [id(1)]);
    assert_eq!(texts(&stage.pool, SAVED).await, [id(1)]);
}

/// Event 1 has failed 0 times before, event 2 once, and so on. The trigger of the bus notes the wait
/// that the worker writes, so the test does not wait for it.
#[tokio::test]
async fn retry_and_dead_letter_queue_declares_the_retry_queues_with_ttls_of_1_s_10_s_60_s_and_5_min_by_default()
 {
    let stage = consumer_stage(file!(), "default_waits").await;
    let calls = Calls::default();
    let waits = "SELECT CONCAT(message_id, ' ', wait_seconds) FROM tries
                 WHERE attempts = RIGHT(message_id, 1) ORDER BY message_id";
    let mut expected = Vec::new();
    let mut consumers = Vec::new();
    for (name, mode, first, seconds) in [
        ("one.events", Mode::One, 10, [1, 10, 60, 300]),
        ("per_order.events", Mode::PerOrder(4), 20, [1, 10, 60, 300]),
        ("hold_order.events", Mode::HoldOrder, 30, [1, 2, 5, 10]),
    ] {
        for (number, seconds) in (1..).zip(seconds) {
            let id = id(first + number);
            add_row(&stage, name, &id, "venue.status", &envelope(&id)).await;
            expected.push(format!("{id} {seconds}.0"));
        }
        let pool = create_pool(&stage.db.config(4));
        let bus = create_bus_pool(&stage.bus_db.config(4));
        consumers.push(Queue::new(name, pool, bus, mode));
    }
    run(
        &stage.bus,
        "DROP TRIGGER note_try;
         UPDATE queue_messages SET attempts = RIGHT(message_id, 1) - 1;
         CREATE TRIGGER note_try AFTER UPDATE ON queue_messages FOR EACH ROW
             INSERT INTO tries (message_id, attempts, state, wait_seconds)
             SELECT NEW.message_id, NEW.attempts, NEW.state,
                 TIMESTAMPDIFF(MICROSECOND, NOW(3), NEW.next_attempt_at) / 1000000
             WHERE NEW.attempts <> OLD.attempts",
    )
    .await;

    let fails = subscriber(&calls, |_, _| Err(AppError::internal("no".into())));
    let consumers: Vec<_> = consumers
        .into_iter()
        .map(|queue| consume(queue, fails.clone()))
        .collect();
    calls.wait_for(12).await;
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    wait_for(&stage.bus, waits, &expected).await;
    for consumer in consumers {
        consumer.stop().await;
    }
}

#[tokio::test]
async fn broker_restart_in_the_middle_of_a_batch_loses_nothing_and_runs_each_handler_once() {
    let stage = consumer_stage(file!(), "restart").await;
    let (module, bus) = (
        Proxy::start(&stage.db).await,
        Proxy::start(&stage.bus_db).await,
    );
    let expected: Vec<String> = (1..=40).map(id).collect();
    for id in &expected {
        let data = envelope(id)["data"].clone();
        stage.add_event(id, "venue.status", data).await;
    }
    let calls = Calls::default();
    let queue = Queue {
        pool: create_pool(&module.config(&stage.db)),
        bus: create_bus_pool(&bus.config(&stage.bus_db)),
        ..queue(&stage, Mode::One)
    };
    let name = name_of(&stage);

    let relay = stage.start(&[("venue.status", &[&name])]);
    let consumer = consume(queue, subscriber(&calls, |_, _| Ok(())));
    calls.wait_for(5).await;
    module.down();
    bus.down();
    bus.wait_for_refused(1).await;
    assert!(calls.ids().len() < 40, "the outage is in the middle");
    module.up();
    bus.up();
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    wait_for(&stage.pool, SAVED, &expected).await;
    wait_for(&stage.bus, WAITING, &[]).await;
    consumer.stop().await;
    relay.stop().await;

    assert_eq!(texts(&stage.pool, INBOX).await, expected);
}

#[tokio::test]
async fn broker_reports_a_connection_failure_can_be_retried_and_closes_safely_when_nothing_is_open()
{
    let stage = consumer_stage(file!(), "bus_is_down").await;
    let proxy = Proxy::start(&stage.bus_db).await;
    proxy.down();
    add(&stage, &[1]).await;
    let calls = Calls::default();
    let queue = Queue {
        bus: create_bus_pool(&proxy.config(&stage.bus_db)),
        ..queue(&stage, Mode::One)
    };

    let consumer = consume(queue, subscriber(&calls, |_, _| Ok(())));
    proxy.wait_for_refused(2).await;
    assert_eq!(wait_for_lines(&stage, 1).await.len(), 1);
    proxy.up();
    calls.wait_for(1).await;
    let lines = wait_for_lines(&stage, 2).await;
    wait_for(&stage.bus, WAITING, &[]).await;
    consumer.stop().await;
    consumer.stop().await;

    assert_outage(&lines);
    assert!(texts(&stage.bus, TRIES).await.is_empty());
}

/// The worker has only the rights on rows, as the users of the server.
#[tokio::test]
async fn broker_uses_the_exchanges_that_already_exist_when_it_is_not_asked_to_declare_them() {
    let stage = consumer_stage(file!(), "only_rows").await;
    add(&stage, &[1, 2]).await;
    let calls = Calls::default();
    let queue = Queue {
        pool: stage.db.row_user().await,
        bus: stage.bus_db.row_user().await,
        waits: vec![Duration::from_millis(10)],
        ..queue(&stage, Mode::One)
    };

    let second_fails = subscriber(&calls, |event, _| {
        if event == id(2) {
            return Err(AppError::internal("no".into()));
        }
        Ok(())
    });
    let consumer = consume(queue, second_fails);
    wait_for(
        &stage.bus,
        TRIES,
        &["1 internal waiting", "2 internal dead"],
    )
    .await;
    consumer.stop().await;
    stage.db.drop_row_user().await;
    stage.bus_db.drop_row_user().await;

    assert_eq!(texts(&stage.pool, INBOX).await, [id(1)]);
    assert_eq!(texts(&stage.bus, WAITING).await, [id(2)]);
}

#[tokio::test]
async fn broker_ignores_a_channel_error_instead_of_crashing() {
    let stage = consumer_stage(file!(), "bus_answers_no").await;
    add(&stage, &[1]).await;
    break_bus(&stage).await;
    let calls = Calls::default();

    let consumer = consume(queue(&stage, Mode::One), subscriber(&calls, |_, _| Ok(())));
    wait_for_lines(&stage, 1).await;
    let name = format!("consumer.{}", name_of(&stage));
    let stopped = Workers::stopped();
    assert!(
        !stopped.iter().any(|worker| worker.starts_with(&name)),
        "{stopped:?}"
    );
    mend_bus(&stage).await;
    calls.wait_for(1).await;
    let lines = wait_for_lines(&stage, 2).await;
    consumer.stop().await;

    assert_outage(&lines);
    assert!(lines[0].contains("mysql 1146"), "{}", lines[0]);
}

#[tokio::test]
async fn consume_edge_cases_sends_a_message_without_id_one_that_is_not_json_and_an_unknown_event_to_the_dlq_and()
 {
    let stage = consumer_stage(file!(), "bad_events").await;
    let mut without_id = envelope(&id(1));
    without_id.as_object_mut().expect("an object").remove("id");
    without_id["data"]["reason"] = json!("Jane Roe");
    let bad = [
        ("venue.status", without_id, "invalid_event"),
        ("venue.status", json!("not json"), "invalid_event"),
        (
            "unknown.thing",
            json!({ "type": "unknown.thing" }),
            "unknown_event",
        ),
        // A known type with the event of another one.
        ("recipe.updated", envelope(&id(4)), "invalid_event"),
    ];
    for (number, (event_type, payload, _)) in (1..).zip(&bad) {
        add_row(&stage, &name_of(&stage), &id(number), event_type, payload).await;
    }
    add(&stage, &[5]).await;
    let calls = Calls::default();
    let queue = Queue {
        waits: vec![Duration::from_millis(10); 2],
        ..queue(&stage, Mode::One)
    };

    let consumer = consume(queue, subscriber(&calls, |_, _| Ok(())));
    let mut expected = Vec::new();
    for (number, (_, _, kind)) in (1..).zip(&bad) {
        for state in ["1 waiting", "2 waiting", "3 dead"] {
            expected.push(format!("{} {kind} {state}", id(number)));
        }
    }
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    let tries = "SELECT CONCAT_WS(' ', message_id, last_error, attempts, state) FROM tries
                 ORDER BY message_id, id";
    wait_for(&stage.bus, tries, &expected).await;
    calls.wait_for(1).await;
    consumer.stop().await;

    assert_eq!(calls.ids(), [id(5)], "only the good one");
    assert_eq!(texts(&stage.pool, INBOX).await, [id(5)]);
    let lines = log(&stage);
    for number in 1..=4 {
        let id = id(number);
        let of_event = lines.iter().filter(|line| line.contains(&id));
        assert_eq!(of_event.count(), 4, "3 tries and the end: {lines:#?}");
    }
    assert!(!lines.concat().contains("Jane"), "{lines:#?}");
}

/// The bus keeps the kind of each error and the log its text. Without a wait the first failure is the
/// last one.
#[tokio::test]
async fn consume_edge_cases_turns_a_rejection_that_is_not_an_error_into_the_x_error_header() {
    let stage = consumer_stage(file!(), "kinds").await;
    add(&stage, &[1, 2, 3, 4]).await;
    let subscriber: Subscriber = Arc::new(|event, tx| {
        Box::pin(async move {
            if event.id == id(1) {
                // An error without a cause.
                return Err(AppError::new(ErrorCode::NotFound, "plain text failure"));
            }
            if event.id == id(2) {
                return Err(AppError::internal("something broke".into()));
            }
            if event.id == id(3) {
                return Err(AppError::new(ErrorCode::Unavailable, "no provider"));
            }
            // A double key (1062) of the subscriber. Only the one of the worker means a repeat.
            sqlx::query("INSERT INTO inbox (message_id) VALUES (?)")
                .bind(&event.id)
                .execute(&mut **tx)
                .await?;
            Ok(())
        })
    });
    let queue = Queue {
        waits: Vec::new(),
        ..queue(&stage, Mode::One)
    };

    let consumer = consume(queue, subscriber);
    let tries = [
        "1 not_found dead",
        "1 internal dead",
        "1 unavailable dead",
        "1 internal dead",
    ];
    wait_for(&stage.bus, TRIES, &tries).await;
    consumer.stop().await;

    let lines = log(&stage).concat();
    for text in [
        "plain text failure",
        "something broke",
        "no provider",
        "mysql 1062",
    ] {
        assert!(lines.contains(text), "{text} is missing: {lines}");
    }
}

#[tokio::test]
async fn consume_edge_cases_retries_the_subscription_after_a_failure_and_can_be_stopped_while_it_subscribes()
 {
    let stage = consumer_stage(file!(), "stops_in_an_outage").await;
    let proxy = Proxy::start(&stage.bus_db).await;
    proxy.down();
    add(&stage, &[1]).await;
    let calls = Calls::default();
    let queue = Queue {
        bus: create_bus_pool(&proxy.config(&stage.bus_db)),
        ..queue(&stage, Mode::One)
    };
    let consumer = consume(queue, subscriber(&calls, |_, _| Ok(())));
    wait_for_lines(&stage, 1).await;
    proxy.up();
    calls.wait_for(1).await;
    wait_for(&stage.bus, WAITING, &[]).await;
    wait_for_lines(&stage, 2).await;

    proxy.down();
    add(&stage, &[2]).await;
    wake(&stage);
    wait_for_lines(&stage, 3).await;
    let stopped = timeout(Duration::from_secs(3), consumer.stop()).await;
    assert!(stopped.is_ok(), "it stops in the outage");
    proxy.up();
    assert_eq!(calls.ids(), [id(1)]);
    assert_eq!(texts(&stage.bus, WITHOUT_LEASE).await, [id(2)]);
}

/// The database of the module answers, but not with what the worker needs.
#[tokio::test]
async fn relay_edge_cases_keeps_polling_when_the_database_fails_with_or_without_an_error_callback()
{
    let stage = consumer_stage(file!(), "module_answers_no").await;
    run(&stage.pool, "RENAME TABLE inbox TO hidden").await;
    add(&stage, &[1]).await;
    let calls = Calls::default();

    let consumer = consume(queue(&stage, Mode::One), subscriber(&calls, |_, _| Ok(())));
    wait_for_lines(&stage, 1).await;
    run(&stage.pool, "RENAME TABLE hidden TO inbox").await;
    calls.wait_for(1).await;
    wait_for(&stage.bus, WAITING, &[]).await;
    let lines = wait_for_lines(&stage, 2).await;
    consumer.stop().await;

    assert_outage(&lines);
    assert_eq!(calls.ids(), [id(1)]);
    assert!(texts(&stage.bus, TRIES).await.is_empty());
}

#[tokio::test]
async fn a_panic_is_a_failed_try_and_a_waiting_event_holds_nobody_up() {
    let stage = consumer_stage(file!(), "panics").await;
    add(&stage, &[1, 2]).await;
    let calls = Calls::default();
    let queue = Queue {
        waits: vec![Duration::from_secs(60)],
        ..queue(&stage, Mode::One)
    };

    let first_panics = subscriber(&calls, |event, _| {
        assert!(event != id(1), "a name of a guest");
        Ok(())
    });
    let consumer = consume(queue, first_panics);
    calls.wait_for(2).await;
    wait_for(&stage.bus, WAITING, &[&id(1)]).await;
    consumer.stop().await;

    assert_eq!(calls.ids(), [id(1), id(2)]);
    assert_eq!(texts(&stage.bus, TRIES).await, ["1 panic waiting"]);
    assert_eq!(texts(&stage.pool, SAVED).await, [id(2)]);
    let lines = log(&stage).concat();
    assert!(!lines.contains("a name of a guest"), "{lines}");
}

/// The clock of tokio jumps. The one of MySQL goes on as before.
#[tokio::test]
async fn a_subscriber_that_hangs_fails_after_50_seconds() {
    let stage = consumer_stage(file!(), "hangs").await;
    add(&stage, &[1]).await;
    let calls = Calls::default();
    let noted = calls.clone();
    let hangs_once: Subscriber = Arc::new(move |event, tx| {
        let calls = noted.clone();
        Box::pin(async move {
            save(&event.id, tx).await?;
            if calls.add(&event.id) == 1 {
                std::future::pending::<()>().await;
            }
            Ok(())
        })
    });

    let consumer = consume(queue(&stage, Mode::One), hangs_once);
    calls.wait_for(1).await;
    jump(Duration::from_secs(48)).await;
    sleep(Duration::from_millis(100)).await;
    assert!(
        texts(&stage.bus, TRIES).await.is_empty(),
        "it has 50 seconds"
    );
    jump(Duration::from_secs(2)).await;
    calls.wait_for(2).await;
    wait_for(&stage.bus, WAITING, &[]).await;
    consumer.stop().await;

    assert_eq!(texts(&stage.bus, TRIES).await, ["1 timeout waiting"]);
    assert_eq!(texts(&stage.pool, SAVED).await, [id(1)]);
}

#[tokio::test]
async fn a_commit_without_an_answer_counts_no_try_and_the_event_comes_again() {
    let stage = consumer_stage(file!(), "lost_commit").await;
    let proxy = Arc::new(Proxy::start(&stage.db).await);
    add(&stage, &[1]).await;
    let calls = Calls::default();
    let queue = Queue {
        pool: create_pool(&proxy.config(&stage.db)),
        ..queue(&stage, Mode::One)
    };

    // What the worker sends next is the COMMIT.
    let cut = subscriber(&calls, move |_, run| {
        if run == 1 {
            proxy.cut_at_the_next_statement();
        }
        Ok(())
    });
    let consumer = consume(queue, cut);
    calls.wait_for(2).await;
    wait_for(&stage.bus, WAITING, &[]).await;
    let lines = wait_for_lines(&stage, 2).await;
    consumer.stop().await;

    assert_outage(&lines);
    assert_eq!(calls.ids().len(), 2);
    assert_eq!(texts(&stage.pool, SAVED).await, [id(1)]);
    assert!(texts(&stage.bus, TRIES).await.is_empty());
}

#[tokio::test]
async fn an_event_that_was_saved_and_not_removed_does_not_run_again() {
    let stage = consumer_stage(file!(), "last_step").await;
    run(
        &stage.bus,
        "CREATE TRIGGER refuse BEFORE DELETE ON queue_messages FOR EACH ROW
             SIGNAL SQLSTATE '45000' SET MESSAGE_TEXT = 'refused'",
    )
    .await;
    add(&stage, &[1]).await;
    let calls = Calls::default();

    let consumer = consume(queue(&stage, Mode::One), subscriber(&calls, |_, _| Ok(())));
    wait_for_lines(&stage, 1).await;
    assert_eq!(texts(&stage.pool, SAVED).await, [id(1)]);
    assert_eq!(texts(&stage.bus, WAITING).await, [id(1)]);
    run(&stage.bus, "DROP TRIGGER refuse").await;
    wait_for(&stage.bus, WAITING, &[]).await;
    consumer.stop().await;

    assert_eq!(calls.ids(), [id(1)]);
    assert!(texts(&stage.bus, TRIES).await.is_empty());
}

/// The round of the worker dies with an event in hand: its lease would go on for 60 seconds.
#[tokio::test]
async fn an_event_comes_again_after_its_worker_died() {
    let stage = consumer_stage(file!(), "dies").await;
    run(&stage.pool, "RENAME TABLE inbox TO hidden").await;
    add(&stage, &[1]).await;
    panic_at_the_next_line_of(&worker(&stage));
    let calls = Calls::default();

    let consumer = consume(queue(&stage, Mode::One), subscriber(&calls, |_, _| Ok(())));
    let lines = wait_for_lines(&stage, 1).await;
    assert!(lines[0].contains("guarded work panicked"), "{}", lines[0]);
    run(&stage.pool, "RENAME TABLE hidden TO inbox").await;
    calls.wait_for(1).await;
    wait_for(&stage.bus, WAITING, &[]).await;
    consumer.stop().await;

    assert_eq!(calls.ids(), [id(1)]);
    assert!(texts(&stage.bus, TRIES).await.is_empty());
}

#[tokio::test]
async fn one_signal_wakes_every_free_place_and_without_one_the_worker_looks_every_5_seconds() {
    let stage = consumer_stage(file!(), "wakes").await;
    let calls = Calls::default();
    let permits = Arc::new(Semaphore::new(1));
    let consumer = consume(
        queue(&stage, Mode::PerOrder(4)),
        held_subscriber(&calls, &permits),
    );
    add(&stage, &[1]).await;
    wake(&stage);
    calls.wait_for(1).await;
    wait_for(&stage.bus, WAITING, &[]).await;
    // Now all four places wait.
    sleep(Duration::from_millis(200)).await;

    add_at_once(&stage, &[2, 3, 4, 5]).await;
    let started = Instant::now();
    wake(&stage);
    calls.wait_for(5).await;
    let time = started.elapsed();
    assert!(
        time < Duration::from_secs(2),
        "all four are in work after {time:?}"
    );
    permits.add_permits(5);
    wait_for(&stage.bus, WAITING, &[]).await;
    sleep(Duration::from_millis(200)).await;

    add(&stage, &[6]).await;
    calls.wait_for(6).await;
    consumer.stop().await;
}

/// In one statement, so that no place finds the first of them before the others are there.
async fn add_at_once(stage: &Stage, numbers: &[usize]) {
    let rows: Vec<String> = numbers
        .iter()
        .map(|number| {
            let id = id(*number);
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

/// Moves the clock of tokio forward while nothing else waits for it.
async fn jump(time: Duration) {
    pause();
    advance(time).await;
    resume();
}

/// One line at the start of an outage and one at its end, however often the worker tried.
#[track_caller]
fn assert_outage(lines: &[String]) {
    assert_eq!(lines.len(), 2, "{lines:#?}");
    assert!(lines[0].contains("ERROR "), "{}", lines[0]);
    assert!(lines[1].contains(" INFO "), "{}", lines[1]);
}
