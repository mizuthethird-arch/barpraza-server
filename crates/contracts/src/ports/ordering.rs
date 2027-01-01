//! The calls to ordering.

use serde::{Deserialize, Serialize};

use super::{PortFuture, StaffActor};

pub trait OrderingPort: Send + Sync {
    /// None for an unknown order.
    fn total<'a>(&'a self, order_id: &'a str) -> PortFuture<'a, Option<OrderTotal>>;

    /// Ok also when the order is cancelled already. Else `NotFound` or `Refused(code)`.
    fn cancel<'a>(
        &'a self,
        order_id: &'a str,
        venue_id: &'a str,
        actor: StaffActor,
        reason: &'a str,
    ) -> PortFuture<'a, ()>;

    /// A refused move is an answer too, with the status that the order keeps.
    fn set_status<'a>(
        &'a self,
        order_id: &'a str,
        venue_id: &'a str,
        actor: StaffActor,
        to: NextStatus,
    ) -> PortFuture<'a, MoveAnswer>;

    /// The same key gives the same order again.
    fn place_channel_order<'a>(
        &'a self,
        key: &'a str,
        order: ChannelOrder,
    ) -> PortFuture<'a, ChannelOrderPlaced>;

    /// `limit` is 1 to 100. `Refused(bad_request)` for a wrong cursor or limit.
    fn export_page<'a>(&'a self, cursor: Option<&'a str>, limit: u32) -> PortFuture<'a, OrderPage>;

    /// `limit` is 1 to 500.
    fn history<'a>(
        &'a self,
        after: Option<&'a str>,
        limit: u32,
    ) -> PortFuture<'a, OrderHistoryPage>;

    fn customer_orders<'a>(&'a self, customer_id: &'a str) -> PortFuture<'a, Vec<CustomerOrder>>;
}

/// Where the kitchen moves an order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NextStatus {
    Preparing,
    Ready,
    Collected,
}

/// What an order costs, with its lines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrderTotal {}

/// If the order was moved, and the status that it has now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoveAnswer {}

/// An order from a delivery platform.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelOrder {}

/// The order that was made of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelOrderPlaced {}

/// Orders for the export, `InternalOrderPage` in the document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrderPage {}

/// Orders for the rebuild of the reports.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrderHistoryPage {}

/// An order of a customer, for the export of their data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomerOrder {}
