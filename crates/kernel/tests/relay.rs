//! The relay copies the events of an outbox to the queues on the bus. The first four cases are
//! those of `outbox-relay`, `relay-locks` and `relay-purge.integration.test.ts`.

mod common;
mod relay_tools;

use std::path::Path;
use std::time::Duration;

use common::{database, run, texts};
use contracts::events::venue::VenueStatus;
use kernel::db::{create_bus_pool, create_pool, with_transaction};
use kernel::messaging::outbox::create_outbox;
use kernel::messaging::relay::signal;
use kernel::migrate::{migrate_down, run_migrations};
use kernel::workers::Workers;
use relay_tools::{
    BUS_MIGRATIONS, COPIED, PUBLISHED, UNPUBLISHED, break_bus, mend_bus, stage, wait_for,
};
use serde_json::{Value, json};
use tokio::time::{advance, pause, resume, timeout};

const ONE_QUEUE: &[(&str, &[&str])] = &[("venue.status", &["ops.events"])];

#[tokio::test]
async fn outbox_and_relay_publishes_a_row_enqueued_while_the_relay_was_stopped_exactly_once_with_routing_key_venue()
 {
    let stage = stage(file!(), "exactly_once").await;
    let id = with_transaction(&stage.pool, |tx| {
        Box::pin(async move {
            let outbox = create_outbox("venue", "bar-praza");
            outbox.enqueue(tx, "venue.status", &status()).await
        })
    })
    .await
    .expect("the event is saved");
    assert_eq!(texts(&stage.pool, UNPUBLISHED).await, [id.as_str()]);

    let relay = stage.start(ONE_QUEUE);
    wait_for(&stage.pool, PUBLISHED, &[&id]).await;
    // One more round shows that the first event does not come again.
    stage.add("later").await;
    wait_for(&stage.pool, PUBLISHED, &[&id, "later"]).await;
    relay.stop().await;

    assert_eq!(texts(&stage.bus, COPIED).await, [id.as_str(), "later"]);
    let (event_type, payload): (String, Value) =
        sqlx::query_as("SELECT type, payload FROM queue_messages WHERE message_id = ?")
            .bind(&id)
            .fetch_one(&stage.bus)
            .await
            .expect("the message is read");
    assert_eq!(event_type, "venue.status");
    let saved: Value = sqlx::query_scalar("SELECT payload FROM outbox WHERE id = ?")
        .bind(&id)
        .fetch_one(&stage.pool)
        .await
        .expect("the event is read");
    assert_eq!(payload, saved);
    assert_eq!(payload["id"], id);

    // A new message is free, due and never tried.
    let fresh = "SELECT CONCAT_WS(' ', queue, state, attempts) FROM queue_messages
                 WHERE leased_until IS NULL AND last_error IS NULL AND died_at IS NULL
                 AND order_key IS NULL AND traceparent IS NULL
                 AND next_attempt_at BETWEEN NOW(3) - INTERVAL 1 MINUTE AND NOW(3)";
    assert_eq!(
        texts(&stage.bus, fresh).await,
        ["ops.events waiting 0", "ops.events waiting 0"]
    );
}

#[tokio::test]
async fn relay_locks_lets_a_service_insert_an_outbox_row_while_a_batch_is_being_published() {
    let stage = stage(file!(), "insert_during_a_batch").await;
    stage.add("first").await;
    // The relay waits for this open transaction on the same key.
    let mut blocker = stage.bus.begin().await.expect("the transaction begins");
    sqlx::query(
        "INSERT INTO queue_messages (queue, message_id, type, payload, next_attempt_at, state)
         VALUES ('ops.events', 'first', 'venue.status', '{}', NOW(3), 'waiting')",
    )
    .execute(&mut *blocker)
    .await
    .expect("the key is taken");

    let relay = stage.start(ONE_QUEUE);
    let waiting = "SELECT DISTINCT LOCK_STATUS FROM performance_schema.data_locks
                   WHERE OBJECT_SCHEMA = DATABASE() AND LOCK_STATUS = 'WAITING'";
    wait_for(&stage.bus, waiting, &["WAITING"]).await;
    let inserted = timeout(Duration::from_secs(5), stage.add("second")).await;
    blocker.rollback().await.expect("the key is free again");

    assert!(inserted.is_ok(), "the insert waits for the batch");
    wait_for(&stage.pool, PUBLISHED, &["first", "second"]).await;
    relay.stop().await;
    assert_eq!(texts(&stage.bus, COPIED).await, ["first", "second"]);
}

