//! The calls to catalog.

use serde::{Deserialize, Serialize};

use super::PortFuture;

pub trait CatalogPort: Send + Sync {
    /// What the public menu shows, without the dishes and options that have or may have one of these
    /// allergens. A dish whose group keeps too few options goes too. An empty list leaves all.
    /// `Refused(validation_error)` for a code that is no allergen.
    fn menu<'a>(&'a self, locale: Locale, exclude_allergens: &'a [String]) -> PortFuture<'a, Menu>;

    /// None for an unknown dish, and for one that the public menu does not show.
    fn product<'a>(&'a self, product_id: &'a str) -> PortFuture<'a, Option<Dish>>;

    /// Replaces the text, so twice does no harm. `Es` is the text of the dish itself, the others are
    /// translations. `NotFound` for an unknown dish, or `Refused(validation_error)`.
    fn write_description<'a>(
        &'a self,
        product_id: &'a str,
        locale: Locale,
        description: &'a str,
        staff_id: &'a str,
        staff_name: &'a str,
    ) -> PortFuture<'a, ()>;

    /// Gives the number of photos that this run deleted. Twice does no harm.
    /// `Refused(job_running)` while the same job runs.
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
