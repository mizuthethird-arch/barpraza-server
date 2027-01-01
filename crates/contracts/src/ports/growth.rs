//! The calls to growth.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{FreeRow, PortFuture};

pub trait GrowthPort: Send + Sync {
    /// What the code takes off now. It keeps nothing for the caller: the code can be used up before
    /// the order is placed. The limit for each customer counts only with a `customer_id`.
    /// `Refused` with `validation_error`, `promo_invalid`, `promo_expired`, `promo_used_up` or
    /// `promo_min_basket`.
    fn evaluate_promotion<'a>(
        &'a self,
        code: &'a str,
        subtotal_cents: i64,
        customer_id: Option<Uuid>,
    ) -> PortFuture<'a, PromoAnswer>;

    /// Empty lists for an unknown customer.
    fn customer_data<'a>(&'a self, customer_id: &'a str) -> PortFuture<'a, CustomerData>;
}

/// What a code takes off, and what is left to pay.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromoAnswer {
    pub promotion_id: String,
    pub code: String,
    pub discount_cents: i64,
    pub total_cents: i64,
}

/// What growth keeps about a customer: lists of free rows, each with its name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomerData(pub BTreeMap<String, Vec<FreeRow>>);
