use contracts::ports::PortFuture;
use contracts::ports::catalog::{CatalogPort, Dish, Locale, Menu};

use super::{FakeCalls, not_built};

#[derive(Debug, Default)]
pub struct FakeCatalog {
    pub calls: FakeCalls,
}

impl CatalogPort for FakeCatalog {
    fn menu<'a>(
        &'a self,
        _locale: Locale,
        _exclude_allergens: &'a [String],
    ) -> PortFuture<'a, Menu> {
        not_built()
    }

    fn product<'a>(&'a self, _product_id: &'a str) -> PortFuture<'a, Option<Dish>> {
        not_built()
    }

    fn write_description<'a>(
        &'a self,
        _product_id: &'a str,
        _locale: Locale,
        _description: &'a str,
        _staff_id: &'a str,
        _staff_name: &'a str,
    ) -> PortFuture<'a, ()> {
        not_built()
    }

    fn cleanup_unconfirmed_photos(&self) -> PortFuture<'_, u64> {
        not_built()
    }
}
