use contracts::ports::PortFuture;
use contracts::ports::fiscal::{ChainCheck, FiscalPort};

use super::{FakeCalls, not_built};

#[derive(Debug, Default)]
pub struct FakeFiscal {
    pub calls: FakeCalls,
}

impl FiscalPort for FakeFiscal {
    fn verify_chain(&self) -> PortFuture<'_, ChainCheck> {
        not_built()
    }
}
