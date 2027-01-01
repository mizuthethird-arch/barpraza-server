//! The data of the events that fiscal publishes.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FiscalRecordCreated {
    pub invoice_id: String,
    pub series: String,
    pub hash: String,
}