#[tokio::test]
async fn relay_purge_deletes_published_rows_older_than_7_days_and_keeps_newer_and_unpublished_rows()
{
    let stage = stage(file!(), "older_than_7_days").await;
    stage.add("new").await;
    run(
        &stage.pool,
        "INSERT INTO outbox (id, type, payload, occurred_at, published_at) VALUES
         ('old', 'venue.status', '{}', NOW(3) - INTERVAL 8 DAY, NOW(3) - INTERVAL 8 DAY),
         ('recent', 'venue.status', '{}', NOW(3) - INTERVAL 9 DAY, NOW(3) - INTERVAL 6 DAY)",
    )
    .await;
    run(
        &stage.pool,
        "UPDATE outbox SET occurred_at = NOW(3) - INTERVAL 8 DAY WHERE id = 'new'",
    )
    .await;
    // The relay skips a locked row, so this one stays unpublished.
    let mut lock = stage.pool.begin().await.expect("the transaction begins");
    sqlx::query("SELECT id FROM outbox WHERE id = 'new' FOR UPDATE")
        .execute(&mut *lock)
        .await
        .expect("the row is locked");

    let relay = stage.start(ONE_QUEUE);
    let ids = "SELECT id FROM outbox ORDER BY id";
    wait_for(&stage.pool, ids, &["new", "recent"]).await;
    relay.stop().await;
    assert_eq!(texts(&stage.pool, UNPUBLISHED).await, ["new"]);
}

#[tokio::test]
async fn relay_purge_reports_a_publish_failure_counts_the_attempt_and_keeps_the_row_unpublished() {
    let stage = stage(file!(), "publish_failure").await;
    stage.add("first").await;
    stage.add("second").await;
    break_bus(&stage).await;

    let relay = stage.start(ONE_QUEUE);
    let line = stage.wait_for_lines(1).await.remove(0);
    assert!(line.contains("mysql 1146"), "{line}");
    let tried = "SELECT id FROM outbox WHERE attempts >= 2 ORDER BY id";
    wait_for(&stage.pool, tried, &["first", "second"]).await;
    relay.stop().await;

    assert_eq!(texts(&stage.pool, UNPUBLISHED).await, ["first", "second"]);
    // Each round has tried both.
    let attempts = "SELECT DISTINCT CAST(attempts AS CHAR) FROM outbox";
    assert_eq!(texts(&stage.pool, attempts).await.len(), 1);
}

#[tokio::test]
async fn bus_rows_keep_the_order_of_the_outbox() {
    let stage = stage(file!(), "keep_the_order").await;
    let mut ids = Vec::new();
    // Three events in one transaction, then two in their own.
    for number in [3, 1, 1] {
        let saved = with_transaction(&stage.pool, |tx| {
            Box::pin(async move {
                let outbox = create_outbox("venue", "bar-praza");
                let mut ids = Vec::new();
                for _ in 0..number {
                    ids.push(outbox.enqueue(tx, "venue.status", &status()).await?);
                }
                Ok(ids)
            })
        });
        ids.extend(saved.await.expect("the events are saved"));
    }

    let relay = stage.start(ONE_QUEUE);
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    wait_for(&stage.pool, PUBLISHED, &ids).await;
    relay.stop().await;

    assert_eq!(texts(&stage.bus, COPIED).await, ids);
}

#[tokio::test]
async fn inbox_and_keys_are_cleaned() {
    let stage = stage(file!(), "inbox_and_keys").await;
    run(
        &stage.pool,
        "INSERT INTO inbox VALUES ('old', NOW(3) - INTERVAL 31 DAY), ('recent', NOW(3) - INTERVAL 29 DAY);
         INSERT INTO idempotency_keys (`key`, scope, request_hash, expires_at) VALUES
         ('expired', 's', '', NOW(3) - INTERVAL 1 MINUTE), ('valid', 's', '', NOW(3) + INTERVAL 1 HOUR)",
    )
    .await;

    let relay = stage.start(&[]);
    wait_for(&stage.pool, "SELECT message_id FROM inbox", &["recent"]).await;
    let keys = "SELECT `key` FROM idempotency_keys";
    wait_for(&stage.pool, keys, &["valid"]).await;
    relay.stop().await;
}

