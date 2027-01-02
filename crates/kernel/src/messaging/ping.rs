//! Asks whether the bus answers.

use crate::db::{self, DbPool};

/// True when the schema `bus` answers.
pub async fn ping(bus: &DbPool) -> bool {
    db::ping(bus).await
}
