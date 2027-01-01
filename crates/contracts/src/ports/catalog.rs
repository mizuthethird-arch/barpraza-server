//! The calls to catalog.

use serde::{Deserialize, Serialize};

use super::PortFuture;

pub trait CatalogPort: Send + Sync {
    /// The menu without the dishes that have or may have one of these allergens.
    fn menu<'a>(&'a self, locale: Locale, exclude_allergens: &'a [String]) -> PortFuture<'a, Menu>;

    /// None for an unknown dish.
    fn product<'a>(&'a self, product_id: &'a str) -> PortFuture<'a, Option<Dish>>;

    /// `NotFound` or `Refused(validation_error)`.
    fn write_description<'a>(
        &'a self,
        product_id: &'a str,
        locale: Locale,
        description: &'a str,
        staff_id: &'a str,
        staff_name: &'a str,
    ) -> PortFuture<'a, ()>;

    /// Gives the number of deleted photos. `Refused(job_running)` while the same job runs.
    fn cleanup_unconfirmed_photos(&self) -> PortFuture<'_, u64>;
}

/// A language of the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Locale {
    Es,
    Gl,
    En,
    Pt,
}

/// What a guest can order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Menu {}

/// A dish of the menu, `MenuItem` in the document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dish {}
