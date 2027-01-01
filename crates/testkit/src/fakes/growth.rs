use contracts::ports::PortFuture;
use contracts::ports::growth::{CustomerData, GrowthPort, PromoAnswer};
use serde_json::json;
use uuid::Uuid;

use super::FakeCalls;

#[derive(Debug, Default)]
pub struct FakeGrowth {
    pub calls: FakeCalls,
}

impl GrowthPort for FakeGrowth {
    fn evaluate_promotion<'a>(
        &'a self,
        code: &'a str,
        subtotal_cents: i64,
        customer_id: Option<Uuid>,
    ) -> PortFuture<'a, PromoAnswer> {
        let arguments = json!({
            "code": code,
            "subtotal_cents": subtotal_cents,
            "customer_id": customer_id.map(|id| id.to_string()),
        });
        self.calls.answer("evaluate_promotion", arguments)
    }

    fn customer_data<'a>(&'a self, customer_id: &'a str) -> PortFuture<'a, CustomerData> {
        let arguments = json!({ "customer_id": customer_id });
        self.calls.answer("customer_data", arguments)
    }
}
