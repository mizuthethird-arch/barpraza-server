//! The contract of the bar and its prices: price rules, VAT, opening hours and public status.

mod common;

use common::{
    accept, answer_schema, assert_has_all, assert_no_skeleton, assert_refused, event, fits_pattern,
    keys, load, operation, schema, schema_reference, statuses, texts,
};
use serde_json::{Value, json};

// T262 price rules

#[test]
fn t262_price_rules_is_for_catalog_manage_and_answers() {
    let catalog = load("catalog");
    let rows = [
        (
            "/price-rules",
            "post",
            "postPriceRules",
            "PriceRule",
            vec!["200", "401", "403", "422"],
        ),
        (
            "/price-rules/{id}",
            "put",
            "putPriceRulesById",
            "PriceRule",
            vec!["200", "401", "403", "404", "422"],
        ),
        (
            "/admin/price-rules",
            "get",
            "getAdminPriceRules",
            "AdminPriceRules",
            vec!["200", "401", "403"],
        ),
    ];
    for (path, method, id, answer, wanted) in rows {
        let operation = operation(&catalog, method, path);
        assert_eq!(operation["operationId"], id);
        assert_eq!(operation["x-access"], "admin:catalog.manage", "{id}");
        assert_no_skeleton(operation, id);
        assert_eq!(
            *answer_schema(operation, "200"),
            schema_reference(answer),
            "{id}"
        );
        assert_eq!(statuses(operation), wanted, "{id}");
    }
}

#[test]
fn t262_price_rules_refuses_unknown_fields_and_offers_three_kinds_four_scopes_and_the_four_channels()
 {
    let catalog = load("catalog");
    let rule = schema(&catalog, "PriceRuleWrite");
    assert_eq!(rule["additionalProperties"], false);
    let fields = &rule["properties"];
    assert_eq!(
        fields["kind"]["enum"],
        json!(["percent", "amount", "fixed"])
    );
    assert_eq!(
        fields["scope"]["enum"],
        json!(["all", "category", "product", "variant"])
    );
    assert_eq!(
        fields["channels"]["items"]["enum"],
        json!(["app", "bar", "table", "phone"])
    );
    let required = texts(&schema(&catalog, "PriceRule")["required"]);
    assert_has_all(&required, &["target_name"], "PriceRule");
}

#[test]
fn t262_price_rules_takes_as_the_end_of_a_window() {
    let catalog = load("catalog");
    let end = &schema(&catalog, "PriceRuleWrite")["properties"]["ends_at"];
    let rows = [
        ("24:00", true),
        ("23:59", true),
        ("24:01", false),
        ("25:00", false),
    ];
    for (time, is_valid) in rows {
        assert_eq!(fits_pattern(end, time), is_valid, "{time}");
    }
}

#[test]
fn t262_price_rules_puts_the_offers_on_each_size_of_the_menu() {
    let catalog = load("catalog");
    let variant = &schema(&catalog, "MenuItem")["properties"]["variants"]["items"];
    assert_eq!(
        variant["properties"]["offers"]["items"],
        schema_reference("PriceOffer")
    );
    assert_eq!(
        schema(&catalog, "PriceOffer")["required"],
        json!(["price_cents", "days", "starts_at", "ends_at", "channels"])
    );
}

// The public opening hours

#[test]
fn the_public_opening_hours_is_a_public_read() {
    let venue = load("venue");
    let hours = operation(&venue, "get", "/venue/public-hours");
    assert_eq!(hours["x-access"], "pub");
    assert_eq!(
        *answer_schema(hours, "200"),
        schema_reference("PublicVenueHours")
    );
}

#[test]
fn the_public_opening_hours_never_carries_the_id_or_the_note_of_a_closure() {
    let venue = load("venue");
    let hours = schema(&venue, "PublicVenueHours");
    assert_eq!(hours["additionalProperties"], false);
    let closure = &hours["properties"]["closures"]["items"];
    assert_eq!(closure["additionalProperties"], false);
    assert_eq!(
        keys(&closure["properties"]),
        ["closed_all_day", "closes_at", "date", "opens_at"]
    );
}

// T221 VAT rates

#[test]
fn t221_vat_rates_a_variant_is_sold_at_10_or_21() {
    let catalog = load("catalog");
    assert_eq!(schema(&catalog, "VatRate")["enum"], json!([1000, 2100]));
}

#[test]
fn t221_vat_rates_order_collected_takes_the_total_by_vat_rate_and_may_leave_it_out() {
    let lines = json!([
        { "vat_rate_bp": 1000, "total_cents": 1100 },
        { "vat_rate_bp": 2100, "total_cents": 400 },
    ]);
    let with_lines = accept(
        "order.collected",
        &order_collected(Some(&lines)),
        "with VAT lines",
    );
    assert_eq!(with_lines.data["vat_lines"], lines);

    let without_lines = accept(
        "order.collected",
        &order_collected(None),
        "without VAT lines",
    );
    assert_eq!(without_lines.data.get("vat_lines"), None);
}

#[test]
fn t221_vat_rates_refuses_a_negative_rate_and_an_unknown_field_in_a_line() {
    let rows = [
        json!({ "vat_rate_bp": -1, "total_cents": 1 }),
        json!({ "vat_rate_bp": 1000, "total_cents": 1, "name": "x" }),
    ];
    for line in rows {
        let event = order_collected(Some(&json!([line])));
        assert_refused("order.collected", &event, &line.to_string());
    }
}

fn order_collected(vat_lines: Option<&Value>) -> Value {
    let mut data = json!({ "order_id": "o1", "customer_id": null, "total_cents": 1500 });
    if let Some(lines) = vat_lines {
        data["vat_lines"] = lines.clone();
    }
    event("order.collected", "ordering", &data)
}

// venue T225 online payment

#[test]
fn venue_t225_online_payment_lets_the_owner_turn_on_online_payment() {
    let venue = load("venue");
    let settings = operation(&venue, "patch", "/venue/settings");
    let statuses = statuses(settings);
    assert!(!statuses.contains(&"409"), "409 is in {statuses:?}");
}

#[test]
fn venue_t225_online_payment_tells_the_public_site_whether_checkout_offers_pay_now() {
    let venue = load("venue");
    let status = schema(&venue, "PublicVenueStatus");
    assert_eq!(
        status["properties"]["online_payment_enabled"]["type"],
        "boolean"
    );
    assert_eq!(venue.raw["info"]["version"], "0.10.0");
}

// venue T154 public status

#[test]
fn venue_t154_public_status_get_venue_public_status_is_open_to_everyone_and_never_cached_for_long()
{
    let venue = load("venue");
    let status = operation(&venue, "get", "/venue/public-status");
    assert_eq!(status["x-access"], "pub");
    assert_has_all(&statuses(status), &["200"], "the public status");
}

#[test]
fn venue_t154_public_status_answers_only_what_a_customer_needs_no_staff_names() {
    let venue = load("venue");
    let status = schema(&venue, "PublicVenueStatus");
    assert_eq!(status["additionalProperties"], false);
    assert_eq!(
        status["required"],
        json!([
            "accepting_orders",
            "paused_until",
            "open_now",
            "closes_at",
            "opens_at",
            "demo_mode",
            "closed_reason",
            "online_payment_enabled",
        ])
    );
}
