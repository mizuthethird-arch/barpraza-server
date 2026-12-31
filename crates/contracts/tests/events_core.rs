//! The registry of the events: which bodies it accepts and refuses, and what asyncapi.yaml declares.
//! Every event goes through `contracts::events::parse`.

use contracts::events::{self, EventEnvelope, EventError};
use serde_json::{Value, json};

// audit.entry

#[test]
fn audit_entry_accepts_an_entry_produced_by() {
    for producer in ["identity", "venue", "ordering"] {
        let result = events::parse("audit.entry", &audit_entry(producer, json!({})));
        assert!(result.is_ok(), "produced by {producer}: {result:?}");
    }
}

#[test]
fn audit_entry_accepts_null_actor_and_entity_for_events_without_them_like_login_rate_limited() {
    let nulls = json!({ "actor_kind": null, "actor_id": null, "entity": null, "entity_id": null });
    accept("audit.entry", &audit_entry("identity", nulls));
}

#[test]
fn audit_entry_rejects_data_values_that_are_not_strings() {
    let entry = audit_entry("venue", json!({ "data": { "n": 1 } }));
    assert_refused("audit.entry", &entry, "data.n is a number");
}

// stock.depleted

#[test]
fn stock_depleted_t146_lists_the_variants_that_can_no_longer_be_made() {
    let data = json!({ "stock_item_id": "item-1", "variant_ids": ["var-1", "var-2"] });
    let event = accept("stock.depleted", &stock_depleted(&data));
    assert_eq!(event.data, data);
}

#[test]
fn stock_depleted_t146_refuses_bad_data() {
    let rows = [
        json!({ "stock_item_id": "item-1", "variant_ids": "var-1" }),
        json!({ "stock_item_id": "item-1", "variant_ids": [1] }),
        json!({ "stock_item_id": "item-1" }),
        json!({ "stock_item_id": "item-1", "variant_ids": [], "extra": true }),
    ];
    for data in rows {
        assert_refused("stock.depleted", &stock_depleted(&data), &data.to_string());
    }
}

// The fields that notify reads

#[test]
fn notify_contract_fields_t210_order_created_accepts_and_keeps_optional_customer_email_customer_id_and_locale()
 {
    let old = json!({
        "id": EVENT_ID,
        "type": "order.created",
        "occurred_at": "2026-12-07T12:00:00.000Z",
        "producer": "ordering",
        "venue_id": "venue-1",
        "data": {
            "order_id": "ord-1",
            "number": 1,
            "channel": "pwa",
            "total_cents": 1200,
            "pickup_at": "2026-12-07T12:30:00.000Z",
        },
    });
    accept("order.created", &old);

    let contact = json!({
        "customer_email": "ana@example.com",
        "customer_id": "cust-1",
        "locale": "gl",
    });
    let event = accept("order.created", &with_data(&old, &contact));
    for field in ["customer_email", "customer_id", "locale"] {
        assert_eq!(event.data[field], contact[field], "{field}");
    }

    let nulls = json!({ "customer_email": null, "customer_id": null });
    accept("order.created", &with_data(&old, &nulls));
}

#[test]
fn notify_contract_fields_t210_customer_export_ready_exists_with_its_five_required_keys_and_additionalproperties()
 {
    let payload =
        &asyncapi()["components"]["messages"]["customer.export_ready"]["payload"]["properties"];
    assert_eq!(payload["producer"]["const"], "customers");
    assert_eq!(payload["data"]["additionalProperties"], false);
    assert_eq!(
        sorted_texts(&payload["data"]["required"]),
        ["customer_id", "email", "expires_at", "export_url", "locale"]
    );

    let valid = json!({
        "id": EVENT_ID,
        "type": "customer.export_ready",
        "occurred_at": "2026-12-07T12:00:00.000Z",
        "producer": "customers",
        "venue_id": "venue-1",
        "data": {
            "customer_id": "cust-1",
            "email": "ana@example.com",
            "export_url": "https://exports.barpraza.gal/123",
            "expires_at": "2026-12-08T12:00:00.000Z",
            "locale": "gl",
        },
    });
    accept("customer.export_ready", &valid);

    let extra = with_data(&valid, &json!({ "extra": "x" }));
    assert_refused("customer.export_ready", &extra, "an extra field");
    let missing = without_data_field(&valid, "export_url");
    assert_refused("customer.export_ready", &missing, "without export_url");
}

#[test]
fn notify_contract_fields_t210_declares_notifyconsumecustomerexportready_operation_in_asyncapi_yaml()
 {
    let operation = &asyncapi()["operations"]["notifyConsumeCustomerExportReady"];
    assert_eq!(operation["action"], "receive");
    assert_eq!(
        operation["channel"]["$ref"],
        "#/channels/customer.export_ready"
    );
}

