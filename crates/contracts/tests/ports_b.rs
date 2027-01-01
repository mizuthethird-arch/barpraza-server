//! The values of the calls to inventory, procurement, customers, notify, reports and ops.
//! Each one fits the schema of the operation that its method replaces.

mod common;

use common::{
    PortValue, answered, assert_values_follow_the_contract, load, only, taken, write_back,
};
use contracts::ports::customers::DataRequest;
use contracts::ports::inventory::{RecipeLine, StockItemView};
use contracts::ports::notify::{CustomerData, DirectMessage, NotificationId, SupplierMessage};
use contracts::ports::ops::{
    Export, ExportRequest, JobOutcome, JobRun, NightlyJob, ShareLink, SharedRef,
};
use contracts::ports::procurement::CostRefresh;
use contracts::ports::reports::ItemSales;
use serde_json::{Value, json};

const ID: &str = "0b8f9d4e-5a52-4f0e-9c52-0f4f5f0a1b2c";
const TIME: &str = "2026-12-21T12:00:00Z";

// The old bodies are {"lines": [...]} and {"items": [...]}, the methods give the lists themselves.
#[test]
fn values_of_inventory() {
    let inventory = load("inventory");
    let recipes = answered(&inventory, "get", "/internal/recipes", "200");
    let stock = answered(&inventory, "get", "/internal/stock-items", "200");
    assert_values_follow_the_contract(&[
        PortValue {
            name: "RecipeLine",
            schema: recipes["properties"]["lines"].clone(),
            sample: json!([{ "variant_id": "v1", "stock_item_id": ID, "quantity_milli": 250 }]),
            write_back: write_back::<Vec<RecipeLine>>,
        },
        PortValue {
            name: "StockItemView",
            schema: stock["properties"]["items"].clone(),
            sample: json!([{
                "id": ID,
                "name": "Pulpo",
                "unit": "g",
                "on_hand_milli": -500,
                "tracking": true,
                "supplier": {
                    "id": ID,
                    "name": "Mariscos Lugo",
                    "email": "pedidos@example.com",
                    "phone": "+34600000000",
                },
            }]),
            write_back: write_back::<Vec<StockItemView>>,
        },
    ]);
}

#[test]
fn values_of_procurement() {
    let procurement = load("procurement");
    assert_values_follow_the_contract(&[PortValue {
        name: "CostRefresh",
        schema: answered(&procurement, "post", "/internal/jobs/cost-refresh", "200"),
        sample: json!({ "job": "cost-refresh", "dishes": 42, "changed": 3 }),
        write_back: write_back::<CostRefresh>,
    }]);
}

// Without an old operation: join_confirmed_email gives a number.
#[test]
fn values_of_customers() {
    let customers = load("customers");
    assert_values_follow_the_contract(&[PortValue {
        name: "DataRequest",
        schema: answered(&customers, "post", "/internal/erasure-requests", "200"),
        sample: json!({
            "id": "r1",
            "kind": "erasure",
            "status": "waiting",
            "customer_name": "Ana",
            "requested_at": TIME,
            "due_at": TIME,
            "resolved_at": TIME,
            "note": "Open order",
        }),
        write_back: write_back::<DataRequest>,
    }]);
}

