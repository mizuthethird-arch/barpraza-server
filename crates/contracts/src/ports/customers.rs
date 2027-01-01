//! The calls to customers.

use serde::{Deserialize, Serialize};

use super::PortFuture;

pub trait CustomersPort: Send + Sync {
    /// Makes a request, or gives the one that is still open: twice does no harm. It waits until
    /// every order of the customer has ended. `Refused(validation_error)` for a wrong id.
    fn open_erasure<'a>(&'a self, user_id: &'a str) -> PortFuture<'a, DataRequest>;

    /// Gives the number of guest records that this call joined to the account, 0 for an unknown
    /// email. Twice does no harm: the second call finds nothing left to join.
    fn join_confirmed_email<'a>(&'a self, user_id: &'a str, email: &'a str) -> PortFuture<'a, u32>;
}

/// What a customer asked for about their data, and until when it is due.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataRequest {
    pub id: String,
    pub kind: String,
    pub status: String,
    pub customer_name: Option<String>,
    pub requested_at: String,
    pub due_at: String,
    pub resolved_at: Option<String>,
    pub note: Option<String>,
}
