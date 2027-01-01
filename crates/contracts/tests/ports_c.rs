//! The values of the calls to fiscal, content, growth, booking, channels and intel.
//! Each one fits the schema of the operation that its method replaces.

mod common;

use common::{
    PortValue, answered, assert_values_follow_the_contract, load, only, taken, write_back,
};
use contracts::ports::content::{DraftAnswer, EventDraft, PublishedEvent};
use contracts::ports::fiscal::ChainCheck;
use contracts::ports::growth::PromoAnswer;
use contracts::ports::intel::{ForecastRun, WeatherRun};
use contracts::ports::{booking, channels, growth};
use serde_json::{Value, json};

const ID: &str = "0b8f9d4e-5a52-4f0e-9c52-0f4f5f0a1b2c";
const TIME: &str = "2026-12-21T12:00:00Z";

#[test]
fn values_of_fiscal() {
    let fiscal = load("fiscal");
    assert_values_follow_the_contract(&[PortValue {
        name: "ChainCheck",
        schema: answered(&fiscal, "get", "/internal/chain/verify", "200"),
        sample: json!({ "valid": false, "record_count": 120, "broken_at": "S-12" }),
        write_back: write_back::<ChainCheck>,
    }]);
}

#[test]
fn values_of_content() {
    let content = load("content");
    let event = answered(&content, "get", "/events/{id}", "200");
    let drafts = "/internal/event-drafts";
    assert_values_follow_the_contract(&[
        PortValue {
            // The plan gives three of the fifteen fields that the old body has.
            name: "PublishedEvent",
            schema: only(&event, &["starts_at", "capacity", "rsvp_enabled"]),
            sample: json!({ "starts_at": TIME, "capacity": 40, "rsvp_enabled": true }),
            write_back: write_back::<PublishedEvent>,
        },
        PortValue {
            name: "EventDraft",
            schema: taken(&content, "post", drafts),
            sample: json!({
                "source_ref": "fixture:123",
                "title": "Lugo - Celta",
                "category": "football",
                "description": "En la pantalla grande",
                "starts_at": TIME,
            }),
            write_back: write_back::<EventDraft>,
        },
        PortValue {
            name: "DraftAnswer",
            schema: answered(&content, "post", drafts, "200"),
            sample: json!({ "created": true }),
            write_back: write_back::<DraftAnswer>,
        },
    ]);
}

#[test]
fn values_of_growth() {
    let growth = load("growth");
    assert_values_follow_the_contract(&[
        PortValue {
            name: "PromoAnswer",
            schema: answered(&growth, "post", "/internal/promotions/evaluate", "200"),
            sample: json!({
                "promotion_id": ID,
                "code": "PULPO10",
                "discount_cents": 125,
                "total_cents": 1125,
            }),
            write_back: write_back::<PromoAnswer>,
        },
        PortValue {
            name: "CustomerData of growth",
            schema: customer_data("growth"),
            sample: json!({ "cards": [{ "id": "c1" }], "ratings": [{ "comment": "Moi bo" }] }),
            write_back: write_back::<growth::CustomerData>,
        },
    ]);
}

#[test]
fn values_of_booking() {
    let booking = load("booking");
    assert_values_follow_the_contract(&[
        PortValue {
            name: "QrTable",
            schema: answered(&booking, "get", "/internal/qr/{token}", "200"),
            sample: json!({ "table_id": "t1", "table_label": "4", "zone_name": "Terraza" }),
            write_back: write_back::<booking::QrTable>,
        },
        PortValue {
            name: "CustomerData of booking",
            schema: customer_data("booking"),
            sample: json!({ "waitlist": [{ "id": "w1", "name": "Ana" }] }),
            write_back: write_back::<booking::CustomerData>,
        },
    ]);
}

#[test]
fn values_of_channels() {
    assert_values_follow_the_contract(&[PortValue {
        name: "CustomerData of channels",
        schema: customer_data("channels"),
        sample: json!({ "conversations": [{ "id": "w1", "last_message": "Hola" }] }),
        write_back: write_back::<channels::CustomerData>,
    }]);
}

#[test]
fn values_of_intel() {
    let intel = load("intel");
    assert_values_follow_the_contract(&[
        PortValue {
            name: "WeatherRun",
            schema: answered(&intel, "post", "/internal/jobs/weather-sync", "200"),
            sample: json!({ "job": "weather-sync", "status": "ok", "days": 7 }),
            write_back: write_back::<WeatherRun>,
        },
        PortValue {
            name: "ForecastRun",
            schema: answered(&intel, "post", "/internal/jobs/forecast", "200"),
            sample: json!({
                "job": "forecast",
                "day": "2026-12-22",
                "items": 12,
                "weather_used": true,
                "matches": 1,
                "fixtures": "ok",
            }),
            write_back: write_back::<ForecastRun>,
        },
    ]);
}

/// Lists of free rows. Neither the document nor the plan names the lists of these three modules,
/// so the value takes any name, and the names in the samples are only examples.
fn customer_data(service: &str) -> Value {
    let path = "/internal/customers/{id}/data";
    let mut schema = answered(&load(service), "get", path, "200");
    assert_eq!(
        schema["additionalProperties"],
        json!({ "type": "array", "items": { "type": "object" } }),
    );
    schema["properties"] = json!({});
    schema
}
