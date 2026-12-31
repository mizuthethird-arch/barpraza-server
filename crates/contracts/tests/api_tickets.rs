//! The contract of the tickets: staff tickets, the total of an order and the tracking of an order.

mod common;

use common::{
    Sample, answer_schema, assert_events_follow_the_contract, assert_has_all,
    assert_needs_idempotency_key, assert_no_skeleton, assert_structs_refuse_by_themselves, keys,
    load, operation, operation_named, parameters, schema, schema_reference, sorted_texts, statuses,
    texts,
};
use serde_json::json;

// ordering T115 staff tickets

#[test]
fn ordering_t115_staff_tickets_is_no_longer_a_skeleton_keeps_access_and_answers_with_a_ticket() {
    let ordering = load("ordering");
    let take = "admin:orders.take";
    let rows = [
        ("postStaffOrders", take, "201"),
        ("postOrdersByIdItems", take, "201"),
        ("patchOrdersByIdItemsByItemId", take, "200"),
        ("deleteOrdersByIdItemsByItemId", take, "200"),
        ("postOrdersByIdSendToKitchen", take, "200"),
        (
            "postOrdersByIdItemsByItemIdServed",
            "admin:console.status",
            "200",
        ),
    ];
    for (id, access, status) in rows {
        let operation = operation_named(&ordering, id);
        assert_no_skeleton(operation, id);
        assert_eq!(operation["x-access"], access, "{id}");
        assert_eq!(
            *answer_schema(operation, status),
            schema_reference("Ticket"),
            "{id} {status}"
        );
    }
}

#[test]
fn ordering_t115_staff_tickets_getstafforders_lists_the_open_tickets_of_the_business_date_as_tickets()
 {
    let ordering = load("ordering");
    let operation = operation_named(&ordering, "getStaffOrders");
    assert_eq!(operation["x-access"], "admin:orders.take");
    assert_eq!(
        *answer_schema(operation, "200"),
        schema_reference("TicketList")
    );
    assert_has_all(&statuses(operation), &["401", "403"], "getStaffOrders");
    assert_eq!(
        schema(&ordering, "TicketList")["required"],
        json!(["tickets"])
    );
}

#[test]
fn ordering_t115_staff_tickets_needs_an_idempotency_key() {
    let ordering = load("ordering");
    for id in ["postStaffOrders", "postOrdersByIdItems"] {
        assert_needs_idempotency_key(operation_named(&ordering, id), id);
    }
}

#[test]
fn ordering_t115_staff_tickets_documents_its_refusals() {
    let ordering = load("ordering");
    let rows = [
        ("patchOrdersByIdItemsByItemId", "409"),
        ("deleteOrdersByIdItemsByItemId", "409"),
        ("postOrdersByIdSendToKitchen", "409"),
        ("postOrdersByIdItemsByItemIdServed", "409"),
        ("postOrdersByIdItems", "409"),
    ];
    for (id, status) in rows {
        let operation = operation_named(&ordering, id);
        assert_has_all(&statuses(operation), &[status], id);
    }
}

#[test]
fn ordering_t115_staff_tickets_a_ticket_line_carries_its_version_and_kitchen_stamps() {
    let ordering = load("ordering");
    assert_has_all(
        &texts(&schema(&ordering, "TicketLine")["required"]),
        &["id", "version", "sent_at", "served_at", "voided_at"],
        "TicketLine",
    );
}

// T130 GET /internal/orders/{id}/total

#[test]
fn t130_get_internal_orders_id_total_is_for_services_only_and_takes_the_order_id_in_the_path() {
    let ordering = load("ordering");
    let total = operation(&ordering, "get", "/internal/orders/{id}/total");
    assert_eq!(total["operationId"], "getInternalOrdersByIdTotal");
    assert_eq!(total["x-access"], "sys");
    assert_eq!(parameters(total), ["path:id"]);
}

#[test]
fn t130_get_internal_orders_id_total_answers_the_venue_the_total_and_the_lines_of_the_order() {
    let ordering = load("ordering");
    let total = operation(&ordering, "get", "/internal/orders/{id}/total");
    assert_eq!(
        answer_schema(total, "200")["$ref"],
        "#/components/schemas/OrderTotal"
    );
    let fields = [
        "items",
        "number",
        "order_id",
        "status",
        "total_cents",
        "venue_id",
    ];
    let body = schema(&ordering, "OrderTotal");
    assert_eq!(keys(&body["properties"]), fields);
    assert_eq!(sorted_texts(&body["required"]), fields);
    assert_eq!(body["additionalProperties"], false);
}

