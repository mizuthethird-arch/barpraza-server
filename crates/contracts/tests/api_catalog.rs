//! The contract of the menu: its allergens, photos, translations and daily features.

mod common;

use common::{
    answer_schema, assert_access, assert_answers, assert_has_all, assert_no_skeleton, at, item_at,
    keys, load, operation_named, parameter, schema, statuses, texts,
};
use contracts::openapi::Document;
use serde_json::json;

const MANAGE: &str = "admin:catalog.manage";

fn assert_has_properties(document: &Document, name: &str, wanted: &[&str]) {
    assert_has_all(&keys(&schema(document, name)["properties"]), wanted, name);
}

// T235 versions

#[test]
fn t235_versions_releases_contracts_0_85_0_with_catalog_1_6_0() {
    let catalog = load("catalog");
    // Cargo takes this version from the Cargo.toml of the crate contracts.
    assert_eq!(env!("CARGO_PKG_VERSION"), "0.85.0");
    assert_eq!(catalog.raw["info"]["version"], "1.6.0");
}

// T235 allergens_confirmed on the public menu

#[test]
fn t235_allergens_confirmed_on_the_public_menu_always_says_whether_its_allergens_are_confirmed() {
    let catalog = load("catalog");
    assert_eq!(at(&catalog, "MenuBundle.courses")["type"], "array");
    let rows = [
        ("a dish", "MenuItem"),
        ("an option of a combo", "MenuBundle.courses.options"),
    ];
    for (what, path) in rows {
        let found = item_at(&catalog, path);
        assert_has_all(&texts(&found["required"]), &["allergens_confirmed"], what);
        let confirmed = &found["properties"]["allergens_confirmed"];
        assert_eq!(confirmed["type"], "boolean", "{what}");
    }
}

// catalog T102 allergens confirmed

#[test]
fn catalog_t102_allergens_confirmed_answers_409_when_a_public_dish_has_no_confirmed_allergens() {
    let catalog = load("catalog");
    for id in ["postProducts", "patchProductsById"] {
        assert_has_all(&statuses(operation_named(&catalog, id)), &["409"], id);
    }
}

#[test]
fn catalog_t102_allergens_confirmed_defines_the_conflict_response_with_the_allergens_unconfirmed_error()
 {
    let responses = &load("catalog").raw["components"]["responses"];
    assert_has_all(&keys(responses), &["Conflict"], "the responses");
}

#[test]
fn catalog_t102_allergens_confirmed_tells_the_owner_per_dish_whether_its_allergens_are_confirmed() {
    assert_has_properties(&load("catalog"), "Product", &["allergens_confirmed"]);
}

// catalog T103 to T105 media, translations and daily features

#[test]
fn catalog_t103_to_t105_media_translations_and_daily_features_takes_a_photo_of_at_most_8_mb() {
    let catalog = load("catalog");
    let bytes = &schema(&catalog, "MediaUploadRequest")["properties"]["bytes"];
    assert_eq!(bytes["maximum"], 8 * 1024 * 1024);
}

#[test]
fn catalog_t103_to_t105_media_translations_and_daily_features_asks_for_a_signed_upload_url_with_json_not_with()
 {
    let catalog = load("catalog");
    let upload = operation_named(&catalog, "postProductsByIdMedia");
    assert_eq!(
        keys(&upload["requestBody"]["content"]),
        ["application/json"]
    );
    assert_has_properties(&catalog, "MediaUpload", &["upload_url", "expires_at"]);
}

#[test]
fn catalog_t103_to_t105_media_translations_and_daily_features_confirms_an_upload_and_answers_404_for_an_unknown()
 {
    let catalog = load("catalog");
    let confirm = operation_named(&catalog, "postProductsByIdMediaByMediaIdConfirm");
    assert_access(confirm, MANAGE, "the confirmation");
    assert_has_all(&statuses(confirm), &["404"], "the confirmation");
}

#[test]
fn catalog_t103_to_t105_media_translations_and_daily_features_gives_a_photo_the_1200_px_and_the_400_px_address()
 {
    let catalog = load("catalog");
    assert_has_properties(&catalog, "Media", &["thumb_url"]);
    assert_has_properties(&catalog, "MenuItem", &["photo_thumb_url"]);
}

#[test]
fn catalog_t103_to_t105_media_translations_and_daily_features_lets_only_the_catalog_managers_upload_a_photo()
 {
    let catalog = load("catalog");
    for id in [
        "postProductsByIdMedia",
        "putTranslationsByEntityById",
        "putDailyFeatures",
        "getAdminDailyFeatures",
    ] {
        assert_access(operation_named(&catalog, id), MANAGE, id);
    }
}

#[test]
fn catalog_t103_to_t105_media_translations_and_daily_features_publishes_the_hoy_en_la_barra_menu_without_a()
 {
    let catalog = load("catalog");
    assert_access(operation_named(&catalog, "getMenuToday"), "pub", "today");
    let features = ["plato_del_dia", "temporada", "de_la_casa"];
    assert_has_properties(&catalog, "TodayMenu", &features);
}

