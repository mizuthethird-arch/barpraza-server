use contracts::ports::PortFuture;
use contracts::ports::booking::{BookingPort, CustomerData, QrTable};

use super::{FakeCalls, not_built};

#[derive(Debug, Default)]
pub struct FakeBooking {
    pub calls: FakeCalls,
}

impl BookingPort for FakeBooking {
    fn resolve_qr<'a>(&'a self, _token: &'a str) -> PortFuture<'a, QrTable> {
        not_built()
    }

    fn customer_data<'a>(&'a self, _customer_id: &'a str) -> PortFuture<'a, CustomerData> {
        not_built()
    }
}
