use contracts::ports::PortFuture;
use contracts::ports::customers::{CustomersPort, DataRequest};
use serde_json::json;

use super::FakeCalls;

#[derive(Debug, Default)]
pub struct FakeCustomers {
    pub calls: FakeCalls,
}

impl CustomersPort for FakeCustomers {
    fn open_erasure<'a>(&'a self, user_id: &'a str) -> PortFuture<'a, DataRequest> {
        let arguments = json!({ "user_id": user_id });
        self.calls.answer("open_erasure", arguments)
    }

    fn join_confirmed_email<'a>(&'a self, user_id: &'a str, email: &'a str) -> PortFuture<'a, u32> {
        let arguments = json!({ "user_id": user_id, "email": email });
        self.calls.answer("join_confirmed_email", arguments)
    }
}
