//! The events of venue and catalog: each one alone against its schema and against its struct.
//! common/events.rs makes the cases from each row of the table.

mod common;

use common::{
    Sample, assert_events_follow_the_contract, assert_structs_refuse_by_themselves,
    assert_structs_write_back_what_they_read, write_back,
};
use contracts::events::catalog::{MenuAvailability, ProductUpdated};
use contracts::events::venue::{VenueHoursChanged, VenueStatus};
use serde_json::json;

#[test]
fn events_of_the_venue_and_the_menu_follow_the_contract() {
    assert_events_follow_the_contract(&events());
}

#[test]
fn events_of_the_venue_and_the_menu_have_structs_that_refuse_by_themselves() {
    assert_structs_refuse_by_themselves(
        "events_of_the_venue_and_the_menu_have_structs_that_refuse_by_themselves",
        &events(),
    );
}

#[test]
fn events_of_the_venue_and_the_menu_have_structs_that_write_back_what_they_read() {
    assert_structs_write_back_what_they_read(&events());
}

fn events() -> [Sample; 4] {
    [
        Sample {
            event_type: "venue.status",
            producer: "venue",
            data: json!({
                "venue_id": "venue-1",
                "accepting_orders": false,
                "paused_until": "2026-12-21T12:30:00.000Z",
                "reason": "kitchen is full",
            }),
            write_back: write_back::<VenueStatus>,
        },
        Sample {
            event_type: "venue.hours_changed",
            producer: "venue",
            data: json!({ "venue_id": "venue-1", "weekday": 5, "applies_to": "venue" }),
            write_back: write_back::<VenueHoursChanged>,
        },
        Sample {
            event_type: "menu.availability",
            producer: "catalog",
            data: json!({ "product_id": "prod-1", "is_available": false, "reason": "sold out" }),
            write_back: write_back::<MenuAvailability>,
        },
        Sample {
            event_type: "product.updated",
            producer: "catalog",
            data: json!({ "product_id": "prod-1", "fields": ["name", "allergens"] }),
            write_back: write_back::<ProductUpdated>,
        },
    ]
}
