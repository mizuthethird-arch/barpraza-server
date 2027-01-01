//! The values of the calls to identity, venue, catalog, ordering and payments.
//! Each one fits the schema of the operation that its method replaces.

mod common;

use common::{
    PortValue, answered, assert_values_follow_the_contract, load, only, taken, write_back,
};
use contracts::ports::StaffActor;
use contracts::ports::catalog::{Dish, Locale, Menu};
use contracts::ports::identity::{CustomerProfile, JwkSet, PinCheck, StaffName};
use contracts::ports::ordering::{
    ChannelOrder, ChannelOrderPlaced, CustomerOrder, MoveAnswer, NextStatus, OrderHistoryPage,
    OrderPage, OrderTotal,
};
use contracts::ports::payments::{
    Comp, CompInput, CustomerData, GiftCardSession, GiftPayment, PaymentHistoryPage, SaleMethod,
};
use contracts::ports::venue::{PublicVenueStatus, VenueRules, VenueTable};
use serde_json::{Value, json};

const ID: &str = "0b8f9d4e-5a52-4f0e-9c52-0f4f5f0a1b2c";
/// As the crate `time` writes it, for the values that hold an `OffsetDateTime`.
const TIME: &str = "2026-12-21T12:00:00Z";

// Without an old body: ended_sessions and removed_devices give a list of ids.
#[test]
fn values_of_identity() {
    let identity = load("identity");
    let staff = answered(&identity, "get", "/internal/staff", "200");
    assert_values_follow_the_contract(&[
        PortValue {
            name: "PinCheck",
            schema: answered(&identity, "post", "/internal/staff/{id}/pin-check", "200"),
            sample: json!({ "result": "wrong_pin", "attempts_left": 2, "locked_until": TIME }),
            write_back: write_back::<PinCheck>,
        },
        PortValue {
            // The old body is {"staff": [...]}, the method gives the list itself.
            name: "StaffName",
            schema: staff["properties"]["staff"].clone(),
            sample: json!([{ "id": "s1", "name": "Ana", "is_active": true }]),
            write_back: write_back::<Vec<StaffName>>,
        },
        PortValue {
            name: "CustomerProfile",
            schema: answered(&identity, "get", "/internal/customers/{id}", "200"),
            sample: json!({
                "id": "c1",
                "email": "ana@example.com",
                "display_name": "Ana",
                "phone": "+34600000000",
                "locale": "gl",
            }),
            write_back: write_back::<CustomerProfile>,
        },
        PortValue {
            // T017 adds this operation to identity.yaml.
            name: "JwkSet",
            schema: answered(&identity, "get", "/.well-known/jwks.json", "200"),
            sample: json!({ "keys": [{
                "kty": "EC",
                "crv": "P-256",
                "x": "abc",
                "y": "def",
                "kid": "key-1",
                "use": "sig",
                "alg": "ES256",
            }] }),
            write_back: write_back::<JwkSet>,
        },
    ]);
}

#[test]
fn values_of_venue() {
    let venue = load("venue");
    let shifts = json!([{ "opens_at": "20:00", "closes_at": "01:30" }]);
    assert_values_follow_the_contract(&[
        PortValue {
            name: "VenueRules",
            schema: answered(&venue, "get", "/internal/venue/rules", "200"),
            sample: json!({
                "read_at": TIME,
                "accepting_orders": true,
                "paused": true,
                "paused_until": TIME,
                "min_prep_minutes": 15,
                "last_order_before_close_min": 30,
                "slot_minutes": 10,
                "max_orders_per_slot": 6,
                "week": [{ "weekday": 1, "shifts": shifts }],
                "closures": [{ "date": "2026-12-25", "shifts": shifts }],
            }),
            write_back: write_back::<VenueRules>,
        },
        PortValue {
            name: "VenueTable",
            schema: answered(&venue, "get", "/internal/venue/tables/{id}", "200"),
            sample: json!({ "id": "t1", "label": "4", "zone_name": "Terraza", "is_active": true }),
            write_back: write_back::<VenueTable>,
        },
        PortValue {
            name: "PublicVenueStatus",
            schema: answered(&venue, "get", "/venue/public-status", "200"),
            sample: json!({
                "accepting_orders": true,
                "online_payment_enabled": true,
                "paused_until": TIME,
                "open_now": true,
                "closes_at": TIME,
                "opens_at": TIME,
                "demo_mode": false,
                "closed_reason": "holiday",
            }),
            write_back: write_back::<PublicVenueStatus>,
        },
    ]);
}

