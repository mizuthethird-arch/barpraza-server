//! The data of the events that hardware publishes.
//! A field that the contract does not require is left out when it is empty.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrintFailed {
    pub job_id: String,
    pub printer_id: String,
    pub error: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub printer_name: Option<String>,
    /// Jobs that wait at this printer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_jobs: Option<i64>,
}
