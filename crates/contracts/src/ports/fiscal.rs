//! The calls to fiscal.

use serde::{Deserialize, Serialize};

use super::PortFuture;

pub trait FiscalPort: Send + Sync {
    /// A broken chain is an answer too, with the invoice where it breaks.
    fn verify_chain(&self) -> PortFuture<'_, ChainCheck>;
}

/// If the records of the invoices are whole.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChainCheck {}
