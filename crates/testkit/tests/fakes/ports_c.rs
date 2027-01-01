//! The fakes of fiscal, content, growth, booking, channels and intel.

use std::sync::Arc;

use contracts::ports::booking::BookingPort;
use contracts::ports::channels::ChannelsPort;
use contracts::ports::content::ContentPort;
use contracts::ports::fiscal::FiscalPort;
use contracts::ports::growth::GrowthPort;
use contracts::ports::intel::IntelPort;
use serde_json::json;
use testkit::fakes::booking::FakeBooking;
use testkit::fakes::channels::FakeChannels;
use testkit::fakes::content::FakeContent;
use testkit::fakes::fiscal::FakeFiscal;
use testkit::fakes::growth::FakeGrowth;
use testkit::fakes::intel::FakeIntel;
use uuid::Uuid;

use crate::check::{Check, ID, TIME, value};

#[tokio::test]
async fn the_fake_of_fiscal() {
    let fake = Arc::new(FakeFiscal::default());
    let port: Arc<dyn FiscalPort> = fake.clone();
    let mut check = Check::of(&fake.calls);

    let answer = json!({ "valid": true, "record_count": 120, "broken_at": null });
    check
        .call("verify_chain", json!({}), answer, || port.verify_chain())
        .await;

    check.assert_no_faults();
}

#[tokio::test]
async fn the_fake_of_content() {
    let fake = Arc::new(FakeContent::default());
    let port: Arc<dyn ContentPort> = fake.clone();
    let mut check = Check::of(&fake.calls);

    let answer = json!({ "starts_at": TIME, "capacity": null, "rsvp_enabled": true });
    check
        .call("published_event", json!({ "id": "e1" }), answer, || {
            port.published_event("e1")
        })
        .await;
    let draft = json!({
        "source_ref": "fixture:123", "title": "Lugo - Celta", "category": "football",
        "starts_at": TIME,
    });
    let arguments = json!({ "draft": draft });
    let answer = json!({ "created": false });
    check
        .call("draft_event", arguments, answer, || {
            port.draft_event(value(&draft))
        })
        .await;

    check.assert_no_faults();
}

#[tokio::test]
async fn the_fake_of_growth() {
    let fake = Arc::new(FakeGrowth::default());
    let port: Arc<dyn GrowthPort> = fake.clone();
    let mut check = Check::of(&fake.calls);

    let customer_id = Uuid::from_u128(7);
    let answer = json!({
        "promotion_id": ID, "code": "PULPO10", "discount_cents": 125, "total_cents": 1125,
    });
    for customer_id in [Some(customer_id), None] {
        let arguments = json!({
            "code": "PULPO10", "subtotal_cents": 1250,
            "customer_id": customer_id.map(|id| id.to_string()),
        });
        check
            .call("evaluate_promotion", arguments, answer.clone(), || {
                port.evaluate_promotion("PULPO10", 1250, customer_id)
            })
            .await;
    }
    let arguments = json!({ "customer_id": "c1" });
    let answer = json!({ "cards": [{ "id": "c1" }], "ratings": [] });
    check
        .call("customer_data", arguments, answer, || {
            port.customer_data("c1")
        })
        .await;

    check.assert_no_faults();
}

#[tokio::test]
async fn the_fake_of_booking() {
    let fake = Arc::new(FakeBooking::default());
    let port: Arc<dyn BookingPort> = fake.clone();
    let mut check = Check::of(&fake.calls);

    let arguments = json!({ "token": "abc" });
    let answer = json!({ "table_id": "t1", "table_label": "4", "zone_name": "Terraza" });
    check
        .call("resolve_qr", arguments, answer, || port.resolve_qr("abc"))
        .await;
    let arguments = json!({ "customer_id": "c1" });
    let answer = json!({ "waitlist": [{ "id": "w1" }] });
    check
        .call("customer_data", arguments, answer, || {
            port.customer_data("c1")
        })
        .await;

    check.assert_no_faults();
}

#[tokio::test]
async fn the_fake_of_channels() {
    let fake = Arc::new(FakeChannels::default());
    let port: Arc<dyn ChannelsPort> = fake.clone();
    let mut check = Check::of(&fake.calls);

    let arguments = json!({ "customer_id": "c1" });
    let answer = json!({ "conversations": [] });
    check
        .call("customer_data", arguments, answer, || {
            port.customer_data("c1")
        })
        .await;

    check.assert_no_faults();
}

#[tokio::test]
async fn the_fake_of_intel() {
    let fake = Arc::new(FakeIntel::default());
    let port: Arc<dyn IntelPort> = fake.clone();
    let mut check = Check::of(&fake.calls);

    let answer = json!({ "job": "weather-sync", "status": "unavailable", "days": 0 });
    check
        .call("weather_sync", json!({}), answer, || port.weather_sync())
        .await;
    let answer = json!({
        "job": "forecast", "day": "2026-12-22", "items": 12, "weather_used": false, "matches": 0,
        "fixtures": "unavailable",
    });
    check
        .call("forecast_tomorrow", json!({}), answer, || {
            port.forecast_tomorrow()
        })
        .await;

    check.assert_no_faults();
}
