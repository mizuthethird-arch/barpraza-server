//! The data of the events that payments publishes.
//! A field that the contract requires but that may be null is written as null.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaymentSucceeded {
    pub payment_id: String,
    pub order_id: String,
    pub method: String,
    pub amount_cents: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaymentRefunded {
    pub refund_id: String,
    pub payment_id: String,
    pub order_id: String,
    pub method: String,
    pub amount_cents: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaymentFailed {
    pub payment_id: String,
    pub order_id: String,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShiftClosed {
    pub shift_id: String,
    pub expected_cash_cents: i64,
    pub counted_cash_cents: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaymentComped {
    pub comp_id: String,
    pub order_id: String,
    pub kind: String,
    pub amount_cents: i64,
    pub reason: String,
    /// True when nothing is left to pay after this comp, so the order counts as paid.
    pub settled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaymentMethodSaved {
    pub customer_id: Option<String>,
    pub provider_pm_id: String,
    pub brand: String,
    pub last4: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaymentMethodRemoved {
    pub customer_id: Option<String>,
    pub provider_pm_id: String,
}

/// gift_card.paid: the provider has confirmed the payment of a gift card.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GiftCardPaid {
    pub gift_card_id: String,
    pub payment_id: String,
    pub amount_cents: i64,
}
