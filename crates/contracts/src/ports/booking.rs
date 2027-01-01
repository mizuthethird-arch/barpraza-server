//! The calls to booking.

use serde::{Deserialize, Serialize};

use super::PortFuture;

pub trait BookingPort: Send + Sync {
    /// `NotFound`, or `Refused(qr_rotated)` when a new QR replaced this one.
    fn resolve_qr<'a>(&'a self, token: &'a str) -> PortFuture<'a, QrTable>;

    /// Empty lists for an unknown customer.
    fn customer_data<'a>(&'a self, customer_id: &'a str) -> PortFuture<'a, CustomerData>;
}

/// The table of a QR.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QrTable {}

/// What booking keeps about a customer: lists of free rows, each with its name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomerData {}
