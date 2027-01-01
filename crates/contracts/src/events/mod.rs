//! The events that modules send to each other. asyncapi.yaml says what each one looks like.
//! It stands in this crate, or in the folder that CONTRACTS_DIR names.
//!
//! There is one file for the data structs of each producer. audit.entry has no single producer.

pub mod audit;
pub mod booking;
pub mod catalog;
pub mod content;
pub mod customers;
pub mod fiscal;
pub mod growth;
pub mod hardware;
pub mod identity;
pub mod intel;
pub mod inventory;
pub mod notify;
pub mod ops;
pub mod ordering;
pub mod payments;
pub mod procurement;
pub mod staffing;
pub mod venue;

use std::sync::OnceLock;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::openapi::{self, Document};

#[derive(Debug, Error)]
pub enum EventError {
    #[error("asyncapi.yaml: {0}")]
    Document(String),
    #[error("there is no event {0}")]
    UnknownType(String),
    /// asyncapi.yaml has the event, `check_struct` has no line for it yet: a new event in the document.
    #[error("the event {0} has no data struct yet")]
    NoStruct(String),
    #[error("{event_type} is refused: {reason}")]
    Refused { event_type: String, reason: String },
}

/// Every event has this form. `data` fits the contract of its type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventEnvelope {
    pub id: String,
    #[serde(rename = "type")]
    pub event_type: String,
    pub occurred_at: String,
    pub producer: String,
    pub venue_id: String,
    pub data: Value,
}

/// Checks an event against the contract of its type.
/// The schema of asyncapi.yaml covers the envelope, the producer and the data.
pub fn parse(event_type: &str, json: &Value) -> Result<EventEnvelope, EventError> {
    check_schema(event_type, json)?;
    let event = EventEnvelope::deserialize(json)
        .map_err(|_| refused(event_type, "it does not fit the envelope"))?;
    check_struct(event_type, &event.data)?;
    Ok(event)
}

/// The content of asyncapi.yaml.
pub fn asyncapi() -> Result<Value, EventError> {
    Ok(document()?.raw.clone())
}

