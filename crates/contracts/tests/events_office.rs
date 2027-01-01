//! The events of inventory, procurement, intel, ops, fiscal and content: each one alone against its
//! schema and against its struct. common/events.rs makes the cases from each row of the table.

mod common;

use common::{
    Sample, assert_events_follow_the_contract, assert_structs_refuse_by_themselves,
    assert_structs_write_back_what_they_read, write_back,
};
use contracts::events::content::AgendaPublished;
use contracts::events::fiscal::FiscalRecordCreated;
use contracts::events::intel::ForecastUpdated;
use contracts::events::inventory::{RecipeUpdated, StockLow};
use contracts::events::ops::BusinessDayClosed;
use contracts::events::procurement::{CostSnapshotUpdated, GoodsReceived};
use serde_json::json;

#[test]
fn events_of_the_back_office_follow_the_contract() {
    assert_events_follow_the_contract(&events());
}

#[test]
fn events_of_the_back_office_have_structs_that_refuse_by_themselves() {
    assert_structs_refuse_by_themselves(
        "events_of_the_back_office_have_structs_that_refuse_by_themselves",
        &events(),
    );
}

#[test]
fn events_of_the_back_office_have_structs_that_write_back_what_they_read() {
    assert_structs_write_back_what_they_read(&events());
}

fn events() -> [Sample; 8] {
    [
        Sample {
            event_type: "recipe.updated",
            producer: "inventory",
            data: json!({ "product_id": "prod-1" }),
            write_back: write_back::<RecipeUpdated>,
        },
        Sample {
            event_type: "stock.low",
            producer: "inventory",
            data: json!({ "stock_item_id": "item-1", "on_hand": "1.5", "min_level": "4" }),
            write_back: write_back::<StockLow>,
        },
        Sample {
            event_type: "cost.snapshot_updated",
            producer: "procurement",
            data: json!({
                "variant_id": "var-1",
                "name": "Pulpo",
                "price_cents": 1650,
                "vat_rate_bp": 1000,
                "cost_cents": 420,
                "on_menu": true,
            }),
            write_back: write_back::<CostSnapshotUpdated>,
        },
        Sample {
            event_type: "goods.received",
            producer: "procurement",
            data: json!({
                "po_id": "po-1",
                "po_number": 12,
                "staff_id": "staff-1",
                "staff_name": "Sabela",
                "lines": [{ "stock_item_id": "item-1", "quantity_milli": 1000 }],
            }),
            write_back: write_back::<GoodsReceived>,
        },
        Sample {
            event_type: "forecast.updated",
            producer: "intel",
            data: json!({
                "day": "2026-12-24",
                "weather": { "rain_probability": 80, "temp_min_c": 7, "temp_max_c": 13 },
                "matches": ["Celta - Deportivo"],
                "items": [{ "variant_id": "var-1", "name": "Pulpo", "qty": 12 }],
            }),
            write_back: write_back::<ForecastUpdated>,
        },
        Sample {
            event_type: "business_day.closed",
            producer: "ops",
            data: json!({ "venue_id": "venue-1", "business_date": "2026-12-21" }),
            write_back: write_back::<BusinessDayClosed>,
        },
        Sample {
            event_type: "fiscal.record_created",
            producer: "fiscal",
            data: json!({
                "invoice_id": "invoice-1",
                "series": "A",
                "hash": "ab".repeat(32),
            }),
            write_back: write_back::<FiscalRecordCreated>,
        },
        Sample {
            event_type: "agenda.published",
            producer: "content",
            data: json!({
                "event_id": "event-1",
                "starts_at": "2026-12-24T20:00:00.000Z",
                "category": "music",
            }),
            write_back: write_back::<AgendaPublished>,
        },
    ]
}
