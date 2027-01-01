use contracts::ports::PortFuture;
use contracts::ports::procurement::{CostRefresh, ProcurementPort};

use super::{FakeCalls, not_built};

#[derive(Debug, Default)]
pub struct FakeProcurement {
    pub calls: FakeCalls,
}

impl ProcurementPort for FakeProcurement {
    fn cost_refresh(&self) -> PortFuture<'_, CostRefresh> {
        not_built()
    }
}
