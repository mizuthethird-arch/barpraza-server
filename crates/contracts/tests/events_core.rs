//! The registry of the events: which bodies it accepts and refuses, and what asyncapi.yaml declares.
//! Every event goes through `contracts::events::parse`.

use std::path::Path;
use std::process::Command;
use std::{env, fs};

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

// What holds for every event

#[test]
fn events_refuse_a_bad_uuid_or_date_time() {
    let rows = [
        ("/id", "not-a-uuid"),
        ("/occurred_at", "yesterday"),
        ("/occurred_at", "2026-12-26"),
        ("/occurred_at", "2026-12-26T22:00:00"),
        ("/data/placed_at", "2026-13-26T20:15:00.000Z"),
    ];
    for (field, text) in rows {
        let event = with_value(&ticket_settled(), field, &json!(text));
        assert_refused("ticket.settled", &event, &format!("{field} is {text}"));
    }
}

/// An error can reach a log, and a value or an unknown field name can be personal data.
#[test]
fn events_keep_the_body_out_of_the_error() {
    let email = "ana@example.com";
    let settled = ticket_settled();
    let mut unknown_in_envelope = settled.clone();
    unknown_in_envelope[email] = json!(1);
    let mut unknown_in_item = settled.clone();
    unknown_in_item["data"]["items"][0][email] = json!(1);

    let rows = [
        ("ticket.settled", "the body", json!(email)),
        (
            "ticket.settled",
            "id",
            with_value(&settled, "/id", &json!(email)),
        ),
        (
            "ticket.settled",
            "type",
            with_value(&settled, "/type", &json!(email)),
        ),
        (
            "ticket.settled",
            "producer",
            with_value(&settled, "/producer", &json!(email)),
        ),
        (
            "ticket.settled",
            "occurred_at",
            with_value(&settled, "/occurred_at", &json!(email)),
        ),
        (
            "ticket.settled",
            "channel",
            with_data(&settled, &json!({ "channel": email })),
        ),
        (
            "ticket.settled",
            "total_cents",
            with_data(&settled, &json!({ "total_cents": email })),
        ),
        (
            "ticket.settled",
            "items",
            with_data(&settled, &json!({ "items": { email: 1 } })),
        ),
        ("ticket.settled", "an unknown field", unknown_in_envelope),
        (
            "ticket.settled",
            "an unknown field of data",
            with_data(&settled, &json!({ email: 1 })),
        ),
        (
            "ticket.settled",
            "an unknown field of an item",
            unknown_in_item,
        ),
        (
            "audit.entry",
            "a key of data.data",
            audit_entry("venue", json!({ "data": { email: 1 } })),
        ),
    ];
    let mut leaks = Vec::new();
    for (event_type, place, event) in rows {
        assert_refused(event_type, &event, place);
        let error = events::parse(event_type, &event).expect_err("the event is refused");
        if format!("{error} {error:?}").contains(email) {
            leaks.push(format!("{event_type}, {place}: {error}"));
        }
    }
    assert!(
        leaks.is_empty(),
        "the error shows the body:\n{}",
        leaks.join("\n")
    );
}

/// asyncapi.yaml of another folder declares an event that no struct belongs to, as after a new event
/// in the document. In ours each event has one: see all_contracts.rs.
/// The test runs itself again in a child process, because CONTRACTS_DIR belongs to a whole process.
#[test]
fn events_refuse_a_type_without_a_struct() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("contracts_without_struct");
    let is_child = env::var_os("CONTRACTS_DIR").is_some_and(|value| value == folder.as_os_str());
    if is_child {
        let result = events::parse(
            "test.no_struct",
            &saga_message("test.no_struct", "ordering", &json!({})),
        );
        assert!(
            matches!(result, Err(EventError::NoStruct(_))),
            "expected NoStruct, got {result:?}"
        );
        return;
    }

    let document = "components: { messages: { test.no_struct: { payload: { type: object } } } }";
    fs::create_dir_all(&folder).expect("the other folder can be made");
    fs::write(folder.join("asyncapi.yaml"), document).expect("asyncapi.yaml can be written");

    let child = Command::new(env::current_exe().expect("the test has a path"))
        .args([
            "--exact",
            "events_refuse_a_type_without_a_struct",
            "--nocapture",
        ])
        .env("CONTRACTS_DIR", &folder)
        .output()
        .expect("the test starts again");
    let output = String::from_utf8_lossy(&child.stdout);
    let problem = String::from_utf8_lossy(&child.stderr);
    assert!(
        output.contains("1 passed"),
        "with another asyncapi.yaml:\n{problem}"
    );
}

/// The structs refuse a field that they do not know, so a full body shows that none is missing.
#[test]
fn events_accept_every_field_of_the_contract() {
    let rows = [
        (
            "alert.raised",
            "notify",
            json!({
                "kind": "late_order",
                "roles": ["manager"],
                "order_id": "ord-1",
                "number": 12,
                "minutes": 20,
                "stock_item_id": "item-1",
                "rating": 2,
            }),
        ),
        (
            "alert.raised",
            "notify",
            json!({ "kind": "low_stock", "roles": [] }),
        ),
        (
            "erasure.done",
            "growth",
            json!({ "request_id": "req-1", "service": "growth" }),
        ),
        (
            "stock.restored",
            "inventory",
            json!({ "stock_item_id": "item-1", "variant_ids": ["var-1"] }),
        ),
        (
            "notification.failed",
            "notify",
            json!({ "notification_id": "not-1", "channel": "email", "error": "timeout" }),
        ),
    ];
    for (event_type, producer, data) in rows {
        let event = json!({
            "id": EVENT_ID,
            "type": event_type,
            "occurred_at": "2026-12-14T12:00:00.000Z",
            "producer": producer,
            "venue_id": "venue-1",
            "data": data,
        });
        assert_eq!(accept(event_type, &event).data, data, "{event_type}");
    }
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

/// The event with another value in the place that a JSON pointer names.
fn with_value(event: &Value, pointer: &str, value: &Value) -> Value {
    let mut event = event.clone();
    *event.pointer_mut(pointer).expect("the place exists") = value.clone();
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
