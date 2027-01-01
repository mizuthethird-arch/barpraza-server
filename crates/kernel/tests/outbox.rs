//! Events and audit entries in the outbox. The first eleven cases are those of
//! `outbox.integration.test.ts`, `audit.test.ts` and `audit.integration.test.ts`.

mod common;

use std::path::Path;

use common::{database, run, texts};
use contracts::events::ordering::ReleaseStock;
use contracts::events::venue::VenueStatus;
use kernel::audit::{Audit, AuditEntry, create_audit};
use kernel::db::{DbPool, create_pool, with_transaction};
use kernel::error::{AppError, ErrorCode};
use kernel::messaging::outbox::{Outbox, create_outbox};
use kernel::migrate::run_migrations;
use serde::{Serialize, Serializer, ser};
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations");
const SECRET: &str = "anna@example.com";

#[tokio::test]
async fn createoutbox_enqueue_writes_the_envelope_as_an_unpublished_row_and_returns_its_id() {
    let pool = migrated("writes_the_envelope").await;

    let id = enqueue(&pool, &venue(), "venue.status", &status())
        .await
        .expect("the event is saved");

    let rows: Vec<(String, String, bool, u32, Value)> =
        sqlx::query_as("SELECT id, type, published_at IS NULL, attempts, payload FROM outbox")
            .fetch_all(&pool)
            .await
            .expect("the rows are read");
    let [(row_id, event_type, unpublished, attempts, mut payload)] =
        rows.try_into().expect("there is one row");
    assert_eq!(row_id, id);
    assert_eq!(event_type, "venue.status");
    assert!(unpublished);
    assert_eq!(attempts, 0);

    let occurred_at = payload["occurred_at"].take();
    assert!(occurred_at.is_string(), "{occurred_at}");
    assert_eq!(
        payload,
        json!({
            "id": id,
            "type": "venue.status",
            "occurred_at": null,
            "producer": "venue",
            "venue_id": "bar-praza",
            "data": {
                "venue_id": "bar-praza",
                "accepting_orders": true,
                "paused_until": null,
                "reason": "Festa 🍋 \"São João\" \\ 'ñ'",
            },
        })
    );
}

#[tokio::test]
async fn createoutbox_enqueue_writes_nothing_when_the_transaction_rolls_back() {
    let pool = migrated("transaction_rolls_back").await;

    let error = with_transaction(&pool, |tx| {
        Box::pin(async move {
            venue().enqueue(tx, "venue.status", &status()).await?;
            Err::<(), _>(AppError::new(ErrorCode::NotFound, "boom"))
        })
    })
    .await
    .expect_err("the work fails");

    assert_eq!(error.message, "boom");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM outbox").await, 0);
}

#[tokio::test]
async fn createoutbox_enqueue_rejects_data_that_does_not_match_the_contract_and_writes_nothing() {
    let pool = migrated("rejects_data").await;
    let bad = json!({ "venue_id": "bar-praza", "accepting_orders": "yes" });

    let error = enqueue(&pool, &venue(), "venue.status", &bad)
        .await
        .expect_err("the data is wrong");

    assert_refused(&error, "venue.status is refused: it breaks the rule");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM outbox").await, 0);
}

#[tokio::test]
async fn createoutbox_enqueue_rejects_an_event_that_another_service_produces() {
    let pool = migrated("another_service").await;
    let wrong = create_outbox("ordering", "bar-praza");

    let error = enqueue(&pool, &wrong, "venue.status", &status())
        .await
        .expect_err("ordering does not produce this event");

    assert_refused(&error, "/properties/producer/const");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM outbox").await, 0);
}

#[tokio::test]
async fn createaudit_writes_an_audit_entry_message_to_the_outbox_on_the_caller_transaction() {
    let pool = migrated("writes_an_audit_entry").await;
    let entry = AuditEntry {
        actor_kind: text("staff"),
        actor_id: text("staff-1"),
        action: "venue.pause".to_string(),
        entity: text("venue"),
        entity_id: text("bar-praza"),
        data: [("duration".to_string(), "15m".to_string())].into(),
        request_id: text("req-1"),
        ip_hash: None,
    };

    let id = write(&pool, entry).await.expect("the entry is saved");

    let payload = only_payload(&pool).await;
    assert_eq!(payload["id"], id);
    assert_eq!(payload["type"], "audit.entry");
    assert_eq!(payload["producer"], "venue");
    assert_eq!(
        payload["data"],
        json!({
            "actor_kind": "staff",
            "actor_id": "staff-1",
            "action": "venue.pause",
            "entity": "venue",
            "entity_id": "bar-praza",
            "data": { "duration": "15m" },
            "ip_hash": null,
            "request_id": "req-1",
        })
    );
}

