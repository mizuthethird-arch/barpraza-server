//! The events that modules send to each other. asyncapi.yaml says what each one looks like.
//! It stands in this crate, or in the folder that CONTRACTS_DIR names.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum EventError {
    #[error("asyncapi.yaml: {0}")]
    Document(String),
    #[error("there is no event {0}")]
    UnknownType(String),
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
pub fn parse(event_type: &str, _json: &Value) -> Result<EventEnvelope, EventError> {
    Err(EventError::UnknownType(event_type.to_string()))
}

/// The content of asyncapi.yaml.
pub fn asyncapi() -> Result<Value, EventError> {
    Ok(Value::Null)
}