// The messages of the order saga

#[test]
fn order_saga_messages_t112_inventory_reserve_stock_carries_the_order_lines_as_variant_and_quantity()
 {
    let data = json!({ "order_id": "ord-1", "lines": [{ "variant_id": "var-1", "qty": 2 }] });
    let event = accept("inventory.reserve_stock", &reserve_stock(&data));
    assert_eq!(event.data, data);
}

#[test]
fn order_saga_messages_t112_inventory_reserve_stock_refuses_bad_lines() {
    let rows = [
        json!({ "order_id": "ord-1", "lines": "var-1" }),
        json!({ "order_id": "ord-1", "lines": [{ "variant_id": "var-1", "qty": 1.5 }] }),
        json!({ "order_id": "ord-1", "lines": [{ "variant_id": "var-1" }] }),
        json!({ "order_id": "ord-1", "lines": [{ "variant_id": "var-1", "qty": 1, "price": 3 }] }),
    ];
    for data in rows {
        let event = reserve_stock(&data);
        assert_refused("inventory.reserve_stock", &event, &data.to_string());
    }
}

#[test]
fn order_saga_messages_t112_inventory_release_stock_names_the_order_only() {
    let release_stock = |data: &Value| saga_message("inventory.release_stock", "ordering", data);

    let order_only = release_stock(&json!({ "order_id": "ord-1" }));
    accept("inventory.release_stock", &order_only);
    let with_more = release_stock(&json!({ "order_id": "ord-1", "x": 1 }));
    assert_refused("inventory.release_stock", &with_more, "the field x");
}

#[test]
fn order_saga_messages_t112_stock_reserved_answers_ok_as_a_boolean_and_lists_the_missing_variants()
{
    let refused = json!({ "order_id": "ord-1", "ok": false, "missing": ["var-1"] });
    let answer = saga_message("stock.reserved", "inventory", &refused);
    assert_eq!(accept("stock.reserved", &answer).data, refused);

    let ok_as_text = json!({ "order_id": "ord-1", "ok": "true", "missing": [] });
    let answer = saga_message("stock.reserved", "inventory", &ok_as_text);
    assert_refused("stock.reserved", &answer, "ok is a text");
}

#[test]
fn order_saga_messages_t112_only_inventory_may_answer_stock_reserved() {
    let data = json!({ "order_id": "ord-1", "ok": true, "missing": [] });
    let answer = saga_message("stock.reserved", "ordering", &data);
    assert_refused("stock.reserved", &answer, "produced by ordering");
}

// ticket.settled

#[test]
fn ticket_settled_accepts_a_full_event_of_bar_table_and_phone_and_keeps_it_as_it_is_also_with_total_0_and_no()
 {
    let rows = [
        json!({ "channel": "table" }),
        json!({ "channel": "bar" }),
        json!({ "channel": "phone" }),
        json!({ "total_cents": 0, "items": [] }),
    ];
    for changes in rows {
        let full = with_data(&ticket_settled(), &changes);
        let event = accept("ticket.settled", &full);
        assert_eq!(json!(event), full, "{changes}");
    }
}

#[test]
fn ticket_settled_refuses_a_missing_field_the_channel_app_and_values_outside_the_limits() {
    let fields = [
        "order_id",
        "number",
        "channel",
        "business_date",
        "total_cents",
        "placed_at",
        "items",
    ];
    for field in fields {
        let event = without_data_field(&ticket_settled(), field);
        assert_refused("ticket.settled", &event, &format!("without {field}"));
    }

    let rows = [
        json!({ "channel": "app" }),
        json!({ "total_cents": -1 }),
        json!({ "items": [{ "variant_id": "var-1", "name": "Tortilla", "qty": 0 }] }),
    ];
    for changes in rows {
        let event = with_data(&ticket_settled(), &changes);
        assert_refused("ticket.settled", &event, &changes.to_string());
    }
}

#[test]
fn ticket_settled_refuses_an_unknown_field_such_as_customer_name() {
    let event = with_data(&ticket_settled(), &json!({ "customer_name": "Ana" }));
    assert_refused("ticket.settled", &event, "customer_name in the data");

    let item =
        json!({ "variant_id": "var-1", "name": "Tortilla", "qty": 1, "customer_name": "Ana" });
    let event = with_data(&ticket_settled(), &json!({ "items": [item] }));
    assert_refused("ticket.settled", &event, "customer_name in an item");
}

