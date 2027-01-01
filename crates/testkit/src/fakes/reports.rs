use contracts::ports::PortFuture;
use contracts::ports::reports::{ItemSales, ReportsPort};

use super::{FakeCalls, not_built};

#[derive(Debug, Default)]
pub struct FakeReports {
    pub calls: FakeCalls,
}

impl ReportsPort for FakeReports {
    fn item_sales<'a>(&'a self, _from: &'a str, _to: &'a str) -> PortFuture<'a, Vec<ItemSales>> {
        not_built()
    }
}
