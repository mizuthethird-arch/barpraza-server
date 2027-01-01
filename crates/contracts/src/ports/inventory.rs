//! The calls to inventory.

use serde::{Deserialize, Serialize};

use super::PortFuture;

pub trait InventoryPort: Send + Sync {
    /// The recipe lines of every dish, by variant and item.
    fn recipes(&self) -> PortFuture<'_, Vec<RecipeLine>>;

    /// By name, without archived items.
    fn stock_items(&self) -> PortFuture<'_, Vec<StockItemView>>;
}

/// How much of an item goes into a dish.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeLine {}

/// An item of the stock with its supplier. Less than nothing can be on hand.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StockItemView {}
