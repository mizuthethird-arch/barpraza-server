//! The contract of forecasts, drafts, margins and purchasing, with the jobs and exports of ops.

mod common;

use common::{
    accept, assert_access, assert_has_all, assert_refused, assert_routes_answer, event,
    fits_pattern, load, operation, schema, statuses,
};
use serde_json::{Value, json};

// The routes of forecasts, drafts, margins and purchasing

const CATALOG_MANAGE: &str = "admin:catalog.manage";
const CONTENT_MANAGE: &str = "admin:content.manage";
const PROCUREMENT_MANAGE: &str = "admin:procurement.manage";
const STOCK_ADJUST: &str = "admin:stock.adjust";
const REPORTS_VIEW: &str = "admin:reports.view";

#[rustfmt::skip]
const ROUTES: [[&str; 5]; 32] = [
    ["intel", "post", "/ai/drafts", CATALOG_MANAGE, "AiDraft"],
    ["intel", "post", "/ai/drafts/{id}/accept", CATALOG_MANAGE, "AiDraft"],
    ["intel", "get", "/ai/drafts", CATALOG_MANAGE, "AiDraftList"],
    ["intel", "post", "/ai/drafts/{id}/reject", CATALOG_MANAGE, "AiDraft"],
    ["intel", "get", "/forecast", REPORTS_VIEW, "DemandForecast"],
    ["intel", "post", "/forecast/recalculate", REPORTS_VIEW, "DemandForecast"],
    ["intel", "get", "/fixture-feeds", CONTENT_MANAGE, "FixtureFeeds"],
    ["intel", "put", "/fixture-feeds", CONTENT_MANAGE, "FixtureFeeds"],
    ["intel", "post", "/internal/jobs/weather-sync", "sys", "WeatherSyncRun"],
    ["intel", "post", "/internal/jobs/forecast", "sys", "ForecastRun"],
    ["procurement", "get", "/supplier-prices", PROCUREMENT_MANAGE, "SupplierPriceList"],
    ["procurement", "put", "/supplier-prices/{stockItemId}", PROCUREMENT_MANAGE, "SupplierPrice"],
    ["procurement", "get", "/purchase-orders", STOCK_ADJUST, "PurchaseOrderList"],
    ["procurement", "post", "/purchase-orders", PROCUREMENT_MANAGE, "PurchaseOrder"],
    ["procurement", "post", "/purchase-orders/{id}/send", PROCUREMENT_MANAGE, "PurchaseOrder"],
    ["procurement", "post", "/purchase-orders/{id}/receive", STOCK_ADJUST, "PurchaseOrder"],
    ["procurement", "get", "/supplier-invoices", PROCUREMENT_MANAGE, "SupplierInvoiceList"],
    ["procurement", "post", "/supplier-invoices", PROCUREMENT_MANAGE, "SupplierInvoiceUpload"],
    ["procurement", "get", "/supplier-invoices/{id}", PROCUREMENT_MANAGE, "SupplierInvoice"],
    ["procurement", "post", "/supplier-invoices/{id}/read", PROCUREMENT_MANAGE, "SupplierInvoice"],
    ["procurement", "post", "/supplier-invoices/{id}/confirm", PROCUREMENT_MANAGE, "SupplierInvoice"],
    ["procurement", "post", "/supplier-invoices/{id}/reject", PROCUREMENT_MANAGE, "SupplierInvoice"],
    ["procurement", "post", "/internal/jobs/cost-refresh", "sys", "CostRefreshRun"],
    ["reports", "get", "/reports/margins", REPORTS_VIEW, "Margins"],
    ["reports", "get", "/reports/forecast", REPORTS_VIEW, "Forecast"],
    ["reports", "get", "/internal/item-sales", "sys", "ItemSales"],
    ["inventory", "post", "/stock/lookup-barcode", STOCK_ADJUST, "StockItem"],
    ["inventory", "get", "/internal/recipes", "sys", "InternalRecipes"],
    ["inventory", "get", "/internal/stock-items", "sys", "InternalStockItems"],
    ["content", "post", "/internal/event-drafts", "sys", "EventDraft"],
    ["notify", "post", "/internal/messages", "sys", "MessageSent"],
    ["ops", "get", "/internal/feature-flags", "sys", "FeatureFlags"],
];

#[test]
fn the_routes_of_forecasts_drafts_margins_and_purchasing_is_for_and_answers() {
    assert_routes_answer(&ROUTES);
}

#[test]
fn the_routes_of_forecasts_drafts_margins_and_purchasing_writes_a_description_in_the_menu_without_a_body_in_the()
 {
    let catalog = load("catalog");
    let write = operation(&catalog, "put", "/internal/products/{id}/description");
    assert_eq!(write["x-access"], "sys");
    assert_eq!(statuses(write), ["204", "401", "403", "404", "422"]);
}

