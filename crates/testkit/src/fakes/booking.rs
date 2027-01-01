use contracts::ports::PortFuture;
use contracts::ports::booking::{BookingPort, CustomerData, QrTable};
use serde_json::json;

use super::FakeCalls;

#[derive(Debug, Default)]
pub struct FakeBooking {
    pub calls: FakeCalls,
}

impl BookingPort for FakeBooking {
    fn resolve_qr<'a>(&'a self, token: &'a str) -> PortFuture<'a, QrTable> {
        let arguments = json!({ "token": token });
        self.calls.answer("resolve_qr", arguments)
    }

    fn customer_data<'a>(&'a self, customer_id: &'a str) -> PortFuture<'a, CustomerData> {
        let arguments = json!({ "customer_id": customer_id });
        self.calls.answer("customer_data", arguments)
    }
}
