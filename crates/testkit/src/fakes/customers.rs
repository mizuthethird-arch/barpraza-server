use contracts::ports::PortFuture;
use contracts::ports::customers::{CustomersPort, DataRequest};

use super::{FakeCalls, not_built};

#[derive(Debug, Default)]
pub struct FakeCustomers {
    pub calls: FakeCalls,
}

impl CustomersPort for FakeCustomers {
    fn open_erasure<'a>(&'a self, _user_id: &'a str) -> PortFuture<'a, DataRequest> {
        not_built()
    }

    fn join_confirmed_email<'a>(
        &'a self,
        _user_id: &'a str,
        _email: &'a str,
    ) -> PortFuture<'a, u32> {
        not_built()
    }
}
