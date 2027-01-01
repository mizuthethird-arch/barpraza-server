//! The data of the events that venue publishes.
//! A field that the contract requires but that may be null is written as null.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VenueStatus {
    pub venue_id: String,
    pub accepting_orders: bool,
    pub paused_until: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VenueHoursChanged {
    pub venue_id: String,
    pub weekday: i64,
    pub applies_to: String,
}