#[tokio::test]
async fn bus_pool_reads_committed() {
    let config = database(file!(), "reads_committed").await.config(3);
    let bus = create_bus_pool(&config);

    let mut connections = Vec::new();
    for _ in 0..3 {
        connections.push(bus.acquire().await.expect("a connection is free"));
    }
    let query = "SELECT CONCAT_WS(' ', @@transaction_isolation, @@sql_mode, @@time_zone)";
    for connection in &mut connections {
        let session: String = sqlx::query_scalar(query)
            .fetch_one(&mut **connection)
            .await
            .expect("the session answers");
        // Everything else is as in the pool of a module.
        let module = texts(&create_pool(&config), query).await.remove(0);
        assert_eq!(session, module.replace("REPEATABLE-READ", "READ-COMMITTED"));
    }
}

#[tokio::test]
async fn the_bus_has_the_table_of_the_plan() {
    let stage = stage(file!(), "table_of_the_plan").await;
    let folder = Path::new(BUS_MIGRATIONS);
    migrate_down(&stage.bus, 2, folder)
        .await
        .expect("the tables go away");
    run_migrations(&stage.bus, folder)
        .await
        .expect("the tables come back");

    let columns =
        "SELECT CONCAT_WS(' ', TABLE_NAME, COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COLUMN_DEFAULT)
                   FROM information_schema.COLUMNS
                   WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME <> 'schema_migrations'
                   ORDER BY TABLE_NAME, COLUMN_NAME";
    let found = texts(&stage.bus, columns).await;
    let expected = [
        "job_runs last_run_at datetime(3) ",
        "job_runs name varchar(100) NO",
        "queue_messages attempts int unsigned NO 0",
        "queue_messages died_at datetime(3) YES",
        "queue_messages last_error varchar(64) YES",
        "queue_messages leased_until datetime(3) YES",
        "queue_messages message_id char(36) NO",
        "queue_messages next_attempt_at datetime(3) NO",
        "queue_messages order_key varchar(64) YES",
        "queue_messages payload json NO",
        "queue_messages queue varchar(100) NO",
        "queue_messages seq bigint unsigned NO",
        "queue_messages state enum('waiting','dead') NO",
        "queue_messages traceparent varchar(55) YES",
        "queue_messages type varchar(100) NO",
        "rate_limits hits int unsigned NO",
        "rate_limits limit_key char(64) NO",
        "rate_limits window_ends_at datetime(3) NO",
    ];
    assert_eq!(found.len(), expected.len(), "{found:#?}");
    for (found, expected) in found.iter().zip(expected) {
        // The plan names no default for a time and the state, and no NOT NULL for last_run_at.
        assert!(found.starts_with(expected), "{found} is not {expected}");
    }

    let keys = "SELECT CONCAT(TABLE_NAME, ': ', IF(MAX(NON_UNIQUE), '', 'unique '),
                GROUP_CONCAT(COLUMN_NAME ORDER BY SEQ_IN_INDEX))
                FROM information_schema.STATISTICS
                WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME <> 'schema_migrations'
                GROUP BY TABLE_NAME, INDEX_NAME ORDER BY 1";
    assert_eq!(
        texts(&stage.bus, keys).await,
        [
            "job_runs: unique name",
            "queue_messages: queue,order_key,seq",
            "queue_messages: queue,state,seq",
            "queue_messages: unique queue,message_id",
            "queue_messages: unique seq",
            "rate_limits: unique limit_key",
            "rate_limits: window_ends_at"
        ]
    );
}

#[tokio::test]
async fn each_queue_gets_its_row_and_an_event_without_one_is_only_marked() {
    let stage = stage(file!(), "each_queue").await;
    stage
        .add_event("nobody", "venue.hours_changed", json!({}))
        .await;
    stage.add("both").await;

    let relay = stage.start(&[("venue.status", &["ops.events", "realtime.events"])]);
    wait_for(&stage.pool, PUBLISHED, &["nobody", "both"]).await;
    relay.stop().await;

    let rows = "SELECT CONCAT_WS(' ', queue, message_id) FROM queue_messages ORDER BY queue";
    assert_eq!(
        texts(&stage.bus, rows).await,
        ["ops.events both", "realtime.events both"]
    );
    // A success counts as an attempt too.
    let attempts = "SELECT CAST(attempts AS CHAR) FROM outbox";
    assert_eq!(texts(&stage.pool, attempts).await, ["1", "1"]);
}

