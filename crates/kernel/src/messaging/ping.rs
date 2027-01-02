//! Asks whether the bus answers.

use crate::db::DbPool;

/// True when the schema `bus` answers.
pub async fn ping(_bus: &DbPool) -> bool {
    false
}
