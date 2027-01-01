//! The calls to payments.

use std::fmt;

use serde::{Deserialize, Serialize};

use super::{FreeRow, PortFuture, StaffActor};

/// `Unavailable` means here too: nobody knows if the money moved.
pub trait PaymentsPort: Send + Sync {
    /// The same key gives the same comp again, for 24 hours. With another comp it is
    /// `Refused(idempotency_key_reused)`. `NotFound` for an order that this venue does not have,
    /// else `Refused` with `validation_error`, `split_open` or `order_total_unavailable`.
    fn comp_approved<'a>(
        &'a self,
        key: &'a str,
        order_id: &'a str,
        venue_id: &'a str,
        actor: StaffActor,
        comp: CompInput,
    ) -> PortFuture<'a, Comp>;

    /// Empty lists for an unknown customer. `Refused(validation_error)` when the ids, joined with
    /// commas, pass 20,000 characters.
    fn customer_data<'a>(
        &'a self,
        customer_id: &'a str,
        order_ids: &'a [String],
    ) -> PortFuture<'a, CustomerData>;

    /// Every payment by id, each with its refunds. `after` is the `next_cursor` of the page before:
    /// None for the first page, and on the last one. A payment that is made meanwhile can be missing.
    /// `Refused(validation_error)` for a `limit` outside of 1 to 500 or an `after` over 64 characters.
    fn history<'a>(
        &'a self,
        after: Option<&'a str>,
        limit: u32,
    ) -> PortFuture<'a, PaymentHistoryPage>;

    /// The card is the key: it has one page for its whole life, also with another amount.
    /// `Refused` with `validation_error`, `online_payments_off` or `provider_error`.
    /// `provider_error` means: the provider said no. When it did not answer, or failed itself, the
    /// result is `Unavailable`.
    fn open_gift_session<'a>(
        &'a self,
        card_id: &'a str,
        venue_id: &'a str,
        amount_cents: i64,
    ) -> PortFuture<'a, GiftCardSession>;

    /// The card is the key: it is sold once, and the same card again changes nothing.
    /// `Refused(no_open_shift)` while no shift is open, or `Refused(validation_error)`.
    fn sell_gift_card<'a>(
        &'a self,
        card_id: &'a str,
        venue_id: &'a str,
        actor: StaffActor,
        method: SaleMethod,
        amount_cents: i64,
    ) -> PortFuture<'a, ()>;

    /// The `payment_id` is the key: the same one gives the same answer again and takes nothing more.
    /// It pays what is left of the order, at most `max_cents`. `NotFound` for an order that this venue does
    /// not have, else `Refused` with `validation_error`, `order_total_unavailable`, `order_cancelled`,
    /// `nothing_to_pay` or `split_open`.
    fn pay_with_gift<'a>(
        &'a self,
        order_id: &'a str,
        venue_id: &'a str,
        payment_id: &'a str,
        max_cents: i64,
    ) -> PortFuture<'a, GiftPayment>;
}

/// How a gift card is paid at the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaleMethod {
    Cash,
    CardTerminal,
}

/// What the house pays: some lines, a percent or an amount.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CompInput {
    Lines { lines: Vec<LineQty>, reason: String },
    Percent { percent: i64, reason: String },
    Amount { amount_cents: i64, reason: String },
}

/// How many pieces of a line of the order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LineQty {
    pub line_id: String,
    pub qty: i64,
}

/// A comp that was given.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Comp {
    pub id: String,
    pub order_id: String,
    pub kind: String,
    pub amount_cents: i64,
    pub reason: String,
    /// None unless the kind is `lines`.
    pub lines: Option<Vec<LineQty>>,
    pub given_by: String,
    pub given_by_name: String,
    pub created_at: String,
}

/// What payments keeps about a customer: four lists of free rows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomerData {
    pub payments: Vec<FreeRow>,
    pub refunds: Vec<FreeRow>,
    pub split_parts: Vec<FreeRow>,
    pub saved_cards: Vec<FreeRow>,
}

/// Payments for the rebuild of the reports.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaymentHistoryPage {
    pub payments: Vec<PaymentHistoryEntry>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaymentHistoryEntry {
    pub payment_id: String,
    pub venue_id: String,
    pub order_id: String,
    pub method: String,
    pub amount_cents: i64,
    pub change_cents: i64,
    pub business_date: String,
    pub created_at: String,
    pub refunds: Vec<PaymentHistoryRefund>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaymentHistoryRefund {
    pub refund_id: String,
    pub amount_cents: i64,
    pub business_date: String,
    pub created_at: String,
}

/// The page where a gift card is paid. Who has the url can open it: `{:?}` does not show it.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GiftCardSession {
    pub redirect_url: String,
}

impl fmt::Debug for GiftCardSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GiftCardSession")
            .finish_non_exhaustive()
    }
}

/// What a gift card paid of an order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GiftPayment {
    pub payment_id: String,
    pub amount_cents: i64,
    pub left_to_pay_cents: i64,
}