#[tokio::test]
async fn a_repeated_row_changes_nothing() {
    let stage = stage(file!(), "repeated_row").await;
    run(
        &stage.bus,
        "INSERT INTO queue_messages
         (queue, message_id, type, payload, attempts, next_attempt_at, leased_until, state, last_error)
         VALUES ('ops.events', 'again', 'venue.status', '{\"a\": 1}', 3, NOW(3) + INTERVAL 1 HOUR,
         NOW(3), 'dead', 'internal')",
    )
    .await;
    let row = "SELECT CONCAT_WS(' ', queue, message_id, type, payload, attempts, next_attempt_at,
               leased_until, seq, state, last_error) FROM queue_messages WHERE message_id = 'again'";
    let before = texts(&stage.bus, row).await;
    stage.add("again").await;
    stage.add("other").await;
    // The relay never gives an event up.
    run(
        &stage.pool,
        "UPDATE outbox SET attempts = 100000 WHERE id = 'other'",
    )
    .await;

    let relay = stage.start(ONE_QUEUE);
    wait_for(&stage.pool, PUBLISHED, &["again", "other"]).await;
    relay.stop().await;

    assert_eq!(texts(&stage.bus, row).await, before);
    assert_eq!(texts(&stage.bus, COPIED).await, ["again", "other"]);
}

#[tokio::test]
async fn a_queue_name_that_does_not_fit_is_an_error() {
    let long = "q".repeat(101);
    refuses_a_long_value("long_queue", &long, "order-1").await;
}

#[tokio::test]
async fn an_order_id_that_does_not_fit_is_an_error() {
    let long = "o".repeat(65);
    refuses_a_long_value("long_order_id", "ops.events", &long).await;
}

/// MySQL would cut the value with INSERT IGNORE, and nobody would find the message.
async fn refuses_a_long_value(module: &str, queue: &str, order_id: &str) {
    let stage = stage(file!(), module).await;
    let data = json!({ "order_id": order_id });
    stage.add_event("long", "venue.status", data).await;

    let relay = stage.start(&[("venue.status", &[queue])]);
    let line = stage.wait_for_lines(1).await.remove(0);
    relay.stop().await;

    assert!(line.contains("mysql 1406"), "{line}");
    assert!(!line.contains(order_id), "{line}");
    assert!(texts(&stage.bus, COPIED).await.is_empty());
    let attempts = "SELECT id FROM outbox WHERE published_at IS NULL AND attempts >= 1";
    assert_eq!(texts(&stage.pool, attempts).await, ["long"]);
}

#[tokio::test]
async fn the_order_id_becomes_the_order_key() {
    let stage = stage(file!(), "order_key").await;
    let fits = "o".repeat(64);
    let rows = [
        ("1", json!({ "order_id": "order-1" }), "order-1"),
        ("2", json!({ "order_id": fits }), &fits),
        ("3", json!({ "order_id": 5 }), "none"),
        ("4", json!({ "order_id": null }), "none"),
        ("5", json!({ "lines": [{ "order_id": "deeper" }] }), "none"),
    ];
    for (id, data, _) in &rows {
        stage.add_event(id, "venue.status", data.clone()).await;
    }

    let relay = stage.start(ONE_QUEUE);
    wait_for(&stage.bus, COPIED, &["1", "2", "3", "4", "5"]).await;
    relay.stop().await;

    let keys = "SELECT COALESCE(order_key, 'none') FROM queue_messages ORDER BY seq";
    assert_eq!(
        texts(&stage.bus, keys).await,
        rows.each_ref().map(|(_, _, key)| *key)
    );
}

#[tokio::test]
async fn many_rows_leave_in_batches_of_100() {
    let stage = stage(file!(), "batches").await;
    // Two rows share each millisecond. The newest pair has the smallest ids.
    run(
        &stage.pool,
        "INSERT INTO outbox (id, type, payload, occurred_at)
         WITH RECURSIVE n (i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < 249)
         SELECT LPAD(998 - 2 * (i DIV 2) + i % 2, 3, '0'), 'venue.status', '{\"data\": {}}',
         NOW(3) - INTERVAL 1 MINUTE + INTERVAL (i DIV 2) * 1000 MICROSECOND FROM n",
    )
    .await;
    let ids = texts(
        &stage.pool,
        "SELECT id FROM outbox ORDER BY occurred_at, id",
    )
    .await;
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();

    let relay = stage.start(ONE_QUEUE);
    wait_for(&stage.pool, PUBLISHED, &ids).await;
    relay.stop().await;

    assert_eq!(texts(&stage.bus, COPIED).await, ids);
    let too_large = "SELECT CAST(COUNT(*) AS CHAR) FROM outbox
                     GROUP BY published_at HAVING COUNT(*) > 100";
    assert!(texts(&stage.pool, too_large).await.is_empty());
}

