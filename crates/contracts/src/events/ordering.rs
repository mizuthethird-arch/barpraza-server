//! The data of the events that ordering publishes.
//! A field that the contract does not require is left out when it is empty.
//! A field that it requires but that may be null is written as null.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrderCreated {
    pub order_id: String,
    pub number: i64,
    pub channel: String,
    pub total_cents: i64,
    pub pickup_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub customer_email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub customer_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub customer_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tracking_token_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub promotion_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discount_cents: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub customer_phone: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<Vec<OrderItem>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
}

/// One line of an order or of a bill.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrderItem {
    pub variant_id: String,
    pub name: String,
    pub qty: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TicketSettled {
    pub order_id: String,
    pub number: i64,
    pub channel: String,
    pub business_date: String,
    pub total_cents: i64,
    pub placed_at: String,
    pub items: Vec<OrderItem>,
}

/// inventory.reserve_stock
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReserveStock {
    pub order_id: String,
    pub lines: Vec<StockLine>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StockLine {
    pub variant_id: String,
    pub qty: i64,
}

/// inventory.release_stock
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseStock {
    pub order_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrderStatusChanged {
    pub order_id: String,
    pub from: String,
    pub to: String,
    pub actor_kind: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrderCancelled {
    pub order_id: String,
    pub reason: Option<String>,
    pub cancelled_by: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrderCollected {
    pub order_id: String,
    pub customer_id: Option<String>,
    pub total_cents: i64,
    /// The lines add up to `total_cents`. Without them the whole order is at 10 %.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vat_lines: Option<Vec<VatLine>>,
}

/// The part of an order at one VAT rate, VAT included.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VatLine {
    /// In basis points: 1000 is 10 %.
    pub vat_rate_bp: i64,
    pub total_cents: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrderItemsSent {
    pub order_id: String,
    pub item_ids: Vec<String>,
    pub station: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ticket: Option<KitchenTicket>,
}

/// What the kitchen prints. It never names the customer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KitchenTicket {
    pub number: String,
    pub channel: String,
    pub table_label: Option<String>,
    pub items: Vec<KitchenTicketItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KitchenTicketItem {
    /// The dish, for the routing to a station.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product_id: Option<String>,
    pub id: String,
    pub name: String,
    pub qty: i64,
    pub note: Option<String>,
    /// Names of the chosen modifiers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modifiers: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableCalled {
    pub table_id: String,
    pub table_label: String,
    pub kind: String,
}

/// payment.requested: asks payments to open an online payment for the order total.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaymentRequested {
    pub order_id: String,
    pub amount_cents: i64,
}

/// payment.refund_requested: asks payments to give back an online payment in full.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaymentRefundRequested {
    pub order_id: String,
    pub payment_id: String,
    pub amount_cents: i64,
    pub reason: String,
}
