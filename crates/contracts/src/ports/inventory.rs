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
pub struct RecipeLine {
    pub variant_id: String,
    pub stock_item_id: String,
    /// Thousandths of the unit of the item.
    pub quantity_milli: i64,
}

/// An item of the stock with its supplier. Less than nothing can be on hand.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StockItemView {
    pub id: String,
    pub name: String,
    /// `g`, `ml` or `unit`.
    pub unit: String,
    /// Thousandths of the unit.
    pub on_hand_milli: i64,
    /// False for an item that is never counted.
    pub tracking: bool,
    pub supplier: Option<SupplierView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SupplierView {
    pub id: String,
    pub name: String,
    pub email: Option<String>,
    pub phone: Option<String>,
}
