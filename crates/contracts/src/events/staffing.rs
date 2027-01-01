//! The data of the events that staffing publishes.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimeclockPunched {
    pub staff_id: String,
    pub kind: String,
    pub at: String,
}