#[test]
fn the_routes_of_forecasts_drafts_margins_and_purchasing_needs_an_idempotency_key_on() {
    let procurement = load("procurement");
    for path in ["/purchase-orders", "/purchase-orders/{id}/receive"] {
        assert_eq!(
            operation(&procurement, "post", path)["parameters"][0],
            json!({ "$ref": "#/components/parameters/IdempotencyKey" }),
            "{path}"
        );
    }
}

#[test]
fn the_routes_of_forecasts_drafts_margins_and_purchasing_takes_photos_and_pdf_invoices_of_up_to_8_mb()
 {
    let procurement = load("procurement");
    let upload = &schema(&procurement, "SupplierInvoiceUploadInput")["properties"];
    assert_eq!(
        upload["content_type"]["enum"],
        json!(["image/jpeg", "image/png", "image/webp", "application/pdf"])
    );
    assert_eq!(upload["bytes"]["maximum"], 8_388_608);
}

#[test]
fn the_routes_of_forecasts_drafts_margins_and_purchasing_takes_as_a_barcode() {
    let inventory = load("inventory");
    let barcode = &schema(&inventory, "BarcodeLookup")["properties"]["barcode"];
    let rows = [
        ("96385074", true),
        ("036000291452", true),
        ("8410000000009", true),
        ("841000000000", true),
        ("123456789", false),
        ("84100000000a9", false),
    ];
    for (code, is_valid) in rows {
        assert_eq!(fits_pattern(barcode, code), is_valid, "{code}");
    }
}

#[test]
fn the_routes_of_forecasts_drafts_margins_and_purchasing_can_be() {
    let rows = [
        (
            "intel",
            "AiDraft",
            "/properties/status",
            json!(["draft", "accepted", "rejected"]),
        ),
        ("intel", "AiDraftTone", "", json!(["friendly", "formal"])),
        (
            "procurement",
            "SupplierInvoice",
            "/properties/status",
            json!(["draft", "confirmed", "rejected"]),
        ),
    ];
    for (service, name, place, values) in rows {
        let document = load(service);
        let found = schema(&document, name).pointer(place);
        let found = found.unwrap_or_else(|| panic!("{service}: {name} has no {place}"));
        assert_eq!(found["enum"], values, "{service}: {name}{place}");
    }
}

#[test]
fn the_routes_of_forecasts_drafts_margins_and_purchasing_keeps_the_old_body_of_the_followed_teams_valid()
 {
    assert_eq!(
        schema(&load("intel"), "FixtureFeedsInput")["required"],
        json!(["teams"])
    );
}

#[test]
fn the_routes_of_forecasts_drafts_margins_and_purchasing_releases_every_changed_contract_one_minor_version_up()
 {
    let rows = [
        ("intel", "0.3.0"),
        ("procurement", "0.3.0"),
        ("reports", "0.5.0"),
        ("inventory", "0.9.0"),
        ("content", "0.8.0"),
        ("catalog", "1.6.0"),
        ("notify", "0.8.0"),
        ("ops", "0.6.0"),
    ];
    for (service, version) in rows {
        assert_eq!(load(service).raw["info"]["version"], version, "{service}");
    }
}

// The events of forecasts, margins and purchasing

#[test]
fn the_events_of_forecasts_margins_and_purchasing_takes() {
    let forecast = json!({
        "day": "2026-12-24",
        "weather": { "rain_probability": 80, "temp_min_c": 7, "temp_max_c": 13 },
        "matches": ["Celta - Deportivo"],
        "items": [{ "variant_id": "v1", "name": "Pulpo", "qty": 12 }],
    });
    let mut without_weather = forecast.clone();
    without_weather["weather"] = Value::Null;
    let mut sold_zero_times = forecast.clone();
    sold_zero_times["items"] = json!([{ "variant_id": "v1", "name": "Pulpo", "qty": 0 }]);
    let rows = [
        ("a forecast with weather", forecast, true),
        ("a forecast without weather", without_weather, true),
        ("a dish sold zero times", sold_zero_times, false),
    ];
    assert_takes_data("forecast.updated", "intel", &rows);
}

#[test]
fn the_events_of_forecasts_margins_and_purchasing_takes_2() {
    let cost = json!({
        "variant_id": "v1",
        "name": "Pulpo",
        "price_cents": 1650,
        "vat_rate_bp": 1000,
        "cost_cents": 420,
        "on_menu": true,
    });
    let mut without_recipe = cost.clone();
    without_recipe["cost_cents"] = Value::Null;
    let mut negative = cost.clone();
    negative["cost_cents"] = json!(-1);
    let rows = [
        ("a cost", cost, true),
        ("a dish without a recipe", without_recipe, true),
        ("a negative cost", negative, false),
    ];
    assert_takes_data("cost.snapshot_updated", "procurement", &rows);
}

