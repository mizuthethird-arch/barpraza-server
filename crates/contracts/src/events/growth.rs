//! The data of the events that growth publishes.
//! A field that the contract requires but that may be null is written as null.

use serde::{Deserialize, Serialize};

/// A rating that a customer gave after pickup. Their comment does not travel in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeedbackReceived {
    pub feedback_id: String,
    pub order_id: String,
    pub number: i64,
    pub rating: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoyaltyStampAdded {
    pub customer_id: Option<String>,
    pub card_id: String,
    pub stamps: i64,
    pub rewards_available: i64,
}