#[tokio::test]
async fn createaudit_fills_actor_entity_data_ip_hash_and_request_id_with_null_or_when_the_event_has_none()
 {
    let pool = migrated("fills_with_null").await;

    write(&pool, action("login.rate_limited"))
        .await
        .expect("the entry is saved");

    assert_eq!(
        only_payload(&pool).await["data"],
        json!({
            "actor_kind": null,
            "actor_id": null,
            "action": "login.rate_limited",
            "entity": null,
            "entity_id": null,
            "data": {},
            "ip_hash": null,
            "request_id": null,
        })
    );
}

#[tokio::test]
async fn createaudit_replaces_secrets_in_data_before_they_reach_the_outbox() {
    let pool = migrated("replaces_secrets").await;
    let data = [
        ("password", "hunter2"),
        ("pin", "1234"),
        ("reason", "forgot"),
    ];
    let entry = AuditEntry {
        data: data
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .into(),
        ip_hash: text("0a1b2c"),
        ..action("password.reset")
    };

    write(&pool, entry).await.expect("the entry is saved");

    let saved = only_payload(&pool).await["data"].take();
    assert_eq!(saved["ip_hash"], "0a1b2c");
    assert_eq!(
        saved["data"],
        json!({ "password": "[REDACTED]", "pin": "[REDACTED]", "reason": "forgot" })
    );
}

#[tokio::test]
async fn createaudit_rejects_an_entry_without_an_action_and_writes_nothing() {
    let pool = migrated("without_an_action").await;

    let error = write(&pool, action(""))
        .await
        .expect_err("the action is missing");

    assert_refused(&error, "An audit entry needs an action");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM outbox").await, 0);
}

#[tokio::test]
async fn audit_with_a_real_database_saves_the_audit_entry_with_the_business_change_in_one_transaction()
 {
    let pool = migrated("saves_the_audit_entry").await;

    change_with_audit(&pool, action("venue.resume"))
        .await
        .expect("both are saved");

    assert_eq!(count(&pool, "SELECT COUNT(*) FROM changes").await, 1);
    let unpublished = "SELECT type FROM outbox WHERE published_at IS NULL";
    assert_eq!(texts(&pool, unpublished).await, ["audit.entry"]);
}

#[tokio::test]
async fn audit_with_a_real_database_rolls_back_the_business_change_when_the_audit_entry_cannot_be_written()
 {
    let pool = migrated("audit_entry_cannot_be_written").await;

    let error = change_with_audit(&pool, action(""))
        .await
        .expect_err("the action is missing");

    assert_refused(&error, "An audit entry needs an action");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM changes").await, 0);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM outbox").await, 0);
}

#[tokio::test]
async fn audit_with_a_real_database_rolls_back_the_business_change_when_the_outbox_insert_itself_fails()
 {
    let pool = migrated("outbox_insert_fails").await;
    run(&pool, "DROP TABLE outbox").await;

    let error = change_with_audit(&pool, action("venue.pause"))
        .await
        .expect_err("the table is gone");

    assert_eq!(error.mysql_code(), Some(1146), "{error:?}");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM changes").await, 0);
}

