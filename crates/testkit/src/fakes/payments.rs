use contracts::ports::payments::{
    Comp, CompInput, CustomerData, GiftCardSession, GiftPayment, PaymentHistoryPage, PaymentsPort,
    SaleMethod,
};
use contracts::ports::{PortFuture, StaffActor};
use serde_json::json;

use super::FakeCalls;

#[derive(Debug, Default)]
pub struct FakePayments {
    pub calls: FakeCalls,
}

impl PaymentsPort for FakePayments {
    fn comp_approved<'a>(
        &'a self,
        key: &'a str,
        order_id: &'a str,
        venue_id: &'a str,
        actor: StaffActor,
        comp: CompInput,
    ) -> PortFuture<'a, Comp> {
        let arguments = json!({
            "key": key,
            "order_id": order_id,
            "venue_id": venue_id,
            "actor": actor,
            "comp": comp,
        });
        self.calls.answer("comp_approved", arguments)
    }

    fn customer_data<'a>(
        &'a self,
        customer_id: &'a str,
        order_ids: &'a [String],
    ) -> PortFuture<'a, CustomerData> {
        let arguments = json!({ "customer_id": customer_id, "order_ids": order_ids });
        self.calls.answer("customer_data", arguments)
    }

    fn history<'a>(
        &'a self,
        after: Option<&'a str>,
        limit: u32,
    ) -> PortFuture<'a, PaymentHistoryPage> {
        let arguments = json!({ "after": after, "limit": limit });
        self.calls.answer("history", arguments)
    }

    fn open_gift_session<'a>(
        &'a self,
        card_id: &'a str,
        venue_id: &'a str,
        amount_cents: i64,
    ) -> PortFuture<'a, GiftCardSession> {
        let arguments = json!({
            "card_id": card_id,
            "venue_id": venue_id,
            "amount_cents": amount_cents,
        });
        self.calls.answer("open_gift_session", arguments)
    }

    fn sell_gift_card<'a>(
        &'a self,
        card_id: &'a str,
        venue_id: &'a str,
        actor: StaffActor,
        method: SaleMethod,
        amount_cents: i64,
    ) -> PortFuture<'a, ()> {
        let arguments = json!({
            "card_id": card_id,
            "venue_id": venue_id,
            "actor": actor,
            "method": method,
            "amount_cents": amount_cents,
        });
        self.calls.answer("sell_gift_card", arguments)
    }

    fn pay_with_gift<'a>(
        &'a self,
        order_id: &'a str,
        venue_id: &'a str,
        payment_id: &'a str,
        max_cents: i64,
    ) -> PortFuture<'a, GiftPayment> {
        let arguments = json!({
            "order_id": order_id,
            "venue_id": venue_id,
            "payment_id": payment_id,
            "max_cents": max_cents,
        });
        self.calls.answer("pay_with_gift", arguments)
    }
}