#[test]
fn catalog_t103_to_t105_media_translations_and_daily_features_lets_the_public_ask_for_the_features_of_a_business()
 {
    let catalog = load("catalog");
    assert_takes_parameters(&catalog, "getMenuToday", &["locale", "date"]);
}

fn assert_takes_parameters(catalog: &Document, id: &str, wanted: &[&str]) {
    let operation = operation_named(catalog, id);
    for name in wanted {
        let found = parameter(operation, name);
        assert!(!found.is_null(), "{id} takes no {name}");
    }
}

#[test]
fn catalog_t103_to_t105_media_translations_and_daily_features_lists_the_14_allergens_in_spanish_and_galician_for()
 {
    let catalog = load("catalog");
    let list = operation_named(&catalog, "getAllergens");
    assert_access(list, "pub", "the allergens");
    assert_has_properties(&catalog, "Allergens", &["allergens"]);
}

#[test]
fn catalog_t103_to_t105_media_translations_and_daily_features_tells_the_dashboard_which_dishes_have_unconfirmed()
 {
    assert_has_properties(&load("catalog"), "AdminProduct", &["allergens_confirmed"]);
}

#[test]
fn catalog_t103_to_t105_media_translations_and_daily_features_translates_categories_products_variants_and_daily()
 {
    let catalog = load("catalog");
    let translate = operation_named(&catalog, "putTranslationsByEntityById");
    assert_eq!(
        parameter(translate, "entity")["schema"]["enum"],
        json!(["category", "product", "variant", "daily_feature"])
    );
}

#[test]
fn catalog_t103_to_t105_media_translations_and_daily_features_gives_every_menu_item_its_photo_address_or_null()
 {
    assert_has_properties(&load("catalog"), "MenuItem", &["photo_url"]);
}

#[test]
fn catalog_t103_to_t105_media_translations_and_daily_features_lists_the_id_and_the_order_of_each_category_for()
 {
    let catalog = load("catalog");
    assert_eq!(at(&catalog, "AdminProducts.categories")["type"], "array");
    let category = item_at(&catalog, "AdminProducts.categories");
    assert_has_all(&texts(&category["required"]), &["id", "sort"], "a category");
}

#[test]
fn catalog_t103_to_t105_media_translations_and_daily_features_gives_the_carta_form_every_field_of_one_dish_for()
 {
    let catalog = load("catalog");
    let detail = operation_named(&catalog, "getAdminProductsById");
    assert_access(detail, MANAGE, "the dish");
    assert_has_properties(&catalog, "ProductDetail", &["translations"]);
}

#[test]
fn catalog_t103_to_t105_media_translations_and_daily_features_bumps_the_catalog_version_because_the_contract()
 {
    assert_eq!(load("catalog").raw["info"]["version"], "1.6.0");
}

// catalog T101 operations

const ARCHIVE: &str = "postProductsByIdArchive";
const WRITES: [&str; 8] = [
    "postCategories",
    "patchCategoriesById",
    "postProducts",
    "patchProductsById",
    "putProductsByIdVariants",
    "putProductsByIdAllergens",
    "putProductsByIdPairings",
    ARCHIVE,
];

#[test]
fn catalog_t101_operations_has_a_response_body_contract_and_is_not_a_skeleton() {
    let catalog = load("catalog");
    for id in ["getMenu", "getProductsById"].iter().chain(&WRITES) {
        let operation = operation_named(&catalog, id);
        assert_no_skeleton(operation, id);
        let answer = answer_schema(operation, "200");
        assert!(!answer.is_null(), "{id} answers 200 without a schema");
    }
}

#[test]
fn catalog_t101_operations_declares_401_and_403_answers() {
    let catalog = load("catalog");
    for id in WRITES {
        let found = statuses(operation_named(&catalog, id));
        assert_has_all(&found, &["401", "403"], id);
    }
}

#[test]
fn catalog_t101_operations_declares_a_422_answer_for_a_body_it_refuses() {
    let catalog = load("catalog");
    for id in WRITES.iter().filter(|id| **id != ARCHIVE) {
        assert_has_all(&statuses(operation_named(&catalog, id)), &["422"], id);
    }
}

// catalog T101 menu gaps

#[test]
fn catalog_t101_menu_gaps_getmenu_filters_by_exclude_allergens() {
    assert_takes_parameters(
        &load("catalog"),
        "getMenu",
        &["locale", "exclude_allergens"],
    );
}

#[test]
fn catalog_t101_menu_gaps_getproductsbyid_answers_a_dish_with_its_allergens() {
    let catalog = load("catalog");
    let dish = operation_named(&catalog, "getProductsById");
    assert_answers(dish, &["200"], "MenuItem");
}

#[test]
fn catalog_t101_menu_gaps_pairings_allow_at_most_3_dishes() {
    let catalog = load("catalog");
    let pairings = schema(&catalog, "PairingsWrite");
    assert_eq!(pairings["properties"]["product_ids"]["maxItems"], 3);
}
