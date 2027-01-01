//! The events of identity, customers, growth, staffing and booking: each one alone against its
//! schema and against its struct. common/events.rs makes the cases from each row of the table.

mod common;

use common::{
    Sample, assert_events_follow_the_contract, assert_structs_refuse_by_themselves,
    assert_structs_write_back_what_they_read, write_back,
};
use contracts::events::booking::ReservationCreated;
use contracts::events::customers::{ConsentChanged, CustomerCreated, CustomerErasureRequested};
use contracts::events::growth::{FeedbackReceived, LoyaltyStampAdded};
use contracts::events::identity::{
    CustomerRegistered, DeviceRevoked, PermissionsChanged, StaffInvited, StaffSignedIn,
};
use contracts::events::staffing::TimeclockPunched;
use serde_json::json;

#[test]
fn events_of_the_people_follow_the_contract() {
    assert_events_follow_the_contract(&events());
}

#[test]
fn events_of_the_people_have_structs_that_refuse_by_themselves() {
    assert_structs_refuse_by_themselves(
        "events_of_the_people_have_structs_that_refuse_by_themselves",
        &events(),
    );
}

#[test]
fn events_of_the_people_have_structs_that_write_back_what_they_read() {
    assert_structs_write_back_what_they_read(&events());
}

fn events() -> [Sample; 12] {
    [
        Sample {
            event_type: "staff.invited",
            producer: "identity",
            data: json!({
                "staff_id": "staff-1",
                "venue_id": "venue-1",
                "email": "ana@example.com",
                "expires_at": "2026-12-28T12:00:00.000Z",
            }),
            write_back: write_back::<StaffInvited>,
        },
        Sample {
            event_type: "staff.signed_in",
            producer: "identity",
            data: json!({
                "staff_id": "staff-1",
                "device_id": "device-1",
                "method": "pin",
                "surface": "panel",
            }),
            write_back: write_back::<StaffSignedIn>,
        },
        Sample {
            event_type: "device.revoked",
            producer: "identity",
            data: json!({
                "device_id": "device-1",
                "venue_id": "venue-1",
                "revoked_by": "staff-2",
            }),
            write_back: write_back::<DeviceRevoked>,
        },
        Sample {
            event_type: "customer.registered",
            producer: "identity",
            data: json!({
                "user_id": "user-1",
                "venue_id": "venue-1",
                "email": "ana@example.com",
                "consents": "[\"privacy\"]",
            }),
            write_back: write_back::<CustomerRegistered>,
        },
        Sample {
            event_type: "permissions.changed",
            producer: "identity",
            // One text with all keys of the role, joined with commas.
            data: json!({
                "role_id": "role-1",
                "permission_keys": "orders.cancel,orders.view",
            }),
            write_back: write_back::<PermissionsChanged>,
        },
        Sample {
            event_type: "customer.erasure_requested",
            producer: "customers",
            data: json!({
                "customer_id": "cust-1",
                "request_id": "request-1",
                "due_at": "2027-01-20T12:00:00.000Z",
                "order_ids": ["ord-1", "ord-2"],
            }),
            write_back: write_back::<CustomerErasureRequested>,
        },
        Sample {
            event_type: "customer.created",
            producer: "customers",
            data: json!({ "customer_id": "cust-1", "venue_id": "venue-1", "has_account": true }),
            write_back: write_back::<CustomerCreated>,
        },
        Sample {
            event_type: "consent.changed",
            producer: "customers",
            data: json!({ "customer_id": "cust-1", "kind": "marketing", "granted": true }),
            write_back: write_back::<ConsentChanged>,
        },
        Sample {
            event_type: "feedback.received",
            producer: "growth",
            data: json!({
                "feedback_id": "feedback-1",
                "order_id": "ord-1",
                "number": 44,
                "rating": 2,
            }),
            write_back: write_back::<FeedbackReceived>,
        },
        Sample {
            event_type: "timeclock.punched",
            producer: "staffing",
            data: json!({
                "staff_id": "staff-1",
                "kind": "in",
                "at": "2026-12-21T12:00:00.000Z",
            }),
            write_back: write_back::<TimeclockPunched>,
        },
        Sample {
            event_type: "loyalty.stamp_added",
            producer: "growth",
            data: json!({
                "customer_id": "cust-1",
                "card_id": "card-1",
                "stamps": 3,
                "rewards_available": 1,
            }),
            write_back: write_back::<LoyaltyStampAdded>,
        },
        Sample {
            event_type: "reservation.created",
            producer: "booking",
            data: json!({
                "reservation_id": "res-1",
                "party_size": 4,
                "starts_at": "2026-12-24T20:00:00.000Z",
            }),
            write_back: write_back::<ReservationCreated>,
        },
    ]
}
