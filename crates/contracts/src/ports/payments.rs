//! The calls to payments.

use serde::{Deserialize, Serialize};

use super::{PortFuture, StaffActor};

/// `Unavailable` means here too: nobody knows if the money moved.
pub trait PaymentsPort: Send + Sync {
    /// `NotFound` or `Refused(code)`. The same key gives the same comp again.
    fn comp_approved<'a>(
        &'a self,
        key: &'a str,
        order_id: &'a str,
        venue_id: &'a str,
        actor: StaffActor,
        comp: CompInput,
    ) -> PortFuture<'a, Comp>;

    /// `Refused(validation_error)` when the ids, joined with commas, pass 20,000 characters.
    fn customer_data<'a>(
        &'a self,
        customer_id: &'a str,
        order_ids: &'a [String],
    ) -> PortFuture<'a, CustomerData>;

    /// `limit` is 1 to 500.
    fn history<'a>(
        &'a self,
        after: Option<&'a str>,
        limit: u32,
    ) -> PortFuture<'a, PaymentHistoryPage>;

    /// The same card gives the same page again.
    /// `Refused(online_payments_off)` or `Refused(provider_error)`.
    fn open_gift_session<'a>(
        &'a self,
        card_id: &'a str,
        venue_id: &'a str,
        amount_cents: i64,
    ) -> PortFuture<'a, GiftCardSession>;

    /// Once for each card. `Refused(no_open_shift)` while no shift is open.
    fn sell_gift_card<'a>(
        &'a self,
        card_id: &'a str,
        venue_id: &'a str,
        actor: StaffActor,
        method: SaleMethod,
        amount_cents: i64,
    ) -> PortFuture<'a, ()>;

    /// The same payment gives the same answer again. `Refused` with `order_total_unavailable`,
    /// `nothing_to_pay`, `split_open` or a refusal of a charge.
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
#[serde(deny_unknown_fields)]
pub struct CompInput {}

/// A comp that was given.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Comp {}

/// What payments keeps about a customer: four lists of free rows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomerData {}

/// Payments for the rebuild of the reports.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaymentHistoryPage {}

/// The page where a gift card is paid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GiftCardSession {}

/// What a gift card paid of an order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GiftPayment {}
