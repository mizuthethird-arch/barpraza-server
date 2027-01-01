//! The calls to reports.

use serde::{Deserialize, Serialize};

use super::PortFuture;

pub trait ReportsPort: Send + Sync {
    /// By day and variant, without cancelled orders. Both days are `YYYY-MM-DD` and count too.
    /// `Refused(validation_error)` for a wrong day or an end before the start,
    /// `Refused(range_too_long)` for more than 366 days.
    fn item_sales<'a>(&'a self, from: &'a str, to: &'a str) -> PortFuture<'a, Vec<ItemSales>>;
}

/// How often a dish was sold on a day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemSales {
    pub day: String,
    pub variant_id: String,
    pub name: String,
    pub qty: i64,
}
