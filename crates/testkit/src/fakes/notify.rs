use contracts::ports::PortFuture;
use contracts::ports::notify::{
    CustomerData, DirectMessage, NotificationId, NotifyPort, SupplierMessage,
};
use uuid::Uuid;

use super::{FakeCalls, not_built};

#[derive(Debug, Default)]
pub struct FakeNotify {
    pub calls: FakeCalls,
}

impl NotifyPort for FakeNotify {
    fn send_direct<'a>(
        &'a self,
        _key: &'a str,
        _message: DirectMessage,
    ) -> PortFuture<'a, NotificationId> {
        not_built()
    }

    fn send_message<'a>(
        &'a self,
        _key: &'a str,
        _message: SupplierMessage,
    ) -> PortFuture<'a, NotificationId> {
        not_built()
    }

    fn send_review_request<'a>(
        &'a self,
        _order_id: Uuid,
        _review_url: &'a str,
    ) -> PortFuture<'a, NotificationId> {
        not_built()
    }

    fn customer_data<'a>(&'a self, _user_id: &'a str) -> PortFuture<'a, CustomerData> {
        not_built()
    }
}
