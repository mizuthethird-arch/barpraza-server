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
    AT_REST, Calls, INBOX, SAVED, TRIES, WAITING, add, add_at_once, add_row, consumer_stage,
    envelope, held_subscriber, id, log, name_of, queue, save, statements_in_2_seconds, subscriber,
    wait_for_lines, wake, worker,
};
use kernel::db::{create_bus_pool, create_pool};
use kernel::error::{AppError, ErrorCode};
use kernel::messaging::consumer::{Mode, Queue, Subscriber, consume};
use kernel::workers::Workers;
use proxy::Proxy;
use relay_tools::{Stage, break_bus, mend_bus, panic_at_the_next_line_of, wait_for};
use serde_json::json;
use tokio::sync::{Semaphore, mpsc};
use tokio::time::{Instant, advance, pause, resume, sleep, timeout};

const WITHOUT_LEASE: &str =
    "SELECT message_id FROM queue_messages WHERE leased_until IS NULL ORDER BY seq";
const LEASED: &str =
    "SELECT message_id FROM queue_messages WHERE leased_until IS NOT NULL ORDER BY seq";
const WAITING_LOCKS: &str = "SELECT lock_status FROM performance_schema.data_locks
     WHERE object_schema = DATABASE() AND lock_status = 'WAITING'";
/// Each time that an event was given back: its last digit, its tries and its wait in seconds.
const GIVEN_BACK: &str = "SELECT CONCAT_WS(' ', RIGHT(message_id, 1), attempts, wait_seconds)
     FROM given_back ORDER BY id";
/// The statement that waits for the lock of the test.
const HANGING: &str = "SELECT state FROM performance_schema.processlist
     WHERE db = DATABASE() AND state = 'User lock'";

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
    let mut queues = Vec::new();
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
        queues.push(Queue::new(name, pool, bus, mode));
    }
    run(
        &stage.bus,
        "UPDATE queue_messages SET attempts = RIGHT(message_id, 1) - 1; DELETE FROM tries",
    )
    .await;

    let fails = subscriber(&calls, |_, _| Err(AppError::internal("no".into())));
    let consumers: Vec<_> = queues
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
    // Now the last step of event 1 has its answer too.
    sleep(Duration::from_millis(100)).await;

    proxy.down();
    add(&stage, &[2]).await;
    wake(&stage);
    let lines = wait_for_lines(&stage, 3).await;
    assert!(!lines[2].contains(" id="), "no event: {}", lines[2]);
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

/// A ROLLBACK would wait until MySQL has ended the statement. Until then the inbox row of event 1 is
/// locked, and each delivery of it ends before the subscriber. The statement ends when the test gives
/// its lock back, so it does not outlive the test.
#[tokio::test]
async fn a_statement_that_hangs_holds_nobody_up_and_is_one_try_until_it_ends() {
    let stage = consumer_stage(file!(), "statement_hangs").await;
    let mut other = stage.pool.acquire().await.expect("a connection is free");
    sqlx::query("SELECT GET_LOCK(DATABASE(), 0)")
        .execute(&mut *other)
        .await
        .expect("the test has the lock");
    add(&stage, &[1]).await;
    let calls = Calls::default();
    let noted = calls.clone();
    let hangs_once: Subscriber = Arc::new(move |event, tx| {
        let calls = noted.clone();
        Box::pin(async move {
            save(&event.id, tx).await?;
            if calls.add(&event.id) == 1 && event.id == id(1) {
                sqlx::query("SELECT GET_LOCK(DATABASE(), 60)")
                    .execute(&mut **tx)
                    .await?;
            }
            Ok(())
        })
    });

    let consumer = consume(queue(&stage, Mode::One), hangs_once);
    wait_for(&stage.pool, HANGING, &["User lock"]).await;
    jump(Duration::from_secs(50)).await;
    wait_for(&stage.bus, TRIES, &["1 timeout waiting"]).await;
    for number in 2..=4 {
        // The wait of an event that could not start.
        pass_in_mysql(&stage, 30).await;
        wake(&stage);
        // Event 1 is in work again. Its lease says so: MySQL keeps the locks of earlier deliveries
        // waiting too.
        wait_for(&stage.bus, LEASED, &[&id(1)]).await;
        add(&stage, &[number]).await;
        let started = Instant::now();
        while calls.ids().len() < number {
            let time = started.elapsed();
            assert!(
                time < Duration::from_secs(10),
                "event {number} waits for {time:?} behind event 1"
            );
            jump(Duration::from_secs(1)).await;
            sleep(Duration::from_millis(100)).await;
        }
    }
    assert_eq!(texts(&stage.pool, HANGING).await, ["User lock"]);
    assert_eq!(texts(&stage.bus, TRIES).await, ["1 timeout waiting"]);
    sqlx::query("SELECT RELEASE_LOCK(DATABASE())")
        .execute(&mut *other)
        .await
        .expect("the statement can end");
    pass_in_mysql(&stage, 30).await;
    wake(&stage);
    wait_for(&stage.bus, WAITING, &[]).await;
    consumer.stop().await;

    assert_eq!(calls.ids(), [1, 2, 3, 4, 1].map(id));
    assert_eq!(texts(&stage.pool, SAVED).await, [1, 2, 3, 4].map(id));
    assert_eq!(texts(&stage.bus, TRIES).await, ["1 timeout waiting"]);
}