/// MySQL cannot sort a text that is longer than its sort buffer of 256 KB (1038).
#[tokio::test]
async fn a_large_event_leaves_with_99_small_ones() {
    large_event_leaves("large_of_100", 99, 300 * 1024).await;
}

#[tokio::test]
async fn a_large_event_leaves_with_10_small_ones() {
    large_event_leaves("large_of_11", 10, 300 * 1024).await;
}

/// `enqueue` takes up to 1,048,576 bytes with the envelope.
#[tokio::test]
async fn the_largest_event_leaves() {
    large_event_leaves("largest", 2, 1_048_576 - 400).await;
}

/// The large event stands in the middle of the small ones.
async fn large_event_leaves(module: &str, small: usize, bytes: usize) {
    let stage = stage(file!(), module).await;
    // Without this MySQL counts the rows again after a while, and then it may read them by their key
    // and sort nothing.
    run(&stage.pool, "ALTER TABLE outbox STATS_AUTO_RECALC = 0").await;
    let large = VenueStatus {
        reason: Some("x".repeat(bytes)),
        ..status()
    };
    let ids = with_transaction(&stage.pool, |tx| {
        Box::pin(async move {
            let outbox = create_outbox("venue", "bar-praza");
            let mut ids = Vec::new();
            for number in 0..=small {
                let event = if number == small / 2 {
                    &large
                } else {
                    &status()
                };
                ids.push(outbox.enqueue(tx, "venue.status", event).await?);
            }
            Ok(ids)
        })
    })
    .await
    .expect("the events are saved");
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();

    let relay = stage.start(ONE_QUEUE);
    wait_for(&stage.pool, PUBLISHED, &ids).await;
    relay.stop().await;

    assert_eq!(texts(&stage.bus, COPIED).await, ids);
    let longest = "SELECT CAST(MAX(LENGTH(payload->>'$.data.reason')) AS CHAR) FROM queue_messages";
    assert_eq!(texts(&stage.bus, longest).await, [bytes.to_string()]);
    assert!(stage.log().is_empty(), "{:#?}", stage.log());
}

#[tokio::test]
async fn a_locked_row_does_not_hold_the_others() {
    let stage = stage(file!(), "locked_row").await;
    stage.add("locked").await;
    stage.add("z-free").await;
    let mut other = stage.pool.begin().await.expect("the transaction begins");
    sqlx::query("SELECT id FROM outbox WHERE id = 'locked' FOR UPDATE")
        .execute(&mut *other)
        .await
        .expect("the row is locked");

    let relay = stage.start(ONE_QUEUE);
    wait_for(&stage.bus, COPIED, &["z-free"]).await;
    other.rollback().await.expect("the row is free");
    wait_for(&stage.bus, COPIED, &["z-free", "locked"]).await;
    relay.stop().await;
}

#[tokio::test]
async fn an_outage_is_one_line_and_its_end_another() {
    let stage = stage(file!(), "one_line").await;
    break_bus(&stage).await;
    stage.add("first").await;

    let relay = stage.start(ONE_QUEUE);
    let tried = "SELECT id FROM outbox WHERE attempts >= 3";
    wait_for(&stage.pool, tried, &["first"]).await;
    assert!(!Workers::stopped().contains(&format!("relay.{}", stage.module)));
    mend_bus(&stage).await;
    stage.wait_for_lines(2).await;
    stage.add("second").await;
    wait_for(&stage.pool, PUBLISHED, &["first", "second"]).await;
    // The next outage is told again.
    break_bus(&stage).await;
    stage.add("third").await;
    wait_for(&stage.pool, tried, &["first", "third"]).await;
    relay.stop().await;

    let lines = stage.log();
    assert_eq!(lines.len(), 3, "{lines:#?}");
    for (line, text) in lines
        .iter()
        .zip(["mysql 1146", "the relay works again", "mysql 1146"])
    {
        assert!(line.contains(text), "{line}");
    }
}

