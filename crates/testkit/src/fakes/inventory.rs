use contracts::ports::PortFuture;
use contracts::ports::inventory::{InventoryPort, RecipeLine, StockItemView};
use serde_json::json;

use super::FakeCalls;

#[derive(Debug, Default)]
pub struct FakeInventory {
    pub calls: FakeCalls,
}

impl InventoryPort for FakeInventory {
    fn recipes(&self) -> PortFuture<'_, Vec<RecipeLine>> {
        self.calls.answer("recipes", json!({}))
    }

    fn stock_items(&self) -> PortFuture<'_, Vec<StockItemView>> {
        self.calls.answer("stock_items", json!({}))
    }
}