#[test]
fn ticket_settled_is_published_by_ordering_and_consumed_only_by_reports_in_asyncapi_yaml() {
    let document = asyncapi();
    assert_eq!(
        document["channels"]["ticket.settled"]["address"],
        "ticket.settled"
    );
    assert_eq!(
        ticket_settled_operations(&document, "send"),
        ["orderingPublishTicketSettled"]
    );
    assert_eq!(
        ticket_settled_operations(&document, "receive"),
        ["reportsConsumeTicketSettled"]
    );
}

// Checks

fn accept(event_type: &str, event: &Value) -> EventEnvelope {
    events::parse(event_type, event)
        .unwrap_or_else(|error| panic!("{event_type} is not accepted: {error}\n{event}"))
}

/// The contract itself must refuse the event. An unknown type or an unreadable asyncapi.yaml is no refusal.
fn assert_refused(event_type: &str, event: &Value, what: &str) {
    let result = events::parse(event_type, event);
    assert!(
        matches!(result, Err(EventError::Refused { .. })),
        "{event_type}, {what}: expected a refusal, got {result:?}"
    );
}

// Events

const EVENT_ID: &str = "0b8f9d4e-5a52-4f0e-9c52-0f4f5f0a1b2c";

fn audit_entry(producer: &str, changes: Value) -> Value {
    let entry = json!({
        "id": EVENT_ID,
        "type": "audit.entry",
        "occurred_at": "2026-01-01T00:00:00.000Z",
        "producer": producer,
        "venue_id": "bar-praza",
        "data": {
            "actor_kind": "staff",
            "actor_id": "staff-1",
            "action": "venue.pause",
            "entity": "venue",
            "entity_id": "bar-praza",
            "data": { "duration": "15m" },
            "ip_hash": null,
            "request_id": null,
        },
    });
    with_data(&entry, &changes)
}

fn stock_depleted(data: &Value) -> Value {
    json!({
        "id": EVENT_ID,
        "type": "stock.depleted",
        "occurred_at": "2026-12-14T12:00:00.000Z",
        "producer": "inventory",
        "venue_id": "venue-1",
        "data": data,
    })
}

fn saga_message(event_type: &str, producer: &str, data: &Value) -> Value {
    json!({
        "id": EVENT_ID,
        "type": event_type,
        "occurred_at": "2026-12-09T12:00:00.000Z",
        "producer": producer,
        "venue_id": "venue-1",
        "data": data,
    })
}

fn reserve_stock(data: &Value) -> Value {
    saga_message("inventory.reserve_stock", "ordering", data)
}

fn ticket_settled() -> Value {
    json!({
        "id": EVENT_ID,
        "type": "ticket.settled",
        "occurred_at": "2026-12-26T22:00:00.000Z",
        "producer": "ordering",
        "venue_id": "venue-1",
        "data": {
            "order_id": "ord-1",
            "number": 12,
            "channel": "table",
            "business_date": "2026-12-26",
            "total_cents": 1850,
            "placed_at": "2026-12-26T20:15:00.000Z",
            "items": [
                { "variant_id": "var-1", "name": "Tortilla", "qty": 1 },
                { "variant_id": "var-2", "name": "Albariño", "qty": 3 },
            ],
        },
    })
}

/// The event with some fields of its data changed or added.
fn with_data(event: &Value, changes: &Value) -> Value {
    let mut event = event.clone();
    for (field, value) in changes.as_object().expect("the changes are an object") {
        event["data"][field] = value.clone();
    }
    event
}

fn without_data_field(event: &Value, field: &str) -> Value {
    let mut event = event.clone();
    let data = event["data"].as_object_mut().expect("data is an object");
    data.remove(field).expect("the field was there");
    event
}

// asyncapi.yaml

fn asyncapi() -> Value {
    events::asyncapi().expect("asyncapi.yaml loads")
}

fn sorted_texts(list: &Value) -> Vec<&str> {
    let mut texts: Vec<&str> = list.as_array().map_or(Vec::new(), |items| {
        items.iter().filter_map(Value::as_str).collect()
    });
    texts.sort_unstable();
    texts
}

/// The names of the operations that send or receive ticket.settled.
fn ticket_settled_operations<'a>(document: &'a Value, action: &str) -> Vec<&'a str> {
    let operations = document["operations"]
        .as_object()
        .expect("asyncapi.yaml has operations");
    operations
        .iter()
        .filter(|(_, operation)| {
            operation["action"] == action
                && operation["channel"]["$ref"] == "#/channels/ticket.settled"
        })
        .map(|(name, _)| name.as_str())
        .collect()
}
