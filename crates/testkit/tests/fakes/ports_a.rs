//! The fakes of identity, venue, catalog, ordering and payments.

use std::sync::Arc;

use contracts::ports::catalog::{CatalogPort, Locale};
use contracts::ports::identity::IdentityPort;
use contracts::ports::ordering::{NextStatus, OrderingPort};
use contracts::ports::payments::{PaymentsPort, SaleMethod};
use contracts::ports::venue::VenuePort;
use serde_json::{Value, json};
use testkit::fakes::catalog::FakeCatalog;
use testkit::fakes::identity::FakeIdentity;
use testkit::fakes::ordering::FakeOrdering;
use testkit::fakes::payments::FakePayments;
use testkit::fakes::venue::FakeVenue;
use time::macros::datetime;

use crate::check::{Check, ID, TIME, value};

#[tokio::test]
async fn the_fake_of_identity() {
    let fake = Arc::new(FakeIdentity::default());
    let port: Arc<dyn IdentityPort> = fake.clone();
    let mut check = Check::of(&fake.calls);
    let person = json!([{ "id": "s1", "name": "Ana", "is_active": true }]);
    let since = datetime!(2026-12-21 12:00 UTC);

    let answer = json!({ "result": "locked", "attempts_left": 0, "locked_until": TIME });
    let arguments = json!({ "staff_id": "s1", "pin": "4821" });
    check
        .call("check_pin", arguments, answer, || {
            port.check_pin("s1", "4821")
        })
        .await;
    check
        .call("list_staff", json!({}), person.clone(), || {
            port.list_staff()
        })
        .await;
    let arguments = json!({ "permission": "orders.cancel" });
    check
        .call("list_people_with", arguments, person, || {
            port.list_people_with("orders.cancel")
        })
        .await;
    let answer = json!({
        "id": "c1", "email": "ana@example.com", "display_name": "Ana", "phone": null, "locale": "gl",
    });
    let arguments = json!({ "customer_id": "c1" });
    check
        .call("profile_of", arguments, answer, || port.profile_of("c1"))
        .await;
    let arguments = json!({ "since": TIME });
    check
        .call(
            "ended_sessions",
            arguments.clone(),
            json!(["b", "a"]),
            || port.ended_sessions(since),
        )
        .await;
    check
        .call("removed_devices", arguments, json!(["d1"]), || {
            port.removed_devices(since)
        })
        .await;
    let answer = json!({ "keys": [{
        "kty": "EC", "crv": "P-256", "x": "abc", "y": "def",
        "kid": "key-1", "use": "sig", "alg": "ES256",
    }] });
    check
        .call("public_keys", json!({}), answer, || port.public_keys())
        .await;

    check.assert_no_faults();
}

#[tokio::test]
async fn the_fake_of_venue() {
    let fake = Arc::new(FakeVenue::default());
    let port: Arc<dyn VenuePort> = fake.clone();
    let mut check = Check::of(&fake.calls);

    let answer = json!({
        "read_at": TIME, "accepting_orders": true, "paused": false, "paused_until": null,
        "min_prep_minutes": 15, "last_order_before_close_min": 30, "slot_minutes": 10,
        "max_orders_per_slot": 6, "week": [], "closures": [],
    });
    check
        .call("rules", json!({}), answer, || port.rules())
        .await;
    let answer = json!({ "id": "t1", "label": "4", "zone_name": "Terraza", "is_active": true });
    let arguments = json!({ "table_id": "t1" });
    check
        .call("find_table", arguments, answer, || port.find_table("t1"))
        .await;
    let answer = json!({
        "accepting_orders": true, "online_payment_enabled": true, "paused_until": null,
        "open_now": false, "closes_at": null, "opens_at": TIME, "demo_mode": false,
        "closed_reason": "holiday",
    });
    check
        .call("public_status", json!({}), answer, || port.public_status())
        .await;

    check.assert_no_faults();
}

#[tokio::test]
async fn the_fake_of_catalog() {
    let fake = Arc::new(FakeCatalog::default());
    let port: Arc<dyn CatalogPort> = fake.clone();
    let mut check = Check::of(&fake.calls);

    let excluded = ["gluten".to_string(), "leche".to_string()];
    let arguments = json!({ "locale": "gl", "exclude_allergens": excluded });
    let answer = json!({ "categories": [], "bundles": [] });
    check
        .call("menu", arguments, answer, || {
            port.menu(Locale::Gl, &excluded)
        })
        .await;
    let answer = json!({
        "id": "d1", "name": "Pulpo", "description": null, "badge": null, "photo_url": null,
        "photo_thumb_url": null, "variants": [], "prices_cents": [1250], "is_available": true,
        "sold_out_reason": null, "allergens": [], "allergens_confirmed": true, "pairs_with": [],
        "modifier_groups": [],
    });
    let arguments = json!({ "product_id": "d1" });
    check
        .call("product", arguments, answer, || port.product("d1"))
        .await;
    let arguments = json!({
        "product_id": "d1", "locale": "en", "description": "Octopus",
        "staff_id": "s1", "staff_name": "Ana",
    });
    check
        .call("write_description", arguments, Value::Null, || {
            port.write_description("d1", Locale::En, "Octopus", "s1", "Ana")
        })
        .await;
    check
        .call("cleanup_unconfirmed_photos", json!({}), json!(3), || {
            port.cleanup_unconfirmed_photos()
        })
        .await;

    check.assert_no_faults();
}

