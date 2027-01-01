//! The calls to procurement.

use serde::{Deserialize, Serialize};

use super::PortFuture;

pub trait ProcurementPort: Send + Sync {
    /// Calculates the cost of every dish again, so twice does no harm. `Refused(feature_disabled)`
    /// while its flag is off, `Refused` with `inventory_unavailable` or `catalog_unavailable` when one
    /// of them fails.
    fn cost_refresh(&self) -> PortFuture<'_, CostRefresh>;
}

/// How many dishes were calculated, and how many have another cost now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CostRefresh {
    pub job: String,
    pub dishes: i64,
    pub changed: i64,
}
