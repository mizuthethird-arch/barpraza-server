//! The contract of the modifiers of a dish and of the combos, from the menu to the kitchen ticket.

mod common;

use common::{
    accept, assert_answers, assert_closed, assert_has_all, assert_includes, assert_optional,
    assert_refused, assert_specified, assert_takes, assert_takes_from_path, at, item_at,
    items_sent, keys, load, operation, operation_named, schema_reference, sorted_texts, texts,
    ticket,
};
use contracts::openapi::Document;
use serde_json::{Value, json};

// T234 versions

#[test]
fn t234_versions_releases_contracts_0_85_0_with_catalog_ordering_and_hardware_one_minor_version_up()
{
    let rows = [
        ("catalog", "1.6.0"),
        ("ordering", "0.17.0"),
        ("hardware", "0.4.0"),
    ];
    for (service, version) in rows {
        assert_eq!(load(service).raw["info"]["version"], version, "{service}");
    }
    // Cargo takes this version from the Cargo.toml of the crate contracts.
    assert_eq!(env!("CARGO_PKG_VERSION"), "0.85.0");
}

// T234 catalog operations

#[test]
#[rustfmt::skip]
fn t234_catalog_operations_is_for_catalog_manage_and_answers_a() {
    let catalog = load("catalog");
    let rows: [(&str, &str, &str, &str, &[&str]); 5] = [
        ("/products/{id}/modifiers", "put", "putProductsByIdModifiers", "ModifierGroupsSet", &["200", "401", "403", "404", "422"]),
        ("/admin/modifier-groups", "get", "getAdminModifierGroups", "AdminModifierGroups", &["200", "401", "403"]),
        ("/bundles", "post", "postBundles", "Bundle", &["200", "401", "403", "422"]),
        ("/bundles/{id}", "put", "putBundlesById", "Bundle", &["200", "401", "403", "404", "422"]),
        ("/admin/bundles", "get", "getAdminBundles", "AdminBundles", &["200", "401", "403"]),
    ];
    for (path, method, id, answer, wanted) in rows {
        let operation = operation(&catalog, method, path);
        assert_specified(operation, id, "admin:catalog.manage", wanted);
        assert_answers(operation, &["200"], answer);
    }
}

#[test]
fn t234_catalog_operations_takes_a() {
    let catalog = load("catalog");
    let rows = [
        ("putProductsByIdModifiers", "ModifierGroupsWrite"),
        ("postBundles", "BundleWrite"),
        ("putBundlesById", "BundleWrite"),
    ];
    for (id, body) in rows {
        assert_takes(operation_named(&catalog, id), body);
    }
}

#[test]
fn t234_catalog_operations_takes_the_id_from_the_path() {
    let catalog = load("catalog");
    for id in ["putProductsByIdModifiers", "putBundlesById"] {
        assert_takes_from_path(operation_named(&catalog, id), "id", id);
    }
}

// T234 catalog schemas

/// No list on the way to a path may be null.
fn assert_lists_are_never_null(document: &Document, path: &str) {
    let ends = path.match_indices('.').map(|(end, _)| end);
    for end in ends.chain([path.len()]) {
        let found = at(document, &path[..end]);
        if found.get("items").is_some() {
            assert_eq!(found["type"], "array", "{}", &path[..end]);
        }
    }
}

#[test]
#[rustfmt::skip]
fn t234_catalog_schemas_requires() {
    let catalog = load("catalog");
    let rows: [(&str, &[&str]); 16] = [
        ("Modifier", &["id", "name", "price_delta_cents"]),
        ("ModifierGroup", &["id", "max_choices", "min_choices", "modifiers", "name"]),
        ("ModifierGroupsSet", &["groups", "id"]),
        ("ModifierGroupsWrite", &["groups"]),
        ("ModifierGroupsWrite.groups", &["max_choices", "min_choices", "modifiers", "name"]),
        ("ModifierGroupsWrite.groups.modifiers", &["name", "price_delta_cents"]),
        ("AdminModifierGroups", &["groups"]),
        ("AdminModifierGroups.groups", &["id", "max_choices", "min_choices", "modifiers", "name", "products"]),
        ("AdminModifierGroups.groups.products", &["id", "name"]),
        ("BundleWrite.courses", &["name", "options"]),
        ("BundleWrite.courses.options", &["price_delta_cents", "variant_id"]),
        ("Bundle", &["courses", "days", "description", "ends_at", "id", "is_active", "name", "price_cents", "starts_at"]),
        ("Bundle.courses.options", &["id", "name", "price_delta_cents", "variant_id"]),
        ("AdminBundles", &["bundles"]),
        ("MenuBundle", &["courses", "days", "description", "ends_at", "id", "name", "price_cents", "starts_at"]),
        ("MenuBundle.courses.options", &["allergens", "allergens_confirmed", "id", "is_available", "name", "price_delta_cents", "variant_id"]),
    ];
    for (path, wanted) in rows {
        assert_lists_are_never_null(&catalog, path);
        let found = item_at(&catalog, path);
        assert_eq!(sorted_texts(&found["required"]), wanted, "{path}");
    }
}