#[tokio::test]
async fn the_clean_up_deletes_1000_rows_at_a_time_until_none_is_left() {
    let stage = stage(file!(), "1000_rows").await;
    // NOW(6) in a trigger is the start of the statement: the rows of one DELETE have the same.
    run(
        &stage.pool,
        "SET SESSION cte_max_recursion_depth = 5000;
         INSERT INTO outbox (id, type, payload, occurred_at, published_at)
         WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 2100)
         SELECT i, 'venue.status', '{}', NOW(3), NOW(3) - INTERVAL 8 DAY FROM n;
         INSERT INTO inbox
         WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1001)
         SELECT i, NOW(3) - INTERVAL 31 DAY FROM n;
         INSERT INTO idempotency_keys (`key`, scope, request_hash, expires_at)
         WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1001)
         SELECT i, 's', '', NOW(3) - INTERVAL 1 DAY FROM n;
         CREATE TABLE deleted (name VARCHAR(20), at DATETIME(6));
         CREATE TRIGGER t1 AFTER DELETE ON outbox FOR EACH ROW INSERT INTO deleted VALUES ('outbox', NOW(6));
         CREATE TRIGGER t2 AFTER DELETE ON inbox FOR EACH ROW INSERT INTO deleted VALUES ('inbox', NOW(6));
         CREATE TRIGGER t3 AFTER DELETE ON idempotency_keys FOR EACH ROW INSERT INTO deleted VALUES ('keys', NOW(6));",
    )
    .await;

    let relay = stage.start(&[]);
    let left = "SELECT 'outbox' FROM outbox UNION SELECT 'inbox' FROM inbox
                UNION SELECT 'keys' FROM idempotency_keys";
    wait_for(&stage.pool, left, &[]).await;
    relay.stop().await;

    let too_large = "SELECT CONCAT_WS(' ', name, COUNT(*)) FROM deleted
                     GROUP BY name, at HAVING COUNT(*) > 1000";
    let too_large = texts(&stage.pool, too_large).await;
    assert!(too_large.is_empty(), "{too_large:?}");
}

#[tokio::test]
async fn the_clean_up_comes_again_after_an_hour() {
    let stage = stage(file!(), "after_an_hour").await;
    let old = "INSERT INTO inbox VALUES ('old', NOW(3) - INTERVAL 31 DAY)";
    let inbox = "SELECT message_id FROM inbox";
    run(&stage.pool, old).await;
    let relay = stage.start(ONE_QUEUE);
    wait_for(&stage.pool, inbox, &[]).await;
    // Two events, one after the other: the round of the first clean-up is over.
    stage.add("1").await;
    wait_for(&stage.pool, PUBLISHED, &["1"]).await;
    stage.add("2").await;
    wait_for(&stage.pool, PUBLISHED, &["1", "2"]).await;

    run(&stage.pool, old).await;
    stage.add("3").await;
    wait_for(&stage.pool, PUBLISHED, &["1", "2", "3"]).await;
    stage.add("4").await;
    wait_for(&stage.pool, PUBLISHED, &["1", "2", "3", "4"]).await;
    assert_eq!(texts(&stage.pool, inbox).await, ["old"], "not each round");

    pause();
    advance(Duration::from_secs(3600)).await;
    resume();
    wait_for(&stage.pool, inbox, &[]).await;
    relay.stop().await;
}

#[tokio::test]
async fn a_module_without_keys_is_no_error() {
    without_table(
        "without_keys",
        "DROP TABLE idempotency_keys;
         INSERT INTO inbox VALUES ('old', NOW(3) - INTERVAL 31 DAY)",
        "SELECT message_id FROM inbox",
    )
    .await;
}

#[tokio::test]
async fn a_module_without_an_inbox_is_no_error() {
    without_table(
        "without_an_inbox",
        "DROP TABLE inbox;
         INSERT INTO idempotency_keys (`key`, scope, request_hash, expires_at)
         VALUES ('expired', 's', '', NOW(3) - INTERVAL 1 MINUTE)",
        "SELECT `key` FROM idempotency_keys",
    )
    .await;
}