#[tokio::test]
async fn the_fake_of_ordering() {
    let fake = Arc::new(FakeOrdering::default());
    let port: Arc<dyn OrderingPort> = fake.clone();
    let mut check = Check::of(&fake.calls);
    let actor = json!({ "staff_id": "s1", "staff_name": "Ana" });

    let answer = json!({
        "order_id": ID, "venue_id": ID, "number": "12", "status": "ready", "total_cents": 1250,
        "items": [],
    });
    check
        .call("total", json!({ "order_id": "o1" }), answer, || {
            port.total("o1")
        })
        .await;
    let arguments = json!({
        "order_id": "o1", "venue_id": "venue-1", "actor": actor, "reason": "No pulpo",
    });
    check
        .call("cancel", arguments, Value::Null, || {
            port.cancel("o1", "venue-1", value(&actor), "No pulpo")
        })
        .await;
    let arguments = json!({
        "order_id": "o1", "venue_id": "venue-1", "actor": actor, "to": "collected",
    });
    let answer = json!({ "is_applied": false, "status": "cancelled" });
    check
        .call("set_status", arguments, answer, || {
            port.set_status("o1", "venue-1", value(&actor), NextStatus::Collected)
        })
        .await;
    let order = json!({
        "channel": "glovo", "customer_name": "Ana",
        "items": [{ "variant_id": "v1", "qty": 2, "unit_price_cents": 625 }],
    });
    let arguments = json!({ "key": "k1", "order": order });
    let answer = json!({ "id": ID, "number": "12" });
    check
        .call("place_channel_order", arguments, answer, || {
            port.place_channel_order("k1", value(&order))
        })
        .await;
    let arguments = json!({ "cursor": "c1", "limit": 100 });
    let answer = json!({ "items": [], "next_cursor": "c2" });
    check
        .call("export_page", arguments, answer, || {
            port.export_page(Some("c1"), 100)
        })
        .await;
    let arguments = json!({ "after": null, "limit": 500 });
    let answer = json!({ "orders": [], "next_cursor": null });
    check
        .call("history", arguments, answer, || port.history(None, 500))
        .await;
    let answer = json!([{
        "id": "o1", "number": "12", "status": "ready", "channel": "pickup", "customer_name": null,
        "total_cents": 1250, "placed_at": TIME, "pickup_at": null, "items": [],
    }]);
    let arguments = json!({ "customer_id": "c1" });
    check
        .call("customer_orders", arguments, answer, || {
            port.customer_orders("c1")
        })
        .await;

    check.assert_no_faults();
}

#[tokio::test]
async fn the_fake_of_payments() {
    let fake = Arc::new(FakePayments::default());
    let port: Arc<dyn PaymentsPort> = fake.clone();
    let mut check = Check::of(&fake.calls);
    let actor = json!({ "staff_id": "s1", "staff_name": "Ana" });

    let comp = json!({ "kind": "percent", "percent": 50, "reason": "long_wait" });
    let arguments = json!({
        "key": "k1", "order_id": "o1", "venue_id": "venue-1", "actor": actor, "comp": comp,
    });
    let answer = json!({
        "id": ID, "order_id": ID, "kind": "percent", "amount_cents": 625, "reason": "long_wait",
        "lines": null, "given_by": "s1", "given_by_name": "Ana", "created_at": TIME,
    });
    check
        .call("comp_approved", arguments, answer, || {
            port.comp_approved("k1", "o1", "venue-1", value(&actor), value(&comp))
        })
        .await;
    let order_ids = ["o1".to_string(), "o2".to_string()];
    let arguments = json!({ "customer_id": "c1", "order_ids": order_ids });
    let answer = json!({
        "payments": [{ "id": "p1" }], "refunds": [], "split_parts": [], "saved_cards": [],
    });
    check
        .call("customer_data", arguments, answer, || {
            port.customer_data("c1", &order_ids)
        })
        .await;
    let arguments = json!({ "after": "p1", "limit": 500 });
    let answer = json!({ "payments": [], "next_cursor": null });
    check
        .call("history", arguments, answer, || {
            port.history(Some("p1"), 500)
        })
        .await;
    let arguments = json!({ "card_id": "g1", "venue_id": "venue-1", "amount_cents": 2000 });
    let answer = json!({ "redirect_url": "https://pay.example.com/s/1" });
    check
        .call("open_gift_session", arguments, answer, || {
            port.open_gift_session("g1", "venue-1", 2000)
        })
        .await;
    let arguments = json!({
        "card_id": "g1", "venue_id": "venue-1", "actor": actor, "method": "card_terminal",
        "amount_cents": 2000,
    });
    check
        .call("sell_gift_card", arguments, Value::Null, || {
            let actor = value(&actor);
            port.sell_gift_card("g1", "venue-1", actor, SaleMethod::CardTerminal, 2000)
        })
        .await;
    let arguments = json!({
        "order_id": "o1", "venue_id": "venue-1", "payment_id": "p1", "max_cents": 1250,
    });
    let answer = json!({ "payment_id": ID, "amount_cents": 1250, "left_to_pay_cents": 0 });
    check
        .call("pay_with_gift", arguments, answer, || {
            port.pay_with_gift("o1", "venue-1", "p1", 1250)
        })
        .await;

    check.assert_no_faults();
}