// Without an old body: write_description gives nothing, cleanup_unconfirmed_photos a number.
#[test]
fn values_of_catalog() {
    let catalog = load("catalog");
    let description = taken(&catalog, "put", "/internal/products/{id}/description");
    assert_values_follow_the_contract(&[
        PortValue {
            name: "Locale",
            schema: description["properties"]["locale"].clone(),
            sample: json!("gl"),
            write_back: write_back::<Locale>,
        },
        PortValue {
            name: "Menu",
            schema: answered(&catalog, "get", "/menu", "200"),
            sample: json!({
                "categories": [{ "slug": "raciones", "name": "Raciones", "items": [dish()] }],
                "bundles": [bundle()],
            }),
            write_back: write_back::<Menu>,
        },
        PortValue {
            name: "Dish",
            schema: answered(&catalog, "get", "/products/{id}", "200"),
            sample: dish(),
            write_back: write_back::<Dish>,
        },
    ]);
}

// Without an old body: cancel gives nothing.
#[test]
fn values_of_ordering() {
    let ordering = load("ordering");
    let orders = answered(&ordering, "get", "/internal/customers/{id}/orders", "200");
    let moved = taken(&ordering, "post", "/internal/orders/{id}/status");
    let mut move_answer = answered(&ordering, "post", "/internal/orders/{id}/status", "200");
    // The plan adds is_applied, and a status that nobody knows is null.
    move_answer["properties"]["is_applied"] = json!({ "type": "boolean" });
    move_answer["properties"]["status"] = json!({ "type": ["string", "null"] });
    move_answer["required"] = json!(["is_applied", "status"]);

    assert_values_follow_the_contract(&[
        PortValue {
            // The old body holds the person beside the parameters of the method.
            name: "StaffActor",
            schema: only(&moved, &["staff_id", "staff_name"]),
            sample: json!({ "staff_id": "s1", "staff_name": "Ana" }),
            write_back: write_back::<StaffActor>,
        },
        PortValue {
            name: "NextStatus",
            schema: moved["properties"]["to"].clone(),
            sample: json!("ready"),
            write_back: write_back::<NextStatus>,
        },
        PortValue {
            name: "MoveAnswer",
            schema: move_answer,
            sample: json!({ "is_applied": true, "status": "ready" }),
            write_back: write_back::<MoveAnswer>,
        },
        PortValue {
            name: "OrderTotal",
            schema: answered(&ordering, "get", "/internal/orders/{id}/total", "200"),
            sample: json!({
                "order_id": ID,
                "venue_id": ID,
                "number": "12",
                "status": "ready",
                "total_cents": 1250,
                "items": [{ "id": ID, "name": "Pulpo", "qty": 2, "price_cents": 625 }],
            }),
            write_back: write_back::<OrderTotal>,
        },
        PortValue {
            name: "ChannelOrder",
            schema: taken(&ordering, "post", "/internal/channel-orders"),
            sample: json!({
                "channel": "glovo",
                "customer_name": "Ana",
                "notes": "Sin cubiertos",
                "items": [{
                    "variant_id": "v1",
                    "qty": 2,
                    "unit_price_cents": 625,
                    "note": "Sin sal",
                }],
            }),
            write_back: write_back::<ChannelOrder>,
        },
        PortValue {
            name: "ChannelOrderPlaced",
            schema: answered(&ordering, "post", "/internal/channel-orders", "201"),
            sample: json!({ "id": ID, "number": "12" }),
            write_back: write_back::<ChannelOrderPlaced>,
        },
        PortValue {
            name: "OrderPage",
            schema: answered(&ordering, "get", "/internal/orders", "200"),
            sample: json!({
                "items": [{
                    "id": ID,
                    "number": "12",
                    "channel": "glovo",
                    "status": "ready",
                    "total_cents": 1250,
                    "placed_at": TIME,
                    "pickup_at": TIME,
                    "items": [{ "name": "Pulpo", "qty": 2, "unit_price_cents": 625 }],
                }],
                "next_cursor": "c2",
            }),
            write_back: write_back::<OrderPage>,
        },
        PortValue {
            name: "OrderHistoryPage",
            schema: answered(&ordering, "get", "/internal/orders/history", "200"),
            sample: json!({
                "orders": [{
                    "order_id": "o1",
                    "venue_id": "venue-1",
                    "number": "12",
                    "business_date": "2026-12-21",
                    "channel": "table",
                    "status": "collected",
                    "total_cents": 1250,
                    "placed_at": TIME,
                    "pickup_at": TIME,
                    "ready_at": TIME,
                    "items": [{ "variant_id": "v1", "name": "Pulpo", "qty": 2 }],
                }],
                "next_cursor": "c2",
            }),
            write_back: write_back::<OrderHistoryPage>,
        },
        PortValue {
            // The old body is {"orders": [...]}, the method gives the list itself.
            name: "CustomerOrder",
            schema: orders["properties"]["orders"].clone(),
            sample: json!([{
                "id": "o1",
                "number": "12",
                "status": "collected",
                "channel": "pickup",
                "customer_name": "Ana",
                "total_cents": 1250,
                "placed_at": TIME,
                "pickup_at": TIME,
                "items": [{ "name": "Pulpo", "qty": 2, "price_cents": 625 }],
            }]),
            write_back: write_back::<Vec<CustomerOrder>>,
        },
    ]);
}

