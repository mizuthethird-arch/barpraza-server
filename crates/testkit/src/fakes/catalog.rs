use contracts::ports::PortFuture;
use contracts::ports::catalog::{CatalogPort, Dish, Locale, Menu};
use serde_json::json;

use super::FakeCalls;

#[derive(Debug, Default)]
pub struct FakeCatalog {
    pub calls: FakeCalls,
}

impl CatalogPort for FakeCatalog {
    fn menu<'a>(&'a self, locale: Locale, exclude_allergens: &'a [String]) -> PortFuture<'a, Menu> {
        let arguments = json!({ "locale": locale, "exclude_allergens": exclude_allergens });
        self.calls.answer("menu", arguments)
    }

    fn product<'a>(&'a self, product_id: &'a str) -> PortFuture<'a, Option<Dish>> {
        let arguments = json!({ "product_id": product_id });
        self.calls.answer("product", arguments)
    }

    fn write_description<'a>(
        &'a self,
        product_id: &'a str,
        locale: Locale,
        description: &'a str,
        staff_id: &'a str,
        staff_name: &'a str,
    ) -> PortFuture<'a, ()> {
        let arguments = json!({
            "product_id": product_id,
            "locale": locale,
            "description": description,
            "staff_id": staff_id,
            "staff_name": staff_name,
        });
        self.calls.answer("write_description", arguments)
    }

    fn cleanup_unconfirmed_photos(&self) -> PortFuture<'_, u64> {
        self.calls.answer("cleanup_unconfirmed_photos", json!({}))
    }
}
