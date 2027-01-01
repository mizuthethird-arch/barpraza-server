//! The data of the events that content publishes.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgendaPublished {
    pub event_id: String,
    pub starts_at: String,
    pub category: String,
}
