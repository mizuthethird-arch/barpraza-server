//! The data of the events that customers publishes, and of the answer to its erasure request.
//! A field that the contract requires but that may be null is written as null.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomerExportReady {
    pub customer_id: String,
    pub email: String,
    pub export_url: String,
    pub expires_at: String,
    pub locale: String,
}

/// erasure.done: every module that keeps data of a customer publishes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ErasureDone {
    pub request_id: String,
    pub service: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomerErasureRequested {
    pub customer_id: Option<String>,
    pub request_id: String,
    pub due_at: String,
    pub order_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomerCreated {
    pub customer_id: Option<String>,
    pub venue_id: String,
    pub has_account: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConsentChanged {
    pub customer_id: Option<String>,
    pub kind: String,
    pub granted: bool,
}