#[test]
fn t130_get_internal_orders_id_total_refuses_a_missing_token_a_wrong_scope_and_an_unknown_order() {
    let ordering = load("ordering");
    let total = operation(&ordering, "get", "/internal/orders/{id}/total");
    assert_has_all(&statuses(total), &["401", "403", "404"], "the total");
}

// ordering T114 tracking operations

#[test]
fn ordering_t114_tracking_operations_answers_200_with_a_json_body_and_keeps_access() {
    let ordering = load("ordering");
    let rows = [
        ("getOrdersByIdTimeline", "admin:orders.view"),
        ("getMeOrders", "auth"),
        ("postMeOrdersByIdRepeat", "auth"),
    ];
    for (id, access) in rows {
        let operation = operation_named(&ordering, id);
        assert_no_skeleton(operation, id);
        assert_eq!(operation["x-access"], access, "{id}");
        assert!(
            !answer_schema(operation, "200").is_null(),
            "{id} answers 200 without a JSON body"
        );
    }
}

#[test]
fn ordering_t114_tracking_operations_getordersbyidevents_streams_text_event_stream_and_refuses_with_404_and_429()
 {
    let ordering = load("ordering");
    let stream = operation_named(&ordering, "getOrdersByIdEvents");
    assert_no_skeleton(stream, "the stream");
    let content = &stream["responses"]["200"]["content"];
    assert_has_all(&keys(content), &["text/event-stream"], "the stream");
    assert_has_all(&statuses(stream), &["404", "429"], "the stream");
}

#[test]
fn ordering_t114_tracking_operations_postorders_sets_the_tracking_cookie_the_stream_reads() {
    let ordering = load("ordering");
    let answer = &operation_named(&ordering, "postOrders")["responses"]["201"];
    assert_has_all(&keys(&answer["headers"]), &["Set-Cookie"], "postOrders 201");
}

#[test]
fn ordering_t114_tracking_operations_answers_404_for_an_order_that_is_not_yours() {
    let ordering = load("ordering");
    for id in ["getOrdersByIdTimeline", "postMeOrdersByIdRepeat"] {
        let operation = operation_named(&ordering, id);
        assert_has_all(&statuses(operation), &["404"], id);
    }
}

#[test]
fn ordering_t114_tracking_operations_declares_the_tracking_schemas() {
    let ordering = load("ordering");
    assert_has_all(
        &keys(&ordering.raw["components"]["schemas"]),
        &[
            "StatusMessage",
            "TimelineEntry",
            "OrderTimeline",
            "MyOrders",
            "RepeatCart",
            "DroppedLine",
        ],
        "the schemas",
    );
}

#[test]
fn ordering_t114_tracking_operations_a_dropped_line_says_why_it_was_dropped() {
    let ordering = load("ordering");
    assert_eq!(
        schema(&ordering, "DroppedLine")["properties"]["reason"]["enum"],
        json!(["archived", "sold_out", "modifiers_changed"])
    );
}

// The events of the tickets

#[test]
fn ticket_events_follow_the_contract() {
    assert_events_follow_the_contract(&ticket_events());
}

#[test]
fn ticket_events_have_structs_that_refuse_by_themselves() {
    assert_structs_refuse_by_themselves(
        "ticket_events_have_structs_that_refuse_by_themselves",
        &ticket_events(),
    );
}

fn ticket_events() -> [Sample; 2] {
    [
        Sample {
            event_type: "order.items_sent",
            producer: "ordering",
            data: json!({
                "order_id": "ord-1",
                "item_ids": ["item-1"],
                "station": "kitchen",
                "ticket": {
                    "number": "12",
                    "channel": "table",
                    "table_label": "T4",
                    "items": [{
                        "product_id": "prod-1",
                        "id": "item-1",
                        "name": "Tortilla",
                        "qty": 2,
                        "note": "no onion",
                        "modifiers": ["with bread"],
                    }],
                },
            }),
            optional: &[
                "/data/ticket",
                "/data/ticket/items/0/product_id",
                "/data/ticket/items/0/modifiers",
            ],
            nullable: &["/data/ticket/table_label", "/data/ticket/items/0/note"],
            not_negative: &["/data/ticket/items/0/qty"],
        },
        Sample {
            event_type: "table.called",
            producer: "ordering",
            data: json!({ "table_id": "table-4", "table_label": "T4", "kind": "waiter" }),
            optional: &[],
            nullable: &[],
            not_negative: &[],
        },
    ]
}
