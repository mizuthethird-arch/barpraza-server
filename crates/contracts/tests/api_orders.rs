//! The contract of the orders: console board, customer tracking, TV board, history and orders.

mod common;

use common::{
    Sample, answer_schema, assert_events_follow_the_contract, assert_has_all,
    assert_needs_idempotency_key, assert_no_skeleton, assert_structs_refuse_by_themselves, keys,
    load, operation, operation_named, parameter, parameters, schema, schema_reference,
    sorted_texts, statuses, texts,
};
use serde_json::json;

// ordering T116 console board

#[test]
fn ordering_t116_console_board_is_no_longer_a_skeleton_and_keeps_orders_view() {
    let ordering = load("ordering");
    let board = operation(&ordering, "get", "/console/orders");
    assert_no_skeleton(board, "the board");
    assert_eq!(board["x-access"], "admin:orders.view");
}

#[test]
fn ordering_t116_console_board_answers_the_board_with_an_etag_and_304_for_a_matching_if_none_match()
{
    let ordering = load("ordering");
    let board = operation(&ordering, "get", "/console/orders");
    assert_eq!(
        *answer_schema(board, "200"),
        schema_reference("ConsoleBoard")
    );
    assert_has_all(
        &keys(&board["responses"]["200"]["headers"]),
        &["ETag"],
        "200",
    );
    assert_has_all(&statuses(board), &["304"], "the board");
    assert_eq!(parameter(board, "If-None-Match")["in"], "header");
}

#[test]
fn ordering_t116_console_board_has_the_three_columns_and_cards_with_wait_time_and_late_flag() {
    let ordering = load("ordering");
    assert_eq!(
        schema(&ordering, "ConsoleBoard")["required"],
        json!(["business_date", "new", "preparing", "ready"])
    );
    let card = [
        "id",
        "number",
        "channel",
        "status",
        "pickup_at",
        "minutes_waiting",
        "late",
        "lines",
    ];
    let required = texts(&schema(&ordering, "ConsoleCard")["required"]);
    assert_has_all(&required, &card, "ConsoleCard");
}

// ordering T156 customer tracking

#[test]
fn ordering_t156_customer_tracking_get_me_orders_id_needs_a_customer_session_and_hides_other_orders_behind_404()
 {
    let ordering = load("ordering");
    let order = operation(&ordering, "get", "/me/orders/{id}");
    assert_eq!(order["x-access"], "auth");
    assert_eq!(order["operationId"], "getMeOrder");
    assert_eq!(statuses(order), ["200", "401", "404"]);
}

#[test]
fn ordering_t156_customer_tracking_the_tracking_stream_stays_public_and_answers_404_without_a_valid_cookie_or()
 {
    let ordering = load("ordering");
    let stream = operation(&ordering, "get", "/orders/{id}/events");
    assert_eq!(stream["x-access"], "pub");
    assert_has_all(&statuses(stream), &["404"], "the stream");
}

// ordering T233 TV board

#[test]
fn ordering_t233_tv_board_releases_contracts_0_85_0_with_the_versions_of_ordering_and_realtime() {
    let ordering = load("ordering");
    let realtime = load("realtime");
    // Cargo takes this version from the Cargo.toml of the crate contracts.
    assert_eq!(env!("CARGO_PKG_VERSION"), "0.85.0");
    assert_eq!(ordering.raw["info"]["version"], "0.17.0");
    assert_eq!(realtime.raw["info"]["version"], "0.2.0");
}

#[test]
fn ordering_t233_tv_board_is_no_longer_a_skeleton_and_keeps_its_name_and_access() {
    let ordering = load("ordering");
    let display = operation(&ordering, "get", "/display/ready");
    assert_no_skeleton(display, "the TV board");
    assert_eq!(display["x-access"], "auth");
    assert_eq!(display["operationId"], "getDisplayReady");
}

#[test]
fn ordering_t233_tv_board_answers_the_numbers_401_and_403() {
    let ordering = load("ordering");
    let display = operation(&ordering, "get", "/display/ready");
    assert_eq!(
        *answer_schema(display, "200"),
        schema_reference("DisplayReady")
    );
    assert_eq!(statuses(display), ["200", "401", "403"]);
}

