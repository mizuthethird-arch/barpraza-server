//! The calls to reports.

use serde::{Deserialize, Serialize};

use super::PortFuture;

pub trait ReportsPort: Send + Sync {
    /// Both days are `YYYY-MM-DD`. `Refused(validation_error)` or `Refused(range_too_long)`.
    fn item_sales<'a>(&'a self, from: &'a str, to: &'a str) -> PortFuture<'a, Vec<ItemSales>>;
}

/// How often a dish was sold on a day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemSales {}
