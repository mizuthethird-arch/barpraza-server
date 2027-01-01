//! The calls to customers.

use serde::{Deserialize, Serialize};

use super::PortFuture;

pub trait CustomersPort: Send + Sync {
    /// Gives the open request again when there is one.
    fn open_erasure<'a>(&'a self, user_id: &'a str) -> PortFuture<'a, DataRequest>;

    /// Gives the number of guest records that now belong to the account. It is safe to repeat.
    fn join_confirmed_email<'a>(&'a self, user_id: &'a str, email: &'a str) -> PortFuture<'a, u32>;
}

/// What a customer asked for about their data, and until when it is due.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataRequest {}