#[test]
fn ordering_t233_tv_board_carries_two_lists_of_numbers_and_nothing_else() {
    let ordering = load("ordering");
    let numbers = schema(&ordering, "DisplayReady");
    assert_eq!(numbers["type"], "object");
    assert_eq!(numbers["additionalProperties"], false);
    assert_eq!(sorted_texts(&numbers["required"]), ["preparing", "ready"]);
    assert_eq!(keys(&numbers["properties"]), ["preparing", "ready"]);
}

#[test]
fn ordering_t233_tv_board_is_a_list_of_strings() {
    let ordering = load("ordering");
    for name in ["preparing", "ready"] {
        let list = &schema(&ordering, "DisplayReady")["properties"][name];
        assert_eq!(list["type"], "array", "{name}");
        assert_eq!(list["items"]["type"], "string", "{name}");
    }
}

// T127 GET /internal/orders/history

#[test]
fn t127_get_internal_orders_history_is_for_services_only_and_pages_by_cursor() {
    let ordering = load("ordering");
    let history = operation(&ordering, "get", "/internal/orders/history");
    assert_eq!(history["x-access"], "sys");
    let mut parameters = parameters(history);
    parameters.sort();
    assert_eq!(parameters, ["query:after", "query:limit"]);
    assert_eq!(parameter(history, "limit")["schema"]["maximum"], 500);
}

#[test]
fn t127_get_internal_orders_history_answers_a_page_of_orders_with_their_lines() {
    let ordering = load("ordering");
    let history = operation(&ordering, "get", "/internal/orders/history");
    assert_eq!(
        answer_schema(history, "200")["$ref"],
        "#/components/schemas/OrderHistoryPage"
    );
    let page = &schema(&ordering, "OrderHistoryPage")["properties"];
    assert_eq!(keys(page), ["next_cursor", "orders"]);
    assert_eq!(
        page["orders"]["items"]["$ref"],
        "#/components/schemas/OrderHistoryEntry"
    );
    let entry = schema(&ordering, "OrderHistoryEntry");
    assert_eq!(
        keys(&entry["properties"]),
        [
            "business_date",
            "channel",
            "items",
            "number",
            "order_id",
            "pickup_at",
            "placed_at",
            "ready_at",
            "status",
            "total_cents",
            "venue_id",
        ]
    );
    assert_eq!(entry["additionalProperties"], false);
}

#[test]
fn t127_get_internal_orders_history_refuses_a_staff_cookie_and_a_missing_token() {
    let ordering = load("ordering");
    let history = operation(&ordering, "get", "/internal/orders/history");
    assert_has_all(&statuses(history), &["401", "403"], "the history");
}

// ordering T110 operations

#[test]
fn ordering_t110_operations_answers_with_a_body_and_keeps_access() {
    let ordering = load("ordering");
    let rows = [
        ("postOrdersQuote", "200", "pub"),
        ("postOrders", "201", "pub"),
        ("getOrdersById", "200", "pub"),
        ("postOrdersByIdStatus", "200", "admin:console.status"),
        ("postOrdersByIdCancel", "200", "admin:orders.cancel"),
    ];
    for (id, status, access) in rows {
        let operation = operation_named(&ordering, id);
        assert_no_skeleton(operation, id);
        assert_eq!(operation["x-access"], access, "{id}");
        assert!(
            !answer_schema(operation, status).is_null(),
            "{id} answers {status} without a body"
        );
    }
}

#[test]
fn ordering_t110_operations_declares_the_409_refusals_and_a_400() {
    let ordering = load("ordering");
    for id in ["postOrdersQuote", "postOrders"] {
        let operation = operation_named(&ordering, id);
        assert_has_all(&statuses(operation), &["400", "409"], id);
    }
}

#[test]
fn ordering_t110_operations_postorders_needs_an_idempotency_key_and_is_rate_limited() {
    let ordering = load("ordering");
    let operation = operation_named(&ordering, "postOrders");
    assert_needs_idempotency_key(operation, "postOrders");
    assert_has_all(&statuses(operation), &["429"], "postOrders");
}

#[test]
fn ordering_t110_operations_declares_401_403_404_and_409() {
    let ordering = load("ordering");
    for id in ["postOrdersByIdStatus", "postOrdersByIdCancel"] {
        let operation = operation_named(&ordering, id);
        assert_has_all(&statuses(operation), &["401", "403", "404", "409"], id);
    }
}

