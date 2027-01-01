use contracts::ports::PortFuture;
use contracts::ports::notify::{
    CustomerData, DirectMessage, NotificationId, NotifyPort, SupplierMessage,
};
use serde_json::json;
use uuid::Uuid;

use super::FakeCalls;

#[derive(Debug, Default)]
pub struct FakeNotify {
    pub calls: FakeCalls,
}

impl NotifyPort for FakeNotify {
    fn send_direct<'a>(
        &'a self,
        key: &'a str,
        message: DirectMessage,
    ) -> PortFuture<'a, NotificationId> {
        let arguments = json!({ "key": key, "message": message });
        self.calls.answer("send_direct", arguments)
    }

    fn send_message<'a>(
        &'a self,
        key: &'a str,
        message: SupplierMessage,
    ) -> PortFuture<'a, NotificationId> {
        let arguments = json!({ "key": key, "message": message });
        self.calls.answer("send_message", arguments)
    }

    fn send_review_request<'a>(
        &'a self,
        order_id: Uuid,
        review_url: &'a str,
    ) -> PortFuture<'a, NotificationId> {
        let arguments = json!({ "order_id": order_id.to_string(), "review_url": review_url });
        self.calls.answer("send_review_request", arguments)
    }

    fn customer_data<'a>(&'a self, user_id: &'a str) -> PortFuture<'a, CustomerData> {
        let arguments = json!({ "user_id": user_id });
        self.calls.answer("customer_data", arguments)
    }
}
