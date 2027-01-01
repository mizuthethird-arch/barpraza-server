use contracts::ports::ordering::{
    ChannelOrder, ChannelOrderPlaced, CustomerOrder, MoveAnswer, NextStatus, OrderHistoryPage,
    OrderPage, OrderTotal, OrderingPort,
};
use contracts::ports::{PortFuture, StaffActor};

use super::{FakeCalls, not_built};

#[derive(Debug, Default)]
pub struct FakeOrdering {
    pub calls: FakeCalls,
}

impl OrderingPort for FakeOrdering {
    fn total<'a>(&'a self, _order_id: &'a str) -> PortFuture<'a, Option<OrderTotal>> {
        not_built()
    }

    fn cancel<'a>(
        &'a self,
        _order_id: &'a str,
        _venue_id: &'a str,
        _actor: StaffActor,
        _reason: &'a str,
    ) -> PortFuture<'a, ()> {
        not_built()
    }

    fn set_status<'a>(
        &'a self,
        _order_id: &'a str,
        _venue_id: &'a str,
        _actor: StaffActor,
        _to: NextStatus,
    ) -> PortFuture<'a, MoveAnswer> {
        not_built()
    }

    fn place_channel_order<'a>(
        &'a self,
        _key: &'a str,
        _order: ChannelOrder,
    ) -> PortFuture<'a, ChannelOrderPlaced> {
        not_built()
    }

    fn export_page<'a>(
        &'a self,
        _cursor: Option<&'a str>,
        _limit: u32,
    ) -> PortFuture<'a, OrderPage> {
        not_built()
    }

    fn history<'a>(
        &'a self,
        _after: Option<&'a str>,
        _limit: u32,
    ) -> PortFuture<'a, OrderHistoryPage> {
        not_built()
    }

    fn customer_orders<'a>(&'a self, _customer_id: &'a str) -> PortFuture<'a, Vec<CustomerOrder>> {
        not_built()
    }
}
