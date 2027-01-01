use contracts::ports::PortFuture;
use contracts::ports::channels::{ChannelsPort, CustomerData};

use super::{FakeCalls, not_built};

#[derive(Debug, Default)]
pub struct FakeChannels {
    pub calls: FakeCalls,
}

impl ChannelsPort for FakeChannels {
    fn customer_data<'a>(&'a self, _customer_id: &'a str) -> PortFuture<'a, CustomerData> {
        not_built()
    }
}