/// The limit ends before the subscriber starts. Without waits a counted try would be the last one.
///
/// Each of the two events holds the queue for 6 seconds. They come again after 30, so the good one
/// behind them has its turn.
#[tokio::test]
async fn an_inbox_row_that_somebody_else_holds_for_5_seconds_counts_no_try_and_starves_nobody() {
    let stage = consumer_stage(file!(), "held_inbox_row").await;
    note_given_back(&stage).await;
    add(&stage, &[1, 2, 3]).await;
    let mut other = stage.pool.begin().await.expect("a transaction starts");
    sqlx::query("INSERT INTO inbox (message_id) VALUES (?), (?)")
        .bind(id(1))
        .bind(id(2))
        .execute(&mut *other)
        .await
        .expect("the rows are free");
    let calls = Calls::default();
    let queue = Queue {
        waits: Vec::new(),
        ..queue(&stage, Mode::One)
    };

    let consumer = consume(queue, subscriber(&calls, |_, _| Ok(())));
    let (locks, given_back) = (["WAITING"; 2], ["1 0 30.0", "2 0 30.0"]);
    for number in 1..=2 {
        // MySQL keeps the lock of the delivery before waiting too.
        wait_for(&stage.pool, WAITING_LOCKS, &locks[..number]).await;
        pass_in_mysql(&stage, 5).await;
        jump(Duration::from_secs(4)).await;
        sleep(Duration::from_millis(100)).await;
        let too_early = texts(&stage.bus, GIVEN_BACK).await;
        assert_eq!(too_early.len(), number - 1, "it has 5 seconds");
        jump(Duration::from_secs(1)).await;
        wait_for(&stage.bus, GIVEN_BACK, &given_back[..number]).await;
    }
    calls.wait_for(1).await;
    wait_for(&stage.bus, WAITING, &[&id(1), &id(2)]).await;
    assert_eq!(calls.ids(), [id(3)], "the other two were not called");
    other.rollback().await.expect("the rows are free again");
    pass_in_mysql(&stage, 30).await;
    wake(&stage);
    wait_for(&stage.bus, WAITING, &[]).await;
    consumer.stop().await;

    assert_eq!(calls.ids(), [3, 1, 2].map(id));
    assert!(texts(&stage.bus, TRIES).await.is_empty());
}

