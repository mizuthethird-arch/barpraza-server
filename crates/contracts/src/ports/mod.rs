//! The calls between modules. There is one file for each module that is called: its trait
//! `<Callee>Port` and the values that its methods take and give.
//!
//! A caller holds `Arc<dyn VenuePort>` in its state. The called module writes the trait like this:
//! `fn rules(&self) -> PortFuture<'_, Option<VenueRules>> { Box::pin(async move { ... }) }`
//!
//! What holds for every method:
//! - A caller sets its own time limit. When it ends, the result is unknown too.
//! - The comment of a method names its refusals.
//! - A `key` is made by the caller, once for each thing to do. It has 1 to 100 characters, else
//!   `Refused(bad_request)`.
//! - A method that only reads may always be asked again. For any other its comment says what a
//!   second call does.

pub mod booking;
pub mod catalog;
pub mod channels;
pub mod content;
pub mod customers;
pub mod fiscal;
pub mod growth;
pub mod identity;
pub mod intel;
pub mod inventory;
pub mod notify;
pub mod ops;
pub mod ordering;
pub mod payments;
pub mod procurement;
pub mod reports;
pub mod venue;

use std::pin::Pin;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use thiserror::Error;

/// What each method of a port gives. A trait with `async fn` does not work behind `Arc<dyn ...>`.
pub type PortFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, PortError>> + Send + 'a>>;

/// Why a call has no value. It never carries the text of an error: that stands in the log.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PortError {
    #[error("not found")]
    NotFound,
    /// A certain no, with its code, such as `split_open`.
    #[error("refused: {0}")]
    Refused(String),
    /// Nobody knows if it was done. Also when the server is too busy to begin.
    #[error("the result is unknown")]
    Unavailable,
}

impl PortError {
    /// True when the result is unknown. The caller may then send the same call again, but only with
    /// the same key, or where the comment of the method says that twice does no harm.
    pub fn may_ask_again(&self) -> bool {
        *self == Self::Unavailable
    }
}

/// The person who gives an order to another module.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaffActor {
    pub staff_id: String,
    pub staff_name: String,
}

/// A row that a module keeps about a customer. Its fields are up to the module.
pub type FreeRow = Map<String, Value>;
