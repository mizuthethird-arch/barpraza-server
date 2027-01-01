use contracts::ports::PortFuture;
use contracts::ports::channels::{ChannelsPort, CustomerData};
use serde_json::json;

use super::FakeCalls;

#[derive(Debug, Default)]
pub struct FakeChannels {
    pub calls: FakeCalls,
}

impl ChannelsPort for FakeChannels {
    fn customer_data<'a>(&'a self, customer_id: &'a str) -> PortFuture<'a, CustomerData> {
        let arguments = json!({ "customer_id": customer_id });
        self.calls.answer("customer_data", arguments)
    }
}