#[test]
fn t234_catalog_schemas_bundlewrite_needs_everything_but_the_description_and_is_active_which_is_true_by_default()
 {
    let catalog = load("catalog");
    assert_eq!(
        sorted_texts(&at(&catalog, "BundleWrite")["required"]),
        [
            "courses",
            "days",
            "ends_at",
            "name",
            "price_cents",
            "starts_at",
        ]
    );
    assert_eq!(at(&catalog, "BundleWrite.is_active")["default"], true);
    assert_eq!(
        at(&catalog, "BundleWrite.description")["type"],
        json!(["string", "null"])
    );
}

#[test]
fn t234_catalog_schemas_refuses_fields_it_does_not_know() {
    let catalog = load("catalog");
    for path in [
        "ModifierGroupsWrite",
        "ModifierGroupsWrite.groups",
        "ModifierGroupsWrite.groups.modifiers",
        "BundleWrite",
        "BundleWrite.courses",
        "BundleWrite.courses.options",
    ] {
        assert_lists_are_never_null(&catalog, path);
        assert_closed(item_at(&catalog, path), path);
    }
}

#[test]
#[rustfmt::skip]
fn t234_catalog_schemas_has_the_limits() {
    let catalog = load("catalog");
    let rows = [
        ("ModifierGroupsWrite.groups", json!({ "maxItems": 10 })),
        ("ModifierGroupsWrite.groups.name", json!({ "minLength": 1, "maxLength": 40 })),
        ("ModifierGroupsWrite.groups.min_choices", json!({ "type": "integer", "minimum": 0, "maximum": 10 })),
        ("ModifierGroupsWrite.groups.max_choices", json!({ "type": "integer", "minimum": 1, "maximum": 10 })),
        ("ModifierGroupsWrite.groups.modifiers", json!({ "minItems": 1, "maxItems": 20 })),
        ("ModifierGroupsWrite.groups.modifiers.name", json!({ "minLength": 1, "maxLength": 40 })),
        ("ModifierGroupsWrite.groups.modifiers.price_delta_cents", json!({ "type": "integer", "minimum": 0, "maximum": 100_000 })),
        ("BundleWrite.name", json!({ "minLength": 1, "maxLength": 80 })),
        ("BundleWrite.description", json!({ "maxLength": 500 })),
        ("BundleWrite.price_cents", json!({ "type": "integer", "minimum": 1, "maximum": 1_000_000 })),
        ("BundleWrite.days", json!({ "minItems": 1, "maxItems": 7, "uniqueItems": true })),
        ("BundleWrite.courses", json!({ "minItems": 1, "maxItems": 8 })),
        ("BundleWrite.courses.name", json!({ "minLength": 1, "maxLength": 40 })),
        ("BundleWrite.courses.options", json!({ "minItems": 1, "maxItems": 20 })),
        ("BundleWrite.courses.options.price_delta_cents", json!({ "type": "integer", "minimum": 0, "maximum": 100_000 })),
    ];
    for (path, limits) in rows {
        assert_lists_are_never_null(&catalog, path);
        assert_includes(at(&catalog, path), &limits, path);
    }
}

#[test]
fn t234_catalog_schemas_counts_the_days_of_a_bundle_from_1_monday_to_7_sunday() {
    let catalog = load("catalog");
    assert_lists_are_never_null(&catalog, "BundleWrite.days");
    assert_includes(
        item_at(&catalog, "BundleWrite.days"),
        &json!({ "type": "integer", "minimum": 1, "maximum": 7 }),
        "a day",
    );
}

#[test]
fn t234_catalog_schemas_puts_the_modifier_groups_on_every_dish_and_the_bundles_on_the_menu() {
    let catalog = load("catalog");
    let dish = texts(&at(&catalog, "MenuItem")["required"]);
    assert_has_all(&dish, &["modifier_groups"], "MenuItem");
    assert_eq!(
        sorted_texts(&at(&catalog, "Menu")["required"]),
        ["bundles", "categories"]
    );
    let rows = [
        ("MenuItem.modifier_groups", "MenuModifierGroup"),
        ("Menu.bundles", "MenuBundle"),
        ("MenuBundle.courses.options.allergens", "MenuAllergen"),
    ];
    for (path, item) in rows {
        let list = at(&catalog, path);
        assert_eq!(list["items"], schema_reference(item), "{path}");
    }
}

// T234 admin dish detail

