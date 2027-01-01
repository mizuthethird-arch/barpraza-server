use contracts::ports::payments::{
    Comp, CompInput, CustomerData, GiftCardSession, GiftPayment, PaymentHistoryPage, PaymentsPort,
    SaleMethod,
};
use contracts::ports::{PortFuture, StaffActor};

use super::{FakeCalls, not_built};

#[derive(Debug, Default)]
pub struct FakePayments {
    pub calls: FakeCalls,
}

impl PaymentsPort for FakePayments {
    fn comp_approved<'a>(
        &'a self,
        _key: &'a str,
        _order_id: &'a str,
        _venue_id: &'a str,
        _actor: StaffActor,
        _comp: CompInput,
    ) -> PortFuture<'a, Comp> {
        not_built()
    }

    fn customer_data<'a>(
        &'a self,
        _customer_id: &'a str,
        _order_ids: &'a [String],
    ) -> PortFuture<'a, CustomerData> {
        not_built()
    }

    fn history<'a>(
        &'a self,
        _after: Option<&'a str>,
        _limit: u32,
    ) -> PortFuture<'a, PaymentHistoryPage> {
        not_built()
    }

    fn open_gift_session<'a>(
        &'a self,
        _card_id: &'a str,
        _venue_id: &'a str,
        _amount_cents: i64,
    ) -> PortFuture<'a, GiftCardSession> {
        not_built()
    }

    fn sell_gift_card<'a>(
        &'a self,
        _card_id: &'a str,
        _venue_id: &'a str,
        _actor: StaffActor,
        _method: SaleMethod,
        _amount_cents: i64,
    ) -> PortFuture<'a, ()> {
        not_built()
    }

    fn pay_with_gift<'a>(
        &'a self,
        _order_id: &'a str,
        _venue_id: &'a str,
        _payment_id: &'a str,
        _max_cents: i64,
    ) -> PortFuture<'a, GiftPayment> {
        not_built()
    }
}
