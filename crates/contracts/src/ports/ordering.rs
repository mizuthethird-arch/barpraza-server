//! The calls to ordering.

use serde::{Deserialize, Serialize};

use super::{PortFuture, StaffActor};

pub trait OrderingPort: Send + Sync {
    /// None for an unknown order, and for a text that is no id.
    fn total<'a>(&'a self, order_id: &'a str) -> PortFuture<'a, Option<OrderTotal>>;

    /// Ok also when the order is cancelled already, so twice does no harm. `NotFound` for an unknown
    /// order, `Refused(invalid_transition)` for a status that does not allow it, such as `collected`
    /// or `paid`, or `Refused(validation_error)`. An order that was paid in advance can be cancelled:
    /// its status is not `paid`. `reason` has 1 to 200 characters.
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
pub struct OrderTotal {
    pub order_id: String,
    pub venue_id: String,
    pub number: String,
    pub status: String,
    pub total_cents: i64,
    /// Without voided lines.
    pub items: Vec<OrderTotalLine>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrderTotalLine {
    pub id: String,
    pub name: String,
    pub qty: i64,
    pub price_cents: i64,
}

/// If the order has the wanted status, and the status that it has now, when that is known.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoveAnswer {
    pub is_applied: bool,
    pub status: Option<String>,
}

/// An order from a delivery platform.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelOrder {
    pub channel: String,
    pub customer_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    pub items: Vec<ChannelOrderLine>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelOrderLine {
    pub variant_id: String,
    pub qty: i64,
    pub unit_price_cents: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// The order that was made of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelOrderPlaced {
    pub id: String,
    pub number: String,
}

/// Orders for the export, `InternalOrderPage` in the document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrderPage {
    pub items: Vec<ExportedOrder>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportedOrder {
    pub id: String,
    pub number: String,
    pub channel: String,
    pub status: String,
    pub total_cents: i64,
    pub placed_at: String,
    pub pickup_at: Option<String>,
    pub items: Vec<ExportedOrderLine>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportedOrderLine {
    pub name: String,
    pub qty: i64,
    pub unit_price_cents: i64,
}

/// Orders for the rebuild of the reports.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrderHistoryPage {
    pub orders: Vec<OrderHistoryEntry>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrderHistoryEntry {
    pub order_id: String,
    pub venue_id: String,
    pub number: String,
    pub business_date: String,
    pub channel: String,
    pub status: String,
    pub total_cents: i64,
    pub placed_at: String,
    pub pickup_at: Option<String>,
    pub ready_at: Option<String>,
    pub items: Vec<OrderHistoryLine>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrderHistoryLine {
    pub variant_id: String,
    pub name: String,
    pub qty: i64,
}

/// An order of a customer, for the export of their data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomerOrder {
    pub id: String,
    pub number: String,
    pub status: String,
    pub channel: String,
    pub customer_name: Option<String>,
    pub total_cents: i64,
    pub placed_at: String,
    pub pickup_at: Option<String>,
    pub items: Vec<CustomerOrderLine>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomerOrderLine {
    pub name: String,
    pub qty: i64,
    pub price_cents: i64,
}
