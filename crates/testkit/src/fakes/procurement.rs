use contracts::ports::PortFuture;
use contracts::ports::procurement::{CostRefresh, ProcurementPort};
use serde_json::json;

use super::FakeCalls;

#[derive(Debug, Default)]
pub struct FakeProcurement {
    pub calls: FakeCalls,
}

impl ProcurementPort for FakeProcurement {
    fn cost_refresh(&self) -> PortFuture<'_, CostRefresh> {
        self.calls.answer("cost_refresh", json!({}))
    }
}
