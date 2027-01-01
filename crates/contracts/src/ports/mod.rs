//! The calls between modules. There is one file for each module that is called: its trait
//! `<Callee>Port` and the values that its methods take and give.
//!
//! A caller holds `Arc<dyn VenuePort>` in its state. The called module writes the trait like this:
//! `fn rules(&self) -> PortFuture<'_, Option<VenueRules>> { Box::pin(async move { ... }) }`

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
    /// Nobody knows if it was done.
    #[error("the result is unknown")]
    Unavailable,
}

impl PortError {
    /// True when the caller may send the same call again, with the same key.
    pub fn may_ask_again(&self) -> bool {
        // Not built yet.
        false
    }
}

/// The person who gives an order to another module.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaffActor {}
