//! The dead messages: a person looks at them, tries them again or removes them.

use contracts::events::asyncapi;
use serde_json::{Value, json};
use sqlx::mysql::{MySqlQueryResult, MySqlRow};
use sqlx::{FromRow, Row};
use time::{OffsetDateTime, PrimitiveDateTime};

use super::relay::signal;
use crate::db::DbPool;
use crate::error::{AppError, ErrorCode};

/// The fields of an event that `forget_person` empties.
const PERSONAL_FIELDS: [&str; 5] = [
    "customer_name",
    "customer_phone",
    "customer_email",
    "email",
    "export_url",
];

/// A dead message without its payload, which can hold personal data.
#[derive(Debug, PartialEq)]
pub struct DeadMessage {
    pub queue: String,
    pub id: String,
    pub event_type: String,
    pub order_key: Option<String>,
    pub attempts: u32,
    /// The kind of the last error, for example `internal`.
    pub last_error: Option<String>,
    pub died_at: OffsetDateTime,
}

impl FromRow<'_, MySqlRow> for DeadMessage {
    fn from_row(row: &MySqlRow) -> Result<Self, sqlx::Error> {
        let died_at: PrimitiveDateTime = row.try_get("died_at")?;
        Ok(Self {
            queue: row.try_get("queue")?,
            id: row.try_get("message_id")?,
            event_type: row.try_get("type")?,
            order_key: row.try_get("order_key")?,
            attempts: row.try_get("attempts")?,
            last_error: row.try_get("last_error")?,
            died_at: died_at.assume_utc(),
        })
    }
}

/// How many dead messages there are in all queues.
pub async fn count(bus: &DbPool) -> Result<i64, AppError> {
    let number = sqlx::query_scalar("SELECT COUNT(*) FROM queue_messages WHERE state = 'dead'")
        .fetch_one(bus)
        .await?;
    Ok(number)
}

/// The dead messages of a queue, in the order of `seq`.
pub async fn list(bus: &DbPool, queue: &str) -> Result<Vec<DeadMessage>, AppError> {
    let messages = sqlx::query_as(
        "SELECT queue, message_id, type, order_key, attempts, last_error, died_at
         FROM queue_messages WHERE queue = ? AND state = 'dead' ORDER BY seq",
    )
    .bind(queue)
    .fetch_all(bus)
    .await?;
    Ok(messages)
}

/// Gives a dead message to its subscriber again, with all its tries. `NotFound` when the queue has
/// no dead message with this id.
pub async fn retry(bus: &DbPool, queue: &str, id: &str) -> Result<(), AppError> {
    let result = sqlx::query(
        "UPDATE queue_messages
         SET state = 'waiting', attempts = 0, next_attempt_at = NOW(3), died_at = NULL
         WHERE queue = ? AND message_id = ? AND state = 'dead'",
    )
    .bind(queue)
    .bind(id)
    .execute(bus)
    .await?;
    check_found(&result)?;
    signal(queue).notify_one();
    Ok(())
}

/// Deletes a dead message. `NotFound` when the queue has no dead message with this id.
pub async fn remove(bus: &DbPool, queue: &str, id: &str) -> Result<(), AppError> {
    let result = sqlx::query(
        "DELETE FROM queue_messages WHERE queue = ? AND message_id = ? AND state = 'dead'",
    )
    .bind(queue)
    .bind(id)
    .execute(bus)
    .await?;
    check_found(&result)
}

fn check_found(result: &MySqlQueryResult) -> Result<(), AppError> {
    if result.rows_affected() == 0 {
        return Err(AppError::new(ErrorCode::NotFound, "Dead message not found"));
    }
    Ok(())
}

/// Empties the name, the phone, the email and the link to the export in the waiting and the dead
/// events of a person. It compares ids and never text. A guest has only orders and no id.
/// Returns the number of changed events.
///
/// It waits for a row that a worker locks, but not for a subscriber that has the event in work: that
/// one still holds the old values, and only its next try gets the empty ones. The last step of a
/// worker never writes the payload, so the values do not come back.
pub async fn forget_person(
    bus: &DbPool,
    customer_id: Option<&str>,
    order_ids: &[String],
) -> Result<u64, AppError> {
    let contracts = asyncapi().map_err(|error| AppError::internal(error.into()))?;
    let customer_ids = json!(customer_id.as_slice());
    let mut transaction = bus.begin().await?;
    // Without ORDER BY: MySQL cannot sort a large payload (error 1038).
    let events: Vec<(String, String, String, Value)> = sqlx::query_as(
        "SELECT queue, message_id, type, payload FROM queue_messages
         WHERE payload->'$.data.customer_id' MEMBER OF(CAST(? AS JSON))
            OR payload->'$.data.user_id' MEMBER OF(CAST(? AS JSON))
            OR payload->'$.data.order_id' MEMBER OF(CAST(? AS JSON))
         FOR UPDATE",
    )
    .bind(&customer_ids)
    .bind(&customer_ids)
    .bind(json!(order_ids))
    .fetch_all(&mut *transaction)
    .await?;

    let mut changed = 0;
    for (queue, id, event_type, mut payload) in events {
        if !empty_personal_fields(&contracts, &event_type, &mut payload) {
            continue;
        }
        sqlx::query("UPDATE queue_messages SET payload = ? WHERE queue = ? AND message_id = ?")
            .bind(&payload)
            .bind(&queue)
            .bind(&id)
            .execute(&mut *transaction)
            .await?;
        changed += 1;
    }
    transaction.commit().await?;
    Ok(changed)
}

/// Empties the fields so that the event still fits its contract. False when there was nothing to
/// empty.
fn empty_personal_fields(contracts: &Value, event_type: &str, payload: &mut Value) -> bool {
    let contract = &contracts["components"]["messages"][event_type]["payload"]["properties"]["data"]
        ["properties"];
    let Some(data) = payload.get_mut("data") else {
        return false;
    };
    let mut has_changed = false;
    for name in PERSONAL_FIELDS {
        let Some(field) = data.get_mut(name) else {
            continue;
        };
        // A type without a contract gets the empty text.
        let types = contract[name]["type"].as_array();
        let allows_null = types.is_some_and(|types| types.contains(&json!("null")));
        let empty = if allows_null { Value::Null } else { json!("") };
        if *field != empty {
            *field = empty;
            has_changed = true;
        }
    }
    has_changed
}
