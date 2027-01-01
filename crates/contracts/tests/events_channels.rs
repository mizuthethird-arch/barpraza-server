//! The events of hardware and of WhatsApp: each one alone against its schema and against its
//! struct. common/events.rs makes the cases from each row of the table.

mod common;

use common::{
    Sample, assert_events_follow_the_contract, assert_structs_refuse_by_themselves,
    assert_structs_write_back_what_they_read, write_back,
};
use contracts::events::hardware::PrintFailed;
use contracts::events::notify::WhatsappMessageReceived;
use serde_json::json;

#[test]
fn events_of_the_channels_follow_the_contract() {
    assert_events_follow_the_contract(&events());
}

#[test]
fn events_of_the_channels_have_structs_that_refuse_by_themselves() {
    assert_structs_refuse_by_themselves(
        "events_of_the_channels_have_structs_that_refuse_by_themselves",
        &events(),
    );
}

#[test]
fn events_of_the_channels_have_structs_that_write_back_what_they_read() {
    assert_structs_write_back_what_they_read(&events());
}

fn events() -> [Sample; 2] {
    [
        Sample {
            event_type: "print.failed",
            producer: "hardware",
            data: json!({
                "job_id": "job-1",
                "printer_id": "printer-1",
                "error": "paper_out",
                "printer_name": "Cocina",
                "pending_jobs": 2,
            }),
            write_back: write_back::<PrintFailed>,
        },
        Sample {
            event_type: "whatsapp.message_received",
            producer: "notify",
            data: json!({
                "message_id": "wamid.1",
                "phone": "34600111222",
                "text": "Hola",
                "sent_at": "2026-12-23T12:00:00.000Z",
            }),
            write_back: write_back::<WhatsappMessageReceived>,
        },
    ]
}