// Without an old body: sell_gift_card gives nothing.
#[test]
fn values_of_payments() {
    let payments = load("payments");
    let lines = json!([{ "line_id": ID, "qty": 1 }]);
    let sale = taken(&payments, "post", "/internal/gift-cards/{id}/sale");
    let mut values = vec![
        PortValue {
            name: "SaleMethod",
            schema: sale["properties"]["method"].clone(),
            sample: json!("cash"),
            write_back: write_back::<SaleMethod>,
        },
        PortValue {
            name: "Comp",
            schema: answered(&payments, "post", "/internal/orders/{id}/comps", "201"),
            sample: json!({
                "id": ID,
                "order_id": ID,
                "kind": "lines",
                "amount_cents": 625,
                "reason": "long_wait",
                "lines": lines,
                "given_by": "s1",
                "given_by_name": "Ana",
                "created_at": TIME,
            }),
            write_back: write_back::<Comp>,
        },
        PortValue {
            // The old body names neither the lists nor the fields of a row. The plan names the
            // four lists; a row stays free.
            name: "CustomerData",
            schema: {
                let rows =
                    json!({ "type": "array", "items": { "type": "object", "properties": {} } });
                let lists = json!({ "properties": {
                    "payments": rows, "refunds": rows, "split_parts": rows, "saved_cards": rows,
                } });
                only(
                    &lists,
                    &["payments", "refunds", "split_parts", "saved_cards"],
                )
            },
            sample: json!({
                "payments": [{ "id": "p1", "method": "cash" }],
                "refunds": [{ "id": "r1" }],
                "split_parts": [{ "id": "q1" }],
                "saved_cards": [{ "brand": "visa", "last4": "4242" }],
            }),
            write_back: write_back::<CustomerData>,
        },
        PortValue {
            name: "PaymentHistoryPage",
            schema: answered(&payments, "get", "/internal/payments/history", "200"),
            sample: json!({
                "payments": [{
                    "payment_id": ID,
                    "venue_id": ID,
                    "order_id": ID,
                    "method": "cash",
                    "amount_cents": 1250,
                    "change_cents": 750,
                    "business_date": "2026-12-21",
                    "created_at": TIME,
                    "refunds": [{
                        "refund_id": ID,
                        "amount_cents": 625,
                        "business_date": "2026-12-21",
                        "created_at": TIME,
                    }],
                }],
                "next_cursor": "c2",
            }),
            write_back: write_back::<PaymentHistoryPage>,
        },
        PortValue {
            name: "GiftCardSession",
            schema: answered(
                &payments,
                "post",
                "/internal/gift-cards/{id}/session",
                "201",
            ),
            sample: json!({ "redirect_url": "https://pay.example.com/s/1" }),
            write_back: write_back::<GiftCardSession>,
        },
        PortValue {
            name: "GiftPayment",
            schema: answered(
                &payments,
                "post",
                "/internal/orders/{id}/gift-payments",
                "201",
            ),
            sample: json!({ "payment_id": ID, "amount_cents": 625, "left_to_pay_cents": 625 }),
            write_back: write_back::<GiftPayment>,
        },
    ];

    // The contract has one schema for each kind of comp, in this order.
    let comp = taken(&payments, "post", "/internal/orders/{id}/comps");
    let kinds = &comp["properties"]["comp"]["oneOf"];
    let samples = [
        json!({ "kind": "lines", "lines": lines, "reason": "long_wait" }),
        json!({ "kind": "percent", "percent": 50, "reason": "long_wait" }),
        json!({ "kind": "amount", "amount_cents": 625, "reason": "long_wait" }),
    ];
    assert_eq!(kinds.as_array().map(Vec::len), Some(samples.len()));
    for (index, sample) in samples.into_iter().enumerate() {
        values.push(PortValue {
            name: "CompInput",
            schema: kinds[index].clone(),
            sample,
            write_back: write_back::<CompInput>,
        });
    }
    assert_values_follow_the_contract(&values);
}