/// asyncapi.yaml is read once, at the first use.
fn document() -> Result<&'static Document, EventError> {
    static DOCUMENT: OnceLock<Result<Document, String>> = OnceLock::new();
    DOCUMENT
        .get_or_init(|| {
            let file = openapi::contracts_dir().join("asyncapi.yaml");
            Document::read(&file).map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(|reason| EventError::Document(reason.clone()))
}

fn check_schema(event_type: &str, json: &Value) -> Result<(), EventError> {
    let schema = &document()?.resolved["components"]["messages"][event_type]["payload"];
    if schema.is_null() {
        return Err(EventError::UnknownType(event_type.to_string()));
    }
    let validator = jsonschema::options()
        .should_validate_formats(true)
        .build(schema)
        .map_err(|error| EventError::Document(error.to_string()))?;
    // An error can reach a log. Values and field names of the body can be personal data,
    // so the reason names only the rule of the contract, such as .../properties/id/format.
    validator.validate(json).map_err(|error| {
        let reason = format!("it breaks the rule {} of the contract", error.schema_path());
        refused(event_type, &reason)
    })
}

/// A type without a struct is refused, so no module can send data that it cannot read.
fn check_struct(event_type: &str, data: &Value) -> Result<(), EventError> {
    let result = match event_type {
        "agenda.published" => fits::<content::AgendaPublished>(data),
        "alert.raised" => fits::<notify::AlertRaised>(data),
        "audit.entry" => fits::<audit::AuditEntry>(data),
        "business_day.closed" => fits::<ops::BusinessDayClosed>(data),
        "consent.changed" => fits::<customers::ConsentChanged>(data),
        "cost.snapshot_updated" => fits::<procurement::CostSnapshotUpdated>(data),
        "customer.created" => fits::<customers::CustomerCreated>(data),
        "customer.erasure_requested" => fits::<customers::CustomerErasureRequested>(data),
        "customer.export_ready" => fits::<customers::CustomerExportReady>(data),
        "customer.registered" => fits::<identity::CustomerRegistered>(data),
        "device.revoked" => fits::<identity::DeviceRevoked>(data),
        "erasure.done" => fits::<customers::ErasureDone>(data),
        "feedback.received" => fits::<growth::FeedbackReceived>(data),
        "fiscal.record_created" => fits::<fiscal::FiscalRecordCreated>(data),
        "forecast.updated" => fits::<intel::ForecastUpdated>(data),
        "gift_card.paid" => fits::<payments::GiftCardPaid>(data),
        "goods.received" => fits::<procurement::GoodsReceived>(data),
        "inventory.release_stock" => fits::<ordering::ReleaseStock>(data),
        "inventory.reserve_stock" => fits::<ordering::ReserveStock>(data),
        "loyalty.stamp_added" => fits::<growth::LoyaltyStampAdded>(data),
        "menu.availability" => fits::<catalog::MenuAvailability>(data),
        "notification.failed" => fits::<notify::NotificationFailed>(data),
        "order.cancelled" => fits::<ordering::OrderCancelled>(data),
        "order.collected" => fits::<ordering::OrderCollected>(data),
        "order.created" => fits::<ordering::OrderCreated>(data),
        "order.items_sent" => fits::<ordering::OrderItemsSent>(data),
        "order.status_changed" => fits::<ordering::OrderStatusChanged>(data),
        "payment.comped" => fits::<payments::PaymentComped>(data),
        "payment.failed" => fits::<payments::PaymentFailed>(data),
        "payment.refund_requested" => fits::<ordering::PaymentRefundRequested>(data),
        "payment.refunded" => fits::<payments::PaymentRefunded>(data),
        "payment.requested" => fits::<ordering::PaymentRequested>(data),
        "payment.succeeded" => fits::<payments::PaymentSucceeded>(data),
        "payment_method.removed" => fits::<payments::PaymentMethodRemoved>(data),
        "payment_method.saved" => fits::<payments::PaymentMethodSaved>(data),
        "permissions.changed" => fits::<identity::PermissionsChanged>(data),
        "print.failed" => fits::<hardware::PrintFailed>(data),
        "product.updated" => fits::<catalog::ProductUpdated>(data),
        "recipe.updated" => fits::<inventory::RecipeUpdated>(data),
        "reservation.created" => fits::<booking::ReservationCreated>(data),
        "shift.closed" => fits::<payments::ShiftClosed>(data),
        "staff.invited" => fits::<identity::StaffInvited>(data),
        "staff.signed_in" => fits::<identity::StaffSignedIn>(data),
        "stock.depleted" => fits::<inventory::StockDepleted>(data),
        "stock.low" => fits::<inventory::StockLow>(data),
        "stock.reserved" => fits::<inventory::StockReserved>(data),
        "stock.restored" => fits::<inventory::StockRestored>(data),
        "table.called" => fits::<ordering::TableCalled>(data),
        "ticket.settled" => fits::<ordering::TicketSettled>(data),
        "timeclock.punched" => fits::<staffing::TimeclockPunched>(data),
        "venue.hours_changed" => fits::<venue::VenueHoursChanged>(data),
        "venue.status" => fits::<venue::VenueStatus>(data),
        "whatsapp.message_received" => fits::<notify::WhatsappMessageReceived>(data),
        _ => return Err(EventError::NoStruct(event_type.to_string())),
    };
    // The text of serde can quote the body, so it is left out.
    result.map_err(|_| refused(event_type, "the data does not fit its struct"))
}

fn fits<T: DeserializeOwned>(data: &Value) -> Result<(), serde_json::Error> {
    T::deserialize(data).map(|_| ())
}

fn refused(event_type: &str, reason: &str) -> EventError {
    EventError::Refused {
        event_type: event_type.to_string(),
        reason: reason.to_string(),
    }
}
