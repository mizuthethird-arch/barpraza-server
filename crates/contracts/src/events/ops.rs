//! The data of the events that ops publishes.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BusinessDayClosed {
    pub venue_id: String,
    pub business_date: String,
}
