use contracts::ports::ordering::{
    ChannelOrder, ChannelOrderPlaced, CustomerOrder, MoveAnswer, NextStatus, OrderHistoryPage,
    OrderPage, OrderTotal, OrderingPort,
};
use contracts::ports::{PortFuture, StaffActor};
use serde_json::json;

use super::FakeCalls;

#[derive(Debug, Default)]
pub struct FakeOrdering {
    pub calls: FakeCalls,
}

impl OrderingPort for FakeOrdering {
    fn total<'a>(&'a self, order_id: &'a str) -> PortFuture<'a, Option<OrderTotal>> {
        let arguments = json!({ "order_id": order_id });
        self.calls.answer("total", arguments)
    }

    fn cancel<'a>(
        &'a self,
        order_id: &'a str,
        venue_id: &'a str,
        actor: StaffActor,
        reason: &'a str,
    ) -> PortFuture<'a, ()> {
        let arguments = json!({
            "order_id": order_id,
            "venue_id": venue_id,
            "actor": actor,
            "reason": reason,
        });
        self.calls.answer("cancel", arguments)
    }

    fn set_status<'a>(
        &'a self,
        order_id: &'a str,
        venue_id: &'a str,
        actor: StaffActor,
        to: NextStatus,
    ) -> PortFuture<'a, MoveAnswer> {
        let arguments = json!({
            "order_id": order_id,
            "venue_id": venue_id,
            "actor": actor,
            "to": to,
        });
        self.calls.answer("set_status", arguments)
    }

    fn place_channel_order<'a>(
        &'a self,
        key: &'a str,
        order: ChannelOrder,
    ) -> PortFuture<'a, ChannelOrderPlaced> {
        let arguments = json!({ "key": key, "order": order });
        self.calls.answer("place_channel_order", arguments)
    }

    fn export_page<'a>(&'a self, cursor: Option<&'a str>, limit: u32) -> PortFuture<'a, OrderPage> {
        let arguments = json!({ "cursor": cursor, "limit": limit });
        self.calls.answer("export_page", arguments)
    }

    fn history<'a>(
        &'a self,
        after: Option<&'a str>,
        limit: u32,
    ) -> PortFuture<'a, OrderHistoryPage> {
        let arguments = json!({ "after": after, "limit": limit });
        self.calls.answer("history", arguments)
    }

    fn customer_orders<'a>(&'a self, customer_id: &'a str) -> PortFuture<'a, Vec<CustomerOrder>> {
        let arguments = json!({ "customer_id": customer_id });
        self.calls.answer("customer_orders", arguments)
    }
}