#[tokio::test]
async fn the_envelope_and_the_column_hold_the_same_millisecond() {
    let pool = migrated("same_millisecond").await;
    let before = OffsetDateTime::now_utc();
    let outbox = create_outbox("venue", "bar-dois");
    for _ in 0..20 {
        enqueue(&pool, &outbox, "venue.status", &status())
            .await
            .expect("the event is saved");
    }
    let after = OffsetDateTime::now_utc();
    let venues = "SELECT DISTINCT payload->>'$.venue_id' FROM outbox";
    assert_eq!(texts(&pool, venues).await, ["bar-dois"]);

    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT payload->>'$.occurred_at', CAST(UNIX_TIMESTAMP(occurred_at) * 1000 AS SIGNED)
         FROM outbox",
    )
    .fetch_all(&pool)
    .await
    .expect("the rows are read");

    assert_eq!(rows.len(), 20);
    for (envelope, column) in rows {
        assert!(envelope.ends_with('Z'), "{envelope}");
        let time = OffsetDateTime::parse(&envelope, &Rfc3339).expect("the time is RFC 3339");
        assert_eq!(time.unix_timestamp_nanos(), i128::from(column) * 1_000_000);
        // The time is cut, so it can be up to one millisecond before `before`.
        assert!(time > before - time::Duration::MILLISECOND, "{envelope}");
        assert!(time <= after, "{envelope}");
    }
}

#[tokio::test]
async fn ids_of_the_same_millisecond_keep_their_order() {
    let pool = migrated("ids_keep_their_order").await;

    let ids = with_transaction(&pool, |tx| {
        Box::pin(async move {
            let mut ids = Vec::new();
            for _ in 0..100 {
                ids.push(venue().enqueue(tx, "venue.status", &status()).await?);
            }
            Ok(ids)
        })
    })
    .await
    .expect("the events are saved");

    let other_version = ids.iter().find(|id| id.as_bytes()[14] != b'7');
    assert_eq!(other_version, None, "not a UUID of version 7");
    assert!(ids.is_sorted());
    let saved = texts(&pool, "SELECT id FROM outbox ORDER BY occurred_at, id").await;
    assert_eq!(saved, ids);
}

#[tokio::test]
async fn a_refused_event_names_its_rule_and_no_value() {
    let pool = migrated("names_its_rule").await;
    let outbox = venue();
    let wrong_type = json!({ "venue_id": "bar-praza", "accepting_orders": SECRET });
    let extra_field = json!({ SECRET: 1 });

    let refused = enqueue(&pool, &outbox, "venue.status", &wrong_type).await;
    let error = refused.expect_err("the type is wrong");
    assert_refused(&error, "venue.status is refused");

    let refused = enqueue(&pool, &outbox, "venue.status", &extra_field).await;
    let error = refused.expect_err("the field is unknown");
    assert_refused(&error, "venue.status is refused");

    let refused = enqueue(&pool, &outbox, "venue.unknown", &status()).await;
    let error = refused.expect_err("the event is unknown");
    assert_refused(&error, "there is no event venue.unknown");

    let refused = enqueue(&pool, &outbox, "venue.status", &Unwritable).await;
    let error = refused.expect_err("the data cannot be written as JSON");
    assert_refused(&error, "");

    assert_eq!(count(&pool, "SELECT COUNT(*) FROM outbox").await, 0);
}

/// The column of the bus has 64 characters. An event that does not fit there would hold up all
/// later events of its module.
#[tokio::test]
async fn an_order_id_of_more_than_64_characters_is_refused() {
    let pool = migrated("order_id").await;
    let outbox = create_outbox("ordering", "bar-praza");
    let fits = ReleaseStock {
        order_id: "ó".repeat(64),
    };
    let too_long = ReleaseStock {
        order_id: format!("{SECRET}{}", "ó".repeat(65 - SECRET.len())),
    };

    let error = enqueue(&pool, &outbox, "inventory.release_stock", &too_long)
        .await
        .expect_err("the id is too long");
    assert_refused(&error, "order_id");
    assert_refused(&error, "64");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM outbox").await, 0);

    enqueue(&pool, &outbox, "inventory.release_stock", &fits)
        .await
        .expect("64 characters fit");
    assert_eq!(only_payload(&pool).await["data"]["order_id"], fits.order_id);
}

