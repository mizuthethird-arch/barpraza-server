use contracts::ports::PortFuture;
use contracts::ports::growth::{CustomerData, GrowthPort, PromoAnswer};
use uuid::Uuid;

use super::{FakeCalls, not_built};

#[derive(Debug, Default)]
pub struct FakeGrowth {
    pub calls: FakeCalls,
}

impl GrowthPort for FakeGrowth {
    fn evaluate_promotion<'a>(
        &'a self,
        _code: &'a str,
        _subtotal_cents: i64,
        _customer_id: Option<Uuid>,
    ) -> PortFuture<'a, PromoAnswer> {
        not_built()
    }

    fn customer_data<'a>(&'a self, _customer_id: &'a str) -> PortFuture<'a, CustomerData> {
        not_built()
    }
}
