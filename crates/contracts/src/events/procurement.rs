//! The data of the events that procurement publishes.
//! A field that the contract requires but that may be null is written as null.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CostSnapshotUpdated {
    pub variant_id: String,
    pub name: String,
    /// The price on the menu, VAT included.
    pub price_cents: i64,
    /// In basis points: 1000 is 10 %.
    pub vat_rate_bp: i64,
    /// Null when the dish has no recipe or an ingredient has no price.
    pub cost_cents: Option<i64>,
    /// False once the size left the menu.
    pub on_menu: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoodsReceived {
    pub po_id: String,
    pub po_number: i64,
    /// Who received the goods.
    pub staff_id: String,
    pub staff_name: String,
    pub lines: Vec<GoodsReceivedLine>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoodsReceivedLine {
    pub stock_item_id: String,
    pub quantity_milli: i64,
}
