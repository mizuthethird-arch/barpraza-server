//! The calls to venue.

use serde::{Deserialize, Serialize};

use super::PortFuture;

pub trait VenuePort: Send + Sync {
    /// None when the venue has no settings yet.
    fn rules(&self) -> PortFuture<'_, Option<VenueRules>>;

    /// None for any unknown text. A table that is not in use comes too: look at `is_active`.
    fn find_table<'a>(&'a self, table_id: &'a str) -> PortFuture<'a, Option<VenueTable>>;

    /// An order can be taken only when `accepting_orders` and `open_now` are both true.
    fn public_status(&self) -> PortFuture<'_, PublicVenueStatus>;
}

/// When the venue takes orders.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VenueRules {}

/// A table with its zone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VenueTable {}

/// What everybody may know: open or closed, and since when.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublicVenueStatus {}
