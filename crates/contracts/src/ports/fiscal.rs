//! The calls to fiscal.

use serde::{Deserialize, Serialize};

use super::PortFuture;

pub trait FiscalPort: Send + Sync {
    /// Calculates every record again, up to the last one at the start of the call. A broken chain is
    /// an answer too, with the first record that does not match.
    fn verify_chain(&self) -> PortFuture<'_, ChainCheck>;
}

/// If the records of the invoices are whole.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChainCheck {
    pub valid: bool,
    pub record_count: i64,
    /// The number of the invoice, such as `S-12`, or `chain` when the last records are missing.
    pub broken_at: Option<String>,
}