#[test]
fn t234_admin_dish_detail_always_gives_the_modifier_groups_of_the_dish() {
    let catalog = load("catalog");
    let detail = texts(&at(&catalog, "ProductDetail")["required"]);
    assert_has_all(&detail, &["modifier_groups"], "ProductDetail");
    let groups = at(&catalog, "ProductDetail.modifier_groups");
    assert_eq!(groups["type"], "array");
    assert_eq!(groups["items"], schema_reference("ModifierGroup"));
}

// T234 ordering schemas

#[test]
fn t234_ordering_schemas_can_name_the_chosen_modifiers_by_id() {
    let ordering = load("ordering");
    for name in ["CartLine", "TicketLineInput"] {
        assert_optional(at(&ordering, name), "modifiers", name);
        let path = format!("{name}.modifiers");
        assert_includes(
            at(&ordering, &path),
            &json!({ "type": "array", "maxItems": 50, "uniqueItems": true }),
            &path,
        );
        assert_includes(
            item_at(&ordering, &path),
            &json!({ "type": "string", "maxLength": 36 }),
            &path,
        );
    }
}

#[test]
fn t234_ordering_schemas_takes_no_price_or_name_from_the_client() {
    let ordering = load("ordering");
    for name in ["CartLine", "TicketLineInput"] {
        let line = at(&ordering, name);
        assert_closed(line, name);
        assert_eq!(
            keys(&line["properties"]),
            ["modifiers", "note", "qty", "variant_id"],
            "{name}"
        );
    }
}

#[test]
fn t234_ordering_schemas_linemodifier_says_what_was_chosen_and_what_it_cost() {
    let ordering = load("ordering");
    assert_eq!(
        sorted_texts(&at(&ordering, "LineModifier")["required"]),
        ["group_name", "id", "name", "price_delta_cents"]
    );
}

#[test]
fn t234_ordering_schemas_always_carries_its_modifiers() {
    let ordering = load("ordering");
    for name in ["QuoteLine", "TicketLine", "ConsoleLine"] {
        let required = texts(&at(&ordering, name)["required"]);
        assert_has_all(&required, &["modifiers"], name);
        let modifiers = at(&ordering, &format!("{name}.modifiers"));
        assert_eq!(
            modifiers["items"],
            schema_reference("LineModifier"),
            "{name}"
        );
    }
}

#[test]
fn t234_ordering_schemas_a_repeated_line_can_be_dropped_because_its_modifiers_changed() {
    let ordering = load("ordering");
    assert_eq!(
        at(&ordering, "DroppedLine.reason")["enum"],
        json!(["archived", "sold_out", "modifiers_changed"])
    );
}

#[test]
fn t234_ordering_schemas_documents_the_refusals_of_modifiers_and_bundles() {
    let ordering = load("ordering");
    for id in [
        "postOrdersQuote",
        "postOrders",
        "postQrByTokenOrders",
        "postOrdersByIdItems",
    ] {
        let conflict = &operation_named(&ordering, id)["responses"]["409"];
        let description = conflict["description"].as_str().unwrap_or_default();
        for code in [
            "modifier_unavailable",
            "modifier_choices",
            "bundle_not_served",
        ] {
            assert!(description.contains(code), "{id}, {code}: {description}");
        }
    }
}

// T234 kitchen ticket

/// The event of a ticket whose line has these modifiers.
fn sent_with(modifiers: &Value) -> Value {
    let mut ticket = ticket();
    ticket["items"][0]["modifiers"] = modifiers.clone();
    items_sent(Some(ticket))
}

#[test]
fn t234_kitchen_ticket_order_items_sent_accepts_a_ticket_line_with() {
    let unchanged = items_sent(Some(ticket()));
    accept("order.items_sent", &unchanged, "without modifiers");
    for modifiers in [json!([]), json!(["Sin pimentón", "Extra de aceite"])] {
        let what = modifiers.to_string();
        accept("order.items_sent", &sent_with(&modifiers), &what);
    }
}

#[test]
fn t234_kitchen_ticket_order_items_sent_refuses_a_ticket_line_with() {
    for modifiers in [
        json!([1]),
        json!("Sin pimentón"),
        json!([{ "name": "Sin pimentón" }]),
    ] {
        let what = modifiers.to_string();
        assert_refused("order.items_sent", &sent_with(&modifiers), &what);
    }
}

#[test]
fn t234_kitchen_ticket_a_print_job_can_carry_the_names_of_the_modifiers() {
    let hardware = load("hardware");
    assert_lists_are_never_null(&hardware, "PrintTicket.items");
    let line = item_at(&hardware, "PrintTicket.items");
    assert_optional(line, "modifiers", "a line");
    assert_includes(
        at(&hardware, "PrintTicket.items.modifiers"),
        &json!({ "type": "array", "items": { "type": "string" } }),
        "the modifiers",
    );
}
