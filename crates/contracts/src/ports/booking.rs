//! The calls to booking.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{FreeRow, PortFuture};

pub trait BookingPort: Send + Sync {
    /// `NotFound` when no table has this QR, `Refused(qr_rotated)` when a new QR replaced it.
    /// `Unavailable` also when venue cannot be asked for the table.
    fn resolve_qr<'a>(&'a self, token: &'a str) -> PortFuture<'a, QrTable>;

    /// Empty lists for an unknown customer.
    fn customer_data<'a>(&'a self, customer_id: &'a str) -> PortFuture<'a, CustomerData>;
}

/// The table of a QR.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QrTable {
    pub table_id: String,
    pub table_label: String,
    pub zone_name: String,
}

/// What booking keeps about a customer: lists of free rows, each with its name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomerData(pub BTreeMap<String, Vec<FreeRow>>);
