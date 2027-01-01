//! The calls to ordering.

use serde::{Deserialize, Serialize};

use super::{PortFuture, StaffActor};

pub trait OrderingPort: Send + Sync {
    /// None for an unknown order, and for a text that is no id.
    fn total<'a>(&'a self, order_id: &'a str) -> PortFuture<'a, Option<OrderTotal>>;

    /// Ok also when the order is cancelled already, so twice does no harm. `NotFound` for an unknown
    /// order, `Refused(invalid_transition)` for one that is collected or paid, or
    /// `Refused(validation_error)`. `reason` has 1 to 200 characters.
    fn cancel<'a>(
        &'a self,
        order_id: &'a str,
        venue_id: &'a str,
        actor: StaffActor,
        reason: &'a str,
    ) -> PortFuture<'a, ()>;

    /// `NotFound` for an unknown order, or `Refused(validation_error)`. A move that the order does not
    /// allow is an answer too: `is_applied` is false, and `status` is what the order keeps, or None
    /// when that is not known. A move to the status that the order has is applied: twice does no harm.
    fn set_status<'a>(
        &'a self,
        order_id: &'a str,
        venue_id: &'a str,
        actor: StaffActor,
        to: NextStatus,
    ) -> PortFuture<'a, MoveAnswer>;

    /// The same key gives the same order again, for 24 hours. With another order it is
    /// `Refused(idempotency_key_reused)`. Else `Refused` with `validation_error`,
    /// `product_unavailable`, `modifiers_required` or `not_accepting_orders`.
    fn place_channel_order<'a>(
        &'a self,
        key: &'a str,
        order: ChannelOrder,
    ) -> PortFuture<'a, ChannelOrderPlaced>;

    /// The first page has no cursor, and `next_cursor` is None on the last one. Demo orders are left
    /// out. `limit` is 1 to 100. `Refused(validation_error)` for a wrong cursor or limit.
    fn export_page<'a>(&'a self, cursor: Option<&'a str>, limit: u32) -> PortFuture<'a, OrderPage>;

    /// Every order by id, without demo orders and voided lines. `after` is the `next_cursor` of the
    /// page before: None for the first page, and on the last one. An order that is placed meanwhile can
    /// be missing. `limit` is 1 to 500, else `Refused(validation_error)`.
    fn history<'a>(
        &'a self,
        after: Option<&'a str>,
        limit: u32,
    ) -> PortFuture<'a, OrderHistoryPage>;

    /// The newest first, without voided lines. An empty list for an unknown customer.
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

/// If the order has the wanted status, and the status that it has now, when that is known.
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
