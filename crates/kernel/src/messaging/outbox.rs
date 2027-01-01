//! Writes an event into the outbox of a module, with the change that it tells about.

use contracts::events;
use opentelemetry::Context;
use opentelemetry::trace::TraceContextExt;
use serde::Serialize;
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::macros::format_description;
use uuid::Uuid;

use crate::db::Tx;
use crate::error::AppError;

/// The length of the column `order_key` on the bus, in characters.
const LONGEST_ORDER_ID: usize = 64;

/// The relay holds up to 100 events in memory at once.
const LARGEST_EVENT: usize = 1024 * 1024;

/// Writes the events of one module.
#[derive(Clone)]
pub struct Outbox {
    producer: String,
    venue_id: String,
}

/// `producer` is the name of the module that the events come from, for example `venue`.
pub fn create_outbox(producer: &str, venue_id: &str) -> Outbox {
    Outbox {
        producer: producer.to_string(),
        venue_id: venue_id.to_string(),
    }
}

impl Outbox {
    /// Checks the event against its contract and saves it in the transaction of the caller.
    /// Returns the id of the event. After an error the caller rolls its transaction back.
    ///
    /// Two transactions at the same time keep the order of their events only when both lock the
    /// same row before `enqueue`: lock the row of the order first, then change it, then call
    /// `enqueue`. Without that lock the later event can be saved first, and the relay copies what it
    /// finds. Also with it an old session that still holds a row of the outbox lets newer events
    /// pass, so a subscriber must bear an older event after a newer one.
    pub async fn enqueue(
        &self,
        tx: &mut Tx<'_>,
        event_type: &str,
        data: &(impl Serialize + Sync),
    ) -> Result<String, AppError> {
        // The text of serde can quote a value, so it is left out.
        let data = serde_json::to_value(data)
            .map_err(|_| AppError::internal("the data of an event cannot become JSON".into()))?;
        check_order_id(&data)?;

        let id = Uuid::now_v7().to_string();
        let occurred_at = now_in_milliseconds();
        let mut payload = json!({
            "id": id,
            "type": event_type,
            "occurred_at": text_of(occurred_at)?,
            "producer": self.producer,
            "venue_id": self.venue_id,
            "data": data,
        });
        check_size(&payload)?;
        events::parse(event_type, &payload).map_err(|error| AppError::internal(error.into()))?;
        // Only now: the envelope of the contract has no such field.
        if let Some(traceparent) = current_traceparent() {
            payload["traceparent"] = Value::from(traceparent);
        }

        sqlx::query("INSERT INTO outbox (id, type, payload, occurred_at) VALUES (?, ?, ?, ?)")
            .bind(&id)
            .bind(event_type)
            .bind(payload)
            .bind(occurred_at)
            .execute(&mut **tx)
            .await?;
        Ok(id)
    }
}

/// The bus would refuse a longer id, and the relay does not step over a refused event: this one would
/// hold up its whole batch and all later events of its module.
fn check_order_id(data: &Value) -> Result<(), AppError> {
    let order_id = data["order_id"].as_str().unwrap_or_default();
    if order_id.chars().count() > LONGEST_ORDER_ID {
        let cause = format!("order_id has more than {LONGEST_ORDER_ID} characters");
        return Err(AppError::internal(cause.into()));
    }
    Ok(())
}

/// Counts the bytes of the envelope as JSON without spaces.
fn check_size(envelope: &Value) -> Result<(), AppError> {
    if envelope.to_string().len() > LARGEST_EVENT {
        let cause = format!("an event has more than {LARGEST_EVENT} bytes");
        return Err(AppError::internal(cause.into()));
    }
    Ok(())
}

/// Cut and not rounded: MySQL would round the column, and the envelope could differ.
fn now_in_milliseconds() -> OffsetDateTime {
    let now = OffsetDateTime::now_utc();
    now - time::Duration::nanoseconds(i64::from(now.nanosecond() % 1_000_000))
}

/// For example `2026-12-31T23:59:59.000Z`.
fn text_of(time: OffsetDateTime) -> Result<String, AppError> {
    let format =
        format_description!("[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z");
    time.format(format)
        .map_err(|error| AppError::internal(error.into()))
}

/// The span of the running request in the form of W3C. None when no span is active.
fn current_traceparent() -> Option<String> {
    let context = Context::current();
    let span = context.span();
    let span = span.span_context();
    span.is_valid().then(|| {
        format!(
            "00-{}-{}-{:02x}",
            span.trace_id(),
            span.span_id(),
            span.trace_flags().to_u8()
        )
    })
}
