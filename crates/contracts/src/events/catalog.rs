//! The data of the events that catalog publishes.
//! A field that the contract requires but that may be null is written as null.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MenuAvailability {
    pub product_id: String,
    pub is_available: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProductUpdated {
    pub product_id: String,
    pub fields: Vec<String>,
}
