use contracts::ports::PortFuture;
use contracts::ports::reports::{ItemSales, ReportsPort};
use serde_json::json;

use super::FakeCalls;

#[derive(Debug, Default)]
pub struct FakeReports {
    pub calls: FakeCalls,
}

impl ReportsPort for FakeReports {
    fn item_sales<'a>(&'a self, from: &'a str, to: &'a str) -> PortFuture<'a, Vec<ItemSales>> {
        let arguments = json!({ "from": from, "to": to });
        self.calls.answer("item_sales", arguments)
    }
}