#[test]
fn values_of_notify() {
    let notify = load("notify");
    let mut direct = taken(&notify, "post", "/internal/notifications");
    // The plan adds the notice to the old address of an account.
    let templates = direct["properties"]["template"]["enum"].as_array_mut();
    let templates = templates.expect("the document lists the templates");
    templates.push(json!("customer_email_change_notice"));
    assert_eq!(templates.len(), 15);
    // Each template has its own variables, so the contract does not name them.
    direct["properties"]["variables"]["properties"] = json!({});

    let mut values = vec![
        PortValue {
            name: "DirectMessage",
            schema: direct,
            sample: json!({
                "template": "customer_password_reset",
                "channel": "email",
                "to": "ana@example.com",
                "locale": "gl",
                "variables": { "name": "Ana", "link": "https://example.com/r/1" },
            }),
            write_back: write_back::<DirectMessage>,
        },
        PortValue {
            name: "SupplierMessage",
            schema: taken(&notify, "post", "/internal/messages"),
            sample: json!({
                "channel": "whatsapp",
                "to": "+34600000000",
                "subject": "Pedido 12",
                "text": "2 kg de pulpo",
            }),
            write_back: write_back::<SupplierMessage>,
        },
        PortValue {
            name: "CustomerData",
            schema: four_lists(["messages", "order_contacts", "consents", "devices"]),
            sample: json!({
                "messages": [{ "id": "m1", "channel": "email" }],
                "order_contacts": [{ "order_id": "o1" }],
                "consents": [{ "kind": "marketing", "is_given": true }],
                "devices": [{ "id": "d1" }],
            }),
            write_back: write_back::<CustomerData>,
        },
    ];
    for path in [
        "/internal/notifications",
        "/internal/messages",
        "/internal/review-messages",
    ] {
        // The old body is {"notification_id": "..."}, the methods give the id itself.
        let sent = answered(&notify, "post", path, "200");
        values.push(PortValue {
            name: "NotificationId",
            schema: sent["properties"]["notification_id"].clone(),
            sample: json!(ID),
            write_back: write_back::<NotificationId>,
        });
    }
    assert_values_follow_the_contract(&values);
}

// The old body is {"items": [...]}, the method gives the list itself.
#[test]
fn values_of_reports() {
    let reports = load("reports");
    let sales = answered(&reports, "get", "/internal/item-sales", "200");
    assert_values_follow_the_contract(&[PortValue {
        name: "ItemSales",
        schema: sales["properties"]["items"].clone(),
        sample: json!([{ "day": "2026-12-21", "variant_id": "v1", "name": "Pulpo", "qty": 12 }]),
        write_back: write_back::<Vec<ItemSales>>,
    }]);
}

// Without a body of their own: record_job_run gives nothing, is_enabled of FlagSource a bool.
#[test]
fn values_of_ops() {
    let ops = load("ops");
    let report = taken(&ops, "post", "/internal/job-runs");
    let close_day = "/internal/jobs/close-business-day";
    assert_values_follow_the_contract(&[
        PortValue {
            name: "NightlyJob",
            schema: report["properties"]["name"].clone(),
            sample: json!("weather-sync"),
            write_back: write_back::<NightlyJob>,
        },
        PortValue {
            name: "JobOutcome",
            schema: report["properties"]["status"].clone(),
            sample: json!("done"),
            write_back: write_back::<JobOutcome>,
        },
        PortValue {
            name: "ExportRequest",
            schema: taken(&ops, "post", "/ops/exports"),
            sample: json!({
                "venue_id": "venue-1",
                "kind": "stock",
                "requested_by": "s1",
                "rows": [["name", "on_hand"], ["Pulpo", "2,5"]],
            }),
            write_back: write_back::<ExportRequest>,
        },
        PortValue {
            name: "Export",
            schema: answered(&ops, "post", "/ops/exports", "201"),
            sample: json!({
                "id": "e1",
                "kind": "stock",
                "status": "ready",
                "url": "https://files.example.com/e1.csv",
                "expires_at": TIME,
            }),
            write_back: write_back::<Export>,
        },
        PortValue {
            name: "JobRun",
            schema: answered(&ops, "post", close_day, "200"),
            sample: json!({
                "name": "close-business-day",
                "run_key": "2026-12-20",
                "status": "done",
            }),
            write_back: write_back::<JobRun>,
        },
        PortValue {
            name: "ShareLink",
            schema: answered(&ops, "post", "/share-links", "201"),
            sample: json!({ "token": "abc", "expires_at": TIME }),
            write_back: write_back::<ShareLink>,
        },
        PortValue {
            name: "SharedRef",
            schema: answered(&ops, "get", "/share-links/{token}", "200"),
            sample: json!({ "kind": "shopping_list", "ref_id": "venue-1" }),
            write_back: write_back::<SharedRef>,
        },
    ]);
}

/// The old body names neither the lists nor the fields of a row. The plan names the lists.
fn four_lists(names: [&str; 4]) -> Value {
    let mut lists = json!({ "properties": {} });
    for name in names {
        let row = json!({ "type": "object", "properties": {} });
        lists["properties"][name] = json!({ "type": "array", "items": row });
    }
    only(&lists, &names)
}