/// The relay holds a whole batch in memory.
#[tokio::test]
async fn an_event_of_more_than_1048576_bytes_is_refused() {
    let pool = migrated("bytes").await;
    let mut event = status();
    event.reason = text("");
    // Every id and every time has the same length.
    let envelope = json!({
        "id": "00000000-0000-0000-0000-000000000000",
        "type": "venue.status",
        "occurred_at": "2027-01-01T12:00:00.000Z",
        "producer": "venue",
        "venue_id": "bar-praza",
        "data": event,
    });
    let room = 1_048_576 - envelope.to_string().len();
    // Two bytes for each letter: the limit counts bytes.
    let filled = |bytes: usize| {
        let rest = bytes - SECRET.len();
        format!("{SECRET}{}{}", "x".repeat(rest % 2), "ó".repeat(rest / 2))
    };

    event.reason = Some(filled(room + 1));
    let error = enqueue(&pool, &venue(), "venue.status", &event)
        .await
        .expect_err("the event is too large");
    assert_refused(&error, "1048576");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM outbox").await, 0);

    event.reason = Some(filled(room));
    enqueue(&pool, &venue(), "venue.status", &event)
        .await
        .expect("1,048,576 bytes fit");
    let saved = only_payload(&pool).await["data"]["reason"].take();
    assert!(saved == filled(room), "the text has changed");
}

#[test]
fn a_printed_audit_entry_shows_no_personal_data() {
    let entry = AuditEntry {
        actor_kind: text("hidden-kind"),
        actor_id: text("hidden-actor"),
        entity: text("venue"),
        entity_id: text("hidden-entity"),
        data: [("note".to_string(), "hidden-note".to_string())].into(),
        ip_hash: text("hidden-hash"),
        request_id: text("hidden-request"),
        ..action("venue.pause")
    };
    for printed in [format!("{entry:?}"), format!("{entry:#?}")] {
        assert!(!printed.contains("hidden"), "{printed}");
        assert!(printed.contains("venue.pause"), "{printed}");
    }
}

/// serde quotes a value in its error.
struct Unwritable;

impl Serialize for Unwritable {
    fn serialize<S: Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
        Err(ser::Error::custom(SECRET))
    }
}

/// An internal error with this text in its cause and without the secret.
#[track_caller]
fn assert_refused(error: &AppError, text: &str) {
    let cause = error.cause().expect("the log gets a cause").to_string();
    assert_eq!(error.code, ErrorCode::Internal);
    assert!(cause.contains(text), "{cause}");
    assert!(!format!("{error:?} {cause}").contains(SECRET), "{error:?}");
}

fn venue() -> Outbox {
    create_outbox("venue", "bar-praza")
}

fn status() -> VenueStatus {
    VenueStatus {
        venue_id: "bar-praza".to_string(),
        accepting_orders: true,
        paused_until: None,
        reason: text("Festa 🍋 \"São João\" \\ 'ñ'"),
    }
}

fn action(action: &str) -> AuditEntry {
    AuditEntry {
        action: action.to_string(),
        ..AuditEntry::default()
    }
}

fn audit() -> Audit {
    create_audit(venue())
}

fn text(text: &str) -> Option<String> {
    Some(text.to_string())
}

/// A pool on a new database with the tables of every module and a table `changes`.
async fn migrated(test: &str) -> DbPool {
    let pool = create_pool(&database(file!(), test).await.config(2));
    run_migrations(&pool, Path::new(FOLDER))
        .await
        .expect("the migrations run");
    run(&pool, "CREATE TABLE changes (id INT PRIMARY KEY)").await;
    pool
}

async fn enqueue(
    pool: &DbPool,
    outbox: &Outbox,
    event_type: &str,
    data: &(impl Serialize + Sync),
) -> Result<String, AppError> {
    with_transaction(pool, |tx| {
        Box::pin(async move { outbox.enqueue(tx, event_type, data).await })
    })
    .await
}

async fn write(pool: &DbPool, entry: AuditEntry) -> Result<String, AppError> {
    with_transaction(pool, |tx| {
        Box::pin(async move { audit().write(tx, entry).await })
    })
    .await
}

async fn change_with_audit(pool: &DbPool, entry: AuditEntry) -> Result<(), AppError> {
    with_transaction(pool, |tx| {
        Box::pin(async move {
            sqlx::query("INSERT INTO changes VALUES (1)")
                .execute(&mut **tx)
                .await?;
            audit().write(tx, entry).await?;
            Ok(())
        })
    })
    .await
}

async fn only_payload(pool: &DbPool) -> Value {
    sqlx::query_scalar("SELECT payload FROM outbox")
        .fetch_one(pool)
        .await
        .expect("there is a row")
}

async fn count(pool: &DbPool, query: &'static str) -> i64 {
    sqlx::query_scalar(query)
        .fetch_one(pool)
        .await
        .expect("the rows are counted")
}