fn allergens() -> Value {
    json!([{ "code": "moluscos", "name": "Moluscos", "may_contain": false }])
}

/// A dish with everything that a dish can have.
fn dish() -> Value {
    json!({
        "id": "d1",
        "name": "Pulpo á feira",
        "description": "Con cachelos",
        "badge": "Nuevo",
        "photo_url": "/media/d1.webp",
        "photo_thumb_url": "/media/d1-thumb.webp",
        "variants": [{
            "id": "v1",
            "name": "Ración",
            "price_cents": 1250,
            "vat_rate_bp": 1000,
            "offers": [{
                "price_cents": 990,
                "days": [1, 2],
                "starts_at": "12:00",
                "ends_at": "24:00",
                "channels": ["app", "bar"],
            }],
        }],
        "prices_cents": [1250],
        "is_available": true,
        "sold_out_reason": "No pulpo today",
        "allergens": allergens(),
        "allergens_confirmed": true,
        "pairs_with": ["d2"],
        "modifier_groups": [{
            "id": "g1",
            "name": "Extras",
            "min_choices": 0,
            "max_choices": 2,
            "modifiers": [{
                "id": "m1",
                "name": "Cachelos",
                "price_delta_cents": 200,
                "allergens": allergens(),
                "allergens_confirmed": true,
            }],
        }],
    })
}

/// A set menu with everything that it can have.
fn bundle() -> Value {
    json!({
        "id": "b1",
        "name": "Menú del día",
        "description": "Con bebida",
        "price_cents": 1500,
        "days": [1, 2, 3],
        "starts_at": "13:00",
        "ends_at": "16:00",
        "starts_on": "2026-12-01",
        "ends_on": "2026-12-31",
        "courses": [{
            "name": "Primero",
            "options": [{
                "id": "o1",
                "variant_id": "v1",
                "name": "Caldo",
                "price_delta_cents": 100,
                "is_available": true,
                "allergens": allergens(),
                "allergens_confirmed": true,
            }],
        }],
    })
}
