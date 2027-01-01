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
pub struct Menu {
    pub categories: Vec<MenuCategory>,
    pub bundles: Vec<Bundle>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MenuCategory {
    pub slug: String,
    pub name: String,
    pub items: Vec<Dish>,
}

/// A dish of the menu, `MenuItem` in the document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dish {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub badge: Option<String>,
    pub photo_url: Option<String>,
    pub photo_thumb_url: Option<String>,
    pub variants: Vec<Variant>,
    pub prices_cents: Vec<i64>,
    pub is_available: bool,
    pub sold_out_reason: Option<String>,
    pub allergens: Vec<Allergen>,
    /// While it is false the list of allergens may be incomplete.
    pub allergens_confirmed: bool,
    pub pairs_with: Vec<String>,
    pub modifier_groups: Vec<ModifierGroup>,
}

/// A size of a dish.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variant {
    pub id: String,
    pub name: String,
    pub price_cents: i64,
    /// In basis points: 1000 is 10 %.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vat_rate_bp: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offers: Option<Vec<PriceOffer>>,
}

/// Another price at some times of the week.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PriceOffer {
    pub price_cents: i64,
    /// 1 is Monday and 7 is Sunday.
    pub days: Vec<i64>,
    pub starts_at: String,
    pub ends_at: String,
    pub channels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Allergen {
    pub code: String,
    pub name: String,
    pub may_contain: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModifierGroup {
    pub id: String,
    pub name: String,
    pub min_choices: i64,
    pub max_choices: i64,
    pub modifiers: Vec<Modifier>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Modifier {
    pub id: String,
    pub name: String,
    pub price_delta_cents: i64,
    pub allergens: Vec<Allergen>,
    pub allergens_confirmed: bool,
}

/// A set menu.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bundle {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub price_cents: i64,
    /// 1 is Monday and 7 is Sunday.
    pub days: Vec<i64>,
    pub starts_at: String,
    pub ends_at: String,
    /// None for no limit.
    pub starts_on: Option<String>,
    /// The last day, included. None for no limit.
    pub ends_on: Option<String>,
    pub courses: Vec<Course>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Course {
    pub name: String,
    pub options: Vec<CourseOption>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CourseOption {
    pub id: String,
    pub variant_id: String,
    pub name: String,
    pub price_delta_cents: i64,
    pub is_available: bool,
    pub allergens: Vec<Allergen>,
    pub allergens_confirmed: bool,
}