#[test]
fn the_events_of_forecasts_margins_and_purchasing_takes_3() {
    let goods = |lines: Value| {
        json!({
            "po_id": "p1",
            "po_number": 1,
            "staff_id": "s1",
            "staff_name": "Sabela",
            "lines": lines,
        })
    };
    let received = json!([{ "stock_item_id": "i1", "quantity_milli": 1000 }]);
    let nothing = json!([{ "stock_item_id": "i1", "quantity_milli": 0 }]);
    let rows = [
        ("a received line", goods(received), true),
        ("no lines", goods(json!([])), false),
        ("nothing received", goods(nothing), false),
    ];
    assert_takes_data("goods.received", "procurement", &rows);
}

#[test]
fn the_events_of_forecasts_margins_and_purchasing_names_the_dish_of_a_changed_recipe() {
    let data = json!({ "product_id": "p1" });
    let updated = event("recipe.updated", "inventory", &data);
    accept("recipe.updated", &updated, "the dish");
}

/// Each row says if the contract takes the data.
fn assert_takes_data(event_type: &str, producer: &str, rows: &[(&str, Value, bool)]) {
    for (what, data, is_valid) in rows {
        let event = event(event_type, producer, data);
        if *is_valid {
            accept(event_type, &event, what);
        } else {
            assert_refused(event_type, &event, what);
        }
    }
}

// stock.restored (T146)

#[test]
fn stock_restored_t146_lists_the_variants_that_can_be_made_again() {
    let data = json!({ "stock_item_id": "item-1", "variant_ids": ["var-1"] });
    let restored = event("stock.restored", "inventory", &data);
    let accepted = accept("stock.restored", &restored, "one variant");
    assert_eq!(accepted.data, data);
}

#[test]
fn stock_restored_t146_refuses_bad_data() {
    let rows = [
        json!({ "stock_item_id": "item-1", "variant_ids": "var-1" }),
        json!({ "stock_item_id": "item-1" }),
        json!({ "stock_item_id": "item-1", "variant_ids": [], "extra": 1 }),
    ];
    for data in rows {
        let restored = event("stock.restored", "inventory", &data);
        assert_refused("stock.restored", &restored, &data.to_string());
    }
}

#[test]
fn stock_restored_t146_only_inventory_publishes_it() {
    let data = json!({ "stock_item_id": "item-1", "variant_ids": [] });
    let restored = event("stock.restored", "ordering", &data);
    assert_refused("stock.restored", &restored, "published by ordering");
}

// Movement kinds of a sale (T146)

#[test]
fn movement_kinds_of_a_sale_t146_lists_sale_and_return_next_to_in_waste_and_count() {
    assert_eq!(
        schema(&load("inventory"), "StockMovementKind")["enum"],
        json!(["in", "waste", "count", "sale", "return"])
    );
}

// T036 close-business-day route

#[test]
fn t036_close_business_day_route_is_specified_for_services_only_with_an_optional_business_date() {
    let ops = load("ops");
    let close = operation(&ops, "post", "/internal/jobs/close-business-day");
    assert_access(close, "sys", "the close");
    assert!(close.get("requestBody").is_some(), "the close has no body");
}

#[test]
fn t036_close_business_day_route_answers_the_job_run_403_for_a_staff_cookie_and_409_while_another_runner_holds()
 {
    let ops = load("ops");
    let close = operation(&ops, "post", "/internal/jobs/close-business-day");
    assert_has_all(&statuses(close), &["200", "401", "403", "409"], "the close");
    schema(&ops, "JobRun");
    schema(&ops, "CloseBusinessDayRequest");
}

// T035 ops routes

#[test]
fn t035_ops_routes_is_specified_with_access() {
    let ops = load("ops");
    let rows = [
        ("/feature-flags", "get", "auth", "200"),
        ("/ops/exports", "post", "sys", "201"),
        ("/ops/exports/{id}", "get", "admin:reports.view", "200"),
        ("/share-links", "post", "admin:stock.manage", "201"),
        ("/share-links/{token}", "get", "pub", "200"),
    ];
    for (path, method, access, ok) in rows {
        let what = format!("{method} {path}");
        let operation = operation(&ops, method, path);
        assert_access(operation, access, &what);
        assert_has_all(&statuses(operation), &[ok], &what);
    }
}

#[test]
fn t035_ops_routes_answers_410_on_an_expired_share_link_and_404_on_an_unknown_export() {
    let ops = load("ops");
    for (path, status) in [
        ("/share-links/{token}", "410"),
        ("/ops/exports/{id}", "404"),
    ] {
        assert_has_all(&statuses(operation(&ops, "get", path)), &[status], path);
    }
}

#[test]
fn t035_ops_routes_describes_the_bodies() {
    let ops = load("ops");
    // `schema` stops the test when a name is missing.
    for name in [
        "FeatureFlag",
        "Export",
        "ExportRequest",
        "ShareLinkRequest",
        "ShareLink",
        "SharedRef",
    ] {
        schema(&ops, name);
    }
}
