//! The fakes of inventory, procurement, customers, notify, reports and ops.

use std::sync::Arc;

use contracts::ports::customers::CustomersPort;
use contracts::ports::inventory::InventoryPort;
use contracts::ports::notify::NotifyPort;
use contracts::ports::ops::{FlagSource, JobOutcome, NightlyJob, OpsPort};
use contracts::ports::procurement::ProcurementPort;
use contracts::ports::reports::ReportsPort;
use serde_json::{Value, json};
use testkit::fakes::customers::FakeCustomers;
use testkit::fakes::inventory::FakeInventory;
use testkit::fakes::notify::FakeNotify;
use testkit::fakes::ops::{FakeFlagSource, FakeOps};
use testkit::fakes::procurement::FakeProcurement;
use testkit::fakes::reports::FakeReports;
use uuid::Uuid;

use crate::check::{Check, ID, TIME, value};

#[tokio::test]
async fn the_fake_of_inventory() {
    let fake = Arc::new(FakeInventory::default());
    let port: Arc<dyn InventoryPort> = fake.clone();
    let mut check = Check::of(&fake.calls);

    let answer = json!([{ "variant_id": "v1", "stock_item_id": ID, "quantity_milli": 250 }]);
    check
        .call("recipes", json!({}), answer, || port.recipes())
        .await;
    let answer = json!([{
        "id": ID, "name": "Pulpo", "unit": "g", "on_hand_milli": -500, "tracking": true,
        "supplier": null,
    }]);
    check
        .call("stock_items", json!({}), answer, || port.stock_items())
        .await;

    check.assert_no_faults();
}

#[tokio::test]
async fn the_fake_of_procurement() {
    let fake = Arc::new(FakeProcurement::default());
    let port: Arc<dyn ProcurementPort> = fake.clone();
    let mut check = Check::of(&fake.calls);

    let answer = json!({ "job": "cost-refresh", "dishes": 42, "changed": 3 });
    check
        .call("cost_refresh", json!({}), answer, || port.cost_refresh())
        .await;

    check.assert_no_faults();
}

#[tokio::test]
async fn the_fake_of_customers() {
    let fake = Arc::new(FakeCustomers::default());
    let port: Arc<dyn CustomersPort> = fake.clone();
    let mut check = Check::of(&fake.calls);

    let answer = json!({
        "id": "r1", "kind": "erasure", "status": "pending", "customer_name": null,
        "requested_at": TIME, "due_at": TIME, "resolved_at": null, "note": null,
    });
    let arguments = json!({ "user_id": "c1" });
    check
        .call("open_erasure", arguments, answer, || {
            port.open_erasure("c1")
        })
        .await;
    let arguments = json!({ "user_id": "c1", "email": "ana@example.com" });
    check
        .call("join_confirmed_email", arguments, json!(2), || {
            port.join_confirmed_email("c1", "ana@example.com")
        })
        .await;

    check.assert_no_faults();
}

#[tokio::test]
async fn the_fake_of_notify() {
    let fake = Arc::new(FakeNotify::default());
    let port: Arc<dyn NotifyPort> = fake.clone();
    let mut check = Check::of(&fake.calls);

    let message = json!({
        "template": "reservation_confirmed", "channel": "sms", "to": "+34600000000",
        "locale": "gl", "variables": { "name": "Ana" },
    });
    let arguments = json!({ "key": "k1", "message": message });
    check
        .call("send_direct", arguments, json!(ID), || {
            port.send_direct("k1", value(&message))
        })
        .await;
    let message = json!({
        "channel": "email", "to": "pedidos@example.com", "subject": "Pedido 12", "text": "Pulpo",
    });
    let arguments = json!({ "key": "k2", "message": message });
    check
        .call("send_message", arguments, json!(ID), || {
            port.send_message("k2", value(&message))
        })
        .await;
    let url = "https://example.com/review";
    let order_id = Uuid::from_u128(7);
    let arguments = json!({ "order_id": order_id.to_string(), "review_url": url });
    check
        .call("send_review_request", arguments, json!(ID), || {
            port.send_review_request(order_id, url)
        })
        .await;
    let arguments = json!({ "user_id": "c1" });
    let answer = json!({
        "messages": [{ "id": "m1" }], "order_contacts": [], "consents": [], "devices": [],
    });
    check
        .call("customer_data", arguments, answer, || {
            port.customer_data("c1")
        })
        .await;

    check.assert_no_faults();
}

#[tokio::test]
async fn the_fake_of_reports() {
    let fake = Arc::new(FakeReports::default());
    let port: Arc<dyn ReportsPort> = fake.clone();
    let mut check = Check::of(&fake.calls);

    let arguments = json!({ "from": "2026-12-01", "to": "2026-12-21" });
    let answer = json!([{ "day": "2026-12-21", "variant_id": "v1", "name": "Pulpo", "qty": 12 }]);
    check
        .call("item_sales", arguments, answer, || {
            port.item_sales("2026-12-01", "2026-12-21")
        })
        .await;

    check.assert_no_faults();
}

#[tokio::test]
async fn the_fake_of_ops() {
    let fake = Arc::new(FakeOps::default());
    let port: Arc<dyn OpsPort> = fake.clone();
    let mut check = Check::of(&fake.calls);

    let request = json!({
        "venue_id": "venue-1", "kind": "stock", "requested_by": "s1", "rows": [["name"]],
    });
    let arguments = json!({ "request": request });
    let answer = json!({
        "id": "e1", "kind": "stock", "status": "failed", "url": null, "expires_at": null,
    });
    check
        .call("store_export", arguments, answer, || {
            port.store_export(value(&request))
        })
        .await;
    let end = "2026-12-21T12:01:00Z";
    let arguments = json!({
        "name": "cleanup-unconfirmed-photos", "status": "failed",
        "started_at": TIME, "finished_at": end,
    });
    check
        .call("record_job_run", arguments, Value::Null, || {
            let job = NightlyJob::CleanupUnconfirmedPhotos;
            port.record_job_run(job, JobOutcome::Failed, TIME, end)
        })
        .await;
    let arguments = json!({ "date": "2026-12-20" });
    let answer = json!({
        "name": "close-business-day", "run_key": "2026-12-20", "status": "done",
    });
    check
        .call("close_business_day", arguments, answer, || {
            port.close_business_day("2026-12-20")
        })
        .await;
    let arguments = json!({ "kind": "shopping_list", "ref_id": "venue-1", "ttl_minutes": 10_080 });
    let answer = json!({ "token": "abc", "expires_at": TIME });
    check
        .call("create_share_link", arguments, answer, || {
            port.create_share_link("shopping_list", "venue-1", 10_080)
        })
        .await;
    let arguments = json!({ "token": "abc" });
    let answer = json!({ "kind": "shopping_list", "ref_id": "venue-1" });
    check
        .call("read_share_link", arguments, answer, || {
            port.read_share_link("abc")
        })
        .await;

    check.assert_no_faults();
}

#[tokio::test]
async fn the_fake_of_the_flags() {
    let fake = Arc::new(FakeFlagSource::default());
    let source: Arc<dyn FlagSource> = fake.clone();
    let mut check = Check::of(&fake.calls);

    let arguments = json!({ "key": "gift_cards" });
    check
        .call("is_enabled", arguments, json!(true), || {
            source.is_enabled("gift_cards")
        })
        .await;

    check.assert_no_faults();
}