/// The limit ends after the subscriber. MySQL has saved the event, and the worker does not know it.
#[tokio::test]
async fn a_commit_without_an_answer_for_50_seconds_counts_no_try_and_is_saved_once() {
    let stage = consumer_stage(file!(), "mute_commit").await;
    let proxy = Arc::new(Proxy::start(&stage.db).await);
    add(&stage, &[1]).await;
    let calls = Calls::default();
    let queue = Queue {
        pool: create_pool(&proxy.config(&stage.db)),
        waits: Vec::new(),
        ..queue(&stage, Mode::One)
    };

    let mute = subscriber(&calls, move |_, _| {
        proxy.mute_from_the_next_statement();
        Ok(())
    });
    let consumer = consume(queue, mute);
    wait_for(&stage.pool, SAVED, &[&id(1)]).await;
    jump(Duration::from_secs(50)).await;
    let rows = "SELECT CONCAT_WS(' ', message_id, state, last_error) FROM queue_messages";
    wait_for(&stage.bus, rows, &[]).await;
    consumer.stop().await;

    assert_eq!(calls.ids(), [id(1)]);
    assert_eq!(texts(&stage.pool, SAVED).await, [id(1)]);
    assert!(texts(&stage.bus, TRIES).await.is_empty());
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

/// Another place has the event now, as after the end of the lease.
#[tokio::test]
async fn a_place_leaves_an_event_alone_whose_lease_is_not_its_own_any_more() {
    let stage = consumer_stage(file!(), "other_lease").await;
    let proxy = Arc::new(Proxy::start(&stage.db).await);
    let cases = ["ends well", "fails", "dies", "loses its commit"];
    for (number, case) in (1..).zip(cases) {
        let id = id(number);
        add_row(&stage, case, &id, "venue.status", &envelope(&id)).await;
        let calls = Calls::default();
        let (noted, bus, proxy_of_case) = (calls.clone(), stage.bus.clone(), proxy.clone());
        let subscriber: Subscriber = Arc::new(move |event, _| {
            let (calls, bus, proxy) = (noted.clone(), bus.clone(), proxy_of_case.clone());
            Box::pin(async move {
                sqlx::query(
                    "UPDATE queue_messages SET leased_until = NOW(3) + INTERVAL 600 SECOND
                     WHERE message_id = ?",
                )
                .bind(&event.id)
                .execute(&bus)
                .await?;
                calls.add(&event.id);
                match case {
                    "ends well" => {}
                    "loses its commit" => proxy.cut_at_the_next_statement(),
                    _ => return Err(AppError::internal("no".into())),
                }
                Ok(())
            })
        });
        let waits = if case == "dies" { 0 } else { 1 };
        let queue = Queue {
            name: case.to_string(),
            pool: create_pool(&proxy.config(&stage.db)),
            waits: vec![Duration::from_secs(60); waits],
            ..queue(&stage, Mode::One)
        };
        let consumer = consume(queue, subscriber);
        calls.wait_for(1).await;
        consumer.stop().await;
    }

    let untouched = "SELECT queue FROM queue_messages
                     WHERE state = 'waiting' AND attempts = 0
                       AND leased_until > NOW(3) + INTERVAL 500 SECOND ORDER BY seq";
    assert_eq!(texts(&stage.bus, untouched).await, cases);
}

/// The last step waits for a row that somebody else has locked.
#[tokio::test]
async fn a_step_on_the_bus_ends_after_5_seconds() {
    let stage = consumer_stage(file!(), "bus_hangs").await;
    add(&stage, &[1]).await;
    let calls = Calls::default();
    let (sender, mut locks) = mpsc::unbounded_channel();
    let (noted, bus) = (calls.clone(), stage.bus.clone());
    let locks_its_row: Subscriber = Arc::new(move |event, _| {
        let (calls, bus, sender) = (noted.clone(), bus.clone(), sender.clone());
        Box::pin(async move {
            let mut other = bus.begin().await?;
            sqlx::query("SELECT seq FROM queue_messages FOR UPDATE")
                .execute(&mut *other)
                .await?;
            sender.send(other).expect("the test keeps the lock");
            calls.add(&event.id);
            Ok(())
        })
    });

    let consumer = consume(queue(&stage, Mode::One), locks_its_row);
    wait_for(&stage.bus, WAITING_LOCKS, &["WAITING"]).await;
    jump(Duration::from_secs(5)).await;
    let lines = wait_for_lines(&stage, 1).await;
    assert!(lines[0].contains("ERROR "), "{}", lines[0]);
    assert!(
        lines[0].contains("the bus gave no answer for 5s"),
        "{}",
        lines[0]
    );
    let lock = locks.recv().await.expect("the row is locked");
    lock.rollback().await.expect("the lock ends");
    wait_for(&stage.bus, WAITING, &[]).await;
    consumer.stop().await;
    assert_eq!(calls.ids(), [id(1)]);
}

/// The round of the worker dies and cannot give its event back: the lease would go on for 60 seconds.
#[tokio::test]
async fn an_event_comes_again_after_its_worker_died() {
    let stage = consumer_stage(file!(), "dies").await;
    run(&stage.pool, "RENAME TABLE inbox TO hidden").await;
    run(
        &stage.bus,
        "CREATE TRIGGER keep_lease BEFORE UPDATE ON queue_messages FOR EACH ROW
             IF OLD.leased_until IS NOT NULL THEN SIGNAL SQLSTATE '45000'; END IF",
    )
    .await;
    add(&stage, &[1]).await;
    panic_at_the_next_line_of(&worker(&stage));
    let calls = Calls::default();

    let consumer = consume(queue(&stage, Mode::One), subscriber(&calls, |_, _| Ok(())));
    let lines = wait_for_lines(&stage, 1).await;
    assert!(lines[0].contains("guarded work panicked"), "{}", lines[0]);
    assert!(texts(&stage.bus, WITHOUT_LEASE).await.is_empty());
    run(&stage.pool, "RENAME TABLE hidden TO inbox").await;
    run(&stage.bus, "DROP TRIGGER keep_lease").await;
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

    add_at_once(&stage, 2..=5).await;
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

#[tokio::test]
async fn a_worker_looks_after_5_seconds_also_when_the_next_try_is_far_away() {
    let stage = consumer_stage(file!(), "far_away").await;
    add(&stage, &[1]).await;
    run(
        &stage.bus,
        "UPDATE queue_messages SET next_attempt_at = NOW(3) + INTERVAL 5 MINUTE",
    )
    .await;
    let calls = Calls::default();
    let consumer = consume(queue(&stage, Mode::One), subscriber(&calls, |_, _| Ok(())));
    // Now it waits.
    sleep(Duration::from_millis(200)).await;

    add(&stage, &[2]).await;
    calls.wait_for(1).await;
    consumer.stop().await;
    assert_eq!(calls.ids(), [id(2)]);
}

/// An error that belongs to one event alone. That event is the oldest one, and it must not be the
/// first one for ever. It is never dead, so only the log can name it.
#[tokio::test]
async fn an_event_whose_own_step_fails_holds_nobody_up_and_counts_no_try() {
    let mut without_id = Vec::new();
    for (name, calls_expected) in [("no_inbox_row", [2, 3, 1]), ("no_last_step", [1, 2, 3])] {
        let stage = consumer_stage(file!(), name).await;
        let (pool, place) = if name == "no_inbox_row" {
            (&stage.pool, "INSERT ON inbox FOR EACH ROW IF NEW")
        } else {
            (&stage.bus, "DELETE ON queue_messages FOR EACH ROW IF OLD")
        };
        let trigger = format!(
            "CREATE TRIGGER refuse BEFORE {place}.message_id = '{}' THEN
                 SIGNAL SQLSTATE '45000' SET MESSAGE_TEXT = 'refused'; END IF",
            id(1)
        );
        run(pool, &trigger).await;
        note_given_back(&stage).await;
        add(&stage, &[1, 2, 3]).await;
        let calls = Calls::default();

        let consumer = consume(queue(&stage, Mode::One), subscriber(&calls, |_, _| Ok(())));
        wait_for(&stage.bus, WAITING, &[&id(1)]).await;
        let first = texts(&stage.bus, GIVEN_BACK).await.swap_remove(0);
        assert_eq!(first, "1 0 2.0", "{name}: only a held queue needs more");
        run(pool, "DROP TRIGGER refuse").await;
        wait_for(&stage.bus, WAITING, &[]).await;
        consumer.stop().await;

        assert_eq!(calls.ids(), calls_expected.map(id), "{name}");
        assert!(texts(&stage.bus, TRIES).await.is_empty(), "{name}");
        let line = log(&stage).swap_remove(0);
        assert!(line.contains("ERROR "), "{name}: {line}");
        if !(line.contains(" id=") && line.contains(&id(1))) {
            without_id.push(line);
        }
    }
    assert!(without_id.is_empty(), "no id of event 1: {without_id:#?}");
}

/// Each place meets the outage, and between its tries it finds no event that is due.
#[tokio::test]
async fn an_outage_is_two_lines_also_with_four_places() {
    let stage = consumer_stage(file!(), "four_places_down").await;
    run(&stage.pool, "RENAME TABLE inbox TO hidden").await;
    add_at_once(&stage, 1..=4).await;
    let calls = Calls::default();

    let consumer = consume(
        queue(&stage, Mode::PerOrder(4)),
        subscriber(&calls, |_, _| Ok(())),
    );
    wait_for_lines(&stage, 1).await;
    sleep(Duration::from_secs(4)).await;
    run(&stage.pool, "RENAME TABLE hidden TO inbox").await;
    wait_for(&stage.bus, WAITING, &[]).await;
    wait_for_lines(&stage, 2).await;
    consumer.stop().await;

    assert_outage(&log(&stage));
    let mut ids = calls.ids();
    ids.sort_unstable();
    assert_eq!(ids, [1, 2, 3, 4].map(id));
    assert!(texts(&stage.bus, TRIES).await.is_empty());
}

/// Many events are due, so only the pause after the error keeps the worker at rest.
#[tokio::test]
async fn a_worker_rests_after_an_error_of_its_own_step() {
    let stage = consumer_stage(file!(), "rests_in_an_outage").await;
    run(&stage.pool, "RENAME TABLE inbox TO hidden").await;
    add_at_once(&stage, 1..=200).await;
    let calls = Calls::default();

    let consumer = consume(queue(&stage, Mode::One), subscriber(&calls, |_, _| Ok(())));
    wait_for_lines(&stage, 1).await;
    let statements = statements_in_2_seconds(&stage).await;
    consumer.stop().await;

    assert!(statements < AT_REST, "{statements} statements in 2 s");
    assert!(calls.ids().is_empty());
}

/// Moves the clock of tokio forward while nothing else waits for it.
async fn jump(time: Duration) {
    pause();
    advance(time).await;
    resume();
}

/// The clock of MySQL cannot jump, so the next tries of the queue come nearer.
async fn pass_in_mysql(stage: &Stage, seconds: u32) {
    let statement = format!(
        "UPDATE queue_messages SET next_attempt_at = next_attempt_at - INTERVAL {seconds} SECOND"
    );
    run(&stage.bus, &statement).await;
}

/// Notes the wait of each event that a worker gives back, for `GIVEN_BACK`.
async fn note_given_back(stage: &Stage) {
    run(
        &stage.bus,
        "CREATE TABLE given_back (
             id INT NOT NULL AUTO_INCREMENT PRIMARY KEY, message_id CHAR(36) NOT NULL,
             attempts INT NOT NULL, wait_seconds DECIMAL(10, 1) NOT NULL);
         CREATE TRIGGER note_given_back AFTER UPDATE ON queue_messages FOR EACH ROW
             INSERT INTO given_back (message_id, attempts, wait_seconds)
             SELECT NEW.message_id, NEW.attempts,
                 TIMESTAMPDIFF(MICROSECOND, NOW(3), NEW.next_attempt_at) / 1000000
             WHERE OLD.leased_until IS NOT NULL AND NEW.leased_until IS NULL",
    )
    .await;
}

/// One line at the start of an outage and one at its end, however often the worker tried.
#[track_caller]
fn assert_outage(lines: &[String]) {
    assert_eq!(lines.len(), 2, "{lines:#?}");
    assert!(lines[0].contains("ERROR "), "{}", lines[0]);
    assert!(lines[1].contains(" INFO "), "{}", lines[1]);
}