/// `old_rows` reads the table that is still there: its old row goes all the same.
async fn without_table(module: &str, drop: &str, old_rows: &'static str) {
    let stage = stage(file!(), module).await;
    run(&stage.pool, drop).await;
    run(
        &stage.pool,
        "INSERT INTO outbox (id, type, payload, occurred_at, published_at)
         VALUES ('old', 'venue.status', '{}', NOW(3), NOW(3) - INTERVAL 8 DAY)",
    )
    .await;
    stage.add("new").await;

    let relay = stage.start(ONE_QUEUE);
    wait_for(&stage.pool, "SELECT id FROM outbox", &["new"]).await;
    wait_for(&stage.pool, old_rows, &[]).await;
    stage.add("next").await;
    wait_for(&stage.pool, PUBLISHED, &["new", "next"]).await;
    relay.stop().await;

    assert!(stage.log().is_empty(), "{:#?}", stage.log());
}

#[tokio::test]
async fn an_error_in_the_clean_up_does_not_stop_the_batches() {
    let left = clean_up_fails_with("error_in_the_clean_up", 1644).await;
    assert!(left.is_empty(), "the other tables wait too: {left:?}");
}

/// Most often the database is lost then, and each further statement would wait for it.
#[tokio::test]
async fn a_lost_database_ends_the_clean_up() {
    let left = clean_up_fails_with("lost_in_the_clean_up", 1205).await;
    assert_eq!(left, ["inbox", "key"]);
}

/// The clean-up of the outbox fails with this code. Gives the old rows of the other tables that are
/// still there.
async fn clean_up_fails_with(module: &str, code: u16) -> Vec<String> {
    let stage = stage(file!(), module).await;
    let trigger = format!(
        "CREATE TRIGGER refuse BEFORE DELETE ON outbox FOR EACH ROW
         SIGNAL SQLSTATE 'HY000' SET MYSQL_ERRNO = {code}, MESSAGE_TEXT = 'no'"
    );
    run(&stage.pool, &trigger).await;
    run(
        &stage.pool,
        "INSERT INTO outbox (id, type, payload, occurred_at, published_at)
         VALUES ('old', 'venue.status', '{}', NOW(3) - INTERVAL 8 DAY, NOW(3) - INTERVAL 8 DAY);
         INSERT INTO inbox VALUES ('inbox', NOW(3) - INTERVAL 31 DAY);
         INSERT INTO idempotency_keys (`key`, scope, request_hash, expires_at)
         VALUES ('key', 's', '', NOW(3) - INTERVAL 1 MINUTE)",
    )
    .await;

    let relay = stage.start(ONE_QUEUE);
    for id in ["first", "second", "third"] {
        stage.add(id).await;
        let last = "SELECT id FROM outbox WHERE published_at IS NOT NULL
                    ORDER BY occurred_at DESC LIMIT 1";
        wait_for(&stage.pool, last, &[id]).await;
    }
    relay.stop().await;

    // One line, not one for each round.
    let lines = stage.log();
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(lines[0].contains(&format!("mysql {code}")), "{lines:#?}");
    let left = "SELECT message_id FROM inbox UNION ALL SELECT `key` FROM idempotency_keys";
    texts(&stage.pool, left).await
}

#[tokio::test]
async fn a_copied_event_wakes_its_queue_and_keeps_the_signal() {
    let stage = stage(file!(), "signal").await;
    // The list of the signals is one for the whole program.
    let [waiting, later, other] = ["signal.waiting", "signal.later", "signal.other"];
    let subscriptions: &[(&str, &[&str])] = &[
        ("venue.status", &[waiting, later]),
        ("venue.hours_changed", &[other]),
    ];
    let relay = stage.start(subscriptions);
    let limit = Duration::from_secs(5);

    let woken = async {
        let signal = signal(waiting);
        timeout(limit, signal.notified())
            .await
            .expect("the worker that waits wakes up");
        // The message is there when its worker wakes up.
        assert_eq!(texts(&stage.bus, COPIED).await, ["event", "event"]);
    };
    tokio::join!(woken, stage.add("event"));

    timeout(limit, signal(later).notified())
        .await
        .expect("the signal is kept for a worker that comes later");
    let nothing = timeout(Duration::ZERO, signal(other).notified()).await;
    assert!(nothing.is_err(), "the other queue got nothing");
    relay.stop().await;
}

fn status() -> VenueStatus {
    VenueStatus {
        venue_id: "bar-praza".to_string(),
        accepting_orders: false,
        paused_until: None,
        reason: Some("kitchen closed".to_string()),
    }
}
