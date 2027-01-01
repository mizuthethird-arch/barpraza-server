use contracts::ports::PortFuture;
use contracts::ports::inventory::{InventoryPort, RecipeLine, StockItemView};

use super::{FakeCalls, not_built};

#[derive(Debug, Default)]
pub struct FakeInventory {
    pub calls: FakeCalls,
}

impl InventoryPort for FakeInventory {
    fn recipes(&self) -> PortFuture<'_, Vec<RecipeLine>> {
        not_built()
    }

    fn stock_items(&self) -> PortFuture<'_, Vec<StockItemView>> {
        not_built()
    }
}
