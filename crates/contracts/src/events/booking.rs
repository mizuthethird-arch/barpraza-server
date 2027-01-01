//! The data of the events that booking publishes.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReservationCreated {
    pub reservation_id: String,
    pub party_size: i64,
    pub starts_at: String,
}
