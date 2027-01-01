use contracts::ports::PortFuture;
use contracts::ports::fiscal::{ChainCheck, FiscalPort};
use serde_json::json;

use super::FakeCalls;

#[derive(Debug, Default)]
pub struct FakeFiscal {
    pub calls: FakeCalls,
}

impl FiscalPort for FakeFiscal {
    fn verify_chain(&self) -> PortFuture<'_, ChainCheck> {
        self.calls.answer("verify_chain", json!({}))
    }
}