#[test]
fn ordering_t110_operations_getordersbyid_answers_404_for_a_wrong_token() {
    let ordering = load("ordering");
    let operation = operation_named(&ordering, "getOrdersById");
    assert_has_all(&statuses(operation), &["404"], "getOrdersById");
}

#[test]
fn ordering_t110_operations_declares_the_order_schemas() {
    let ordering = load("ordering");
    assert_has_all(
        &keys(&ordering.raw["components"]["schemas"]),
        &["CartLine", "OrderQuote", "PlacedOrder", "OrderDetail"],
        "the schemas",
    );
}

#[test]
fn ordering_t110_operations_lists_every_field_of_a_placed_order_in_one_strict_schema_so_a_validator_accepts_it()
 {
    let ordering = load("ordering");
    let placed = schema(&ordering, "PlacedOrder");
    assert_eq!(placed.get("allOf"), None);

    let mut expected = keys(&schema(&ordering, "OrderDetail")["properties"]);
    expected.push("tracking_token");
    expected.sort_unstable();
    assert_eq!(keys(&placed["properties"]), expected);
}

#[test]
fn ordering_t110_operations_gives_every_public_menu_variant_its_id_so_a_cart_can_name_it() {
    let catalog = load("catalog");
    let variants = &schema(&catalog, "MenuItem")["properties"]["variants"];
    assert_has_all(&texts(&variants["items"]["required"]), &["id"], "a variant");
}

// The events of the orders

#[test]
fn order_events_follow_the_contract() {
    assert_events_follow_the_contract(&order_events());
}

#[test]
fn order_events_have_structs_that_refuse_by_themselves() {
    assert_structs_refuse_by_themselves(
        "order_events_have_structs_that_refuse_by_themselves",
        &order_events(),
    );
}

fn order_events() -> [Sample; 4] {
    [
        Sample {
            event_type: "order.created",
            producer: "ordering",
            data: json!({
                "order_id": "ord-1",
                "number": 12,
                "channel": "pwa",
                "total_cents": 1250,
                "pickup_at": "2026-12-21T12:30:00.000Z",
                "customer_email": "ana@example.com",
                "customer_id": "cust-1",
                "customer_name": "Ana",
                "tracking_token_hash": "0123456789abcdef".repeat(4),
                "promotion_id": "promo-1",
                "discount_cents": 100,
                "customer_phone": "+34600000000",
                "items": [{ "variant_id": "var-1", "name": "Tortilla", "qty": 2 }],
                "locale": "gl",
            }),
            optional: &[
                "/data/customer_email",
                "/data/customer_id",
                "/data/customer_name",
                "/data/tracking_token_hash",
                "/data/promotion_id",
                "/data/discount_cents",
                "/data/customer_phone",
                "/data/items",
                "/data/locale",
            ],
            nullable: &[
                "/data/customer_email",
                "/data/customer_id",
                "/data/customer_name",
                "/data/promotion_id",
                "/data/customer_phone",
            ],
            not_negative: &["/data/discount_cents", "/data/items/0/qty"],
        },
        Sample {
            event_type: "order.status_changed",
            producer: "ordering",
            data: json!({
                "order_id": "ord-1",
                "from": "new",
                "to": "preparing",
                "actor_kind": "staff",
            }),
            optional: &[],
            nullable: &[],
            not_negative: &[],
        },
        Sample {
            event_type: "order.cancelled",
            producer: "ordering",
            data: json!({
                "order_id": "ord-1",
                "reason": "sold out",
                "cancelled_by": "staff-1",
            }),
            optional: &[],
            nullable: &["/data/reason", "/data/cancelled_by"],
            not_negative: &[],
        },
        Sample {
            event_type: "order.collected",
            producer: "ordering",
            data: json!({
                "order_id": "ord-1",
                "customer_id": "cust-1",
                "total_cents": 1250,
                "vat_lines": [{ "vat_rate_bp": 1000, "total_cents": 1250 }],
            }),
            optional: &["/data/vat_lines"],
            nullable: &["/data/customer_id"],
            not_negative: &["/data/vat_lines/0/vat_rate_bp"],
        },
    ]
}
