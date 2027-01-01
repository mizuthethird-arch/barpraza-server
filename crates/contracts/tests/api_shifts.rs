//! The contract of the saved cards, the shifts, and the split, comps and bill of an order.

mod common;

use common::{
    Sample, accept, assert_events_follow_the_contract, assert_has_all,
    assert_needs_idempotency_key, assert_no_event, assert_no_skeleton, assert_refused,
    assert_structs_refuse_by_themselves, asyncapi, event, keys, load, minor_version, operation,
    schema, statuses, texts,
};
use serde_json::json;

// T224 saved cards contract

#[test]
fn t224_saved_cards_contract_payments_opens_the_setup_session_of_the_signed_in_customer() {
    let payments = load("payments");
    let setup = operation(&payments, "post", "/me/payment-methods/setup");
    assert_eq!(setup["x-access"], "auth");
    assert_no_skeleton(setup, "the setup");
    assert_eq!(statuses(setup), ["201", "401", "503"]);
    assert_eq!(
        schema(&payments, "CardSetup")["required"],
        json!(["setup_id", "redirect_url"])
    );
    assert_eq!(payments.raw["info"]["version"], "0.11.0");
}

#[test]
fn t224_saved_cards_contract_the_setup_webhook_carries_only_the_provider_reference_brand_and_last_4()
 {
    let payments = load("payments");
    let setup = &schema(&payments, "SetupWebhook")["properties"];
    assert_eq!(setup["type"]["enum"], json!(["setup.succeeded"]));
    let card = &setup["data"]["properties"]["payment_method"];
    assert_eq!(card["required"], json!(["id", "brand", "last4"]));
    assert_eq!(card["properties"]["last4"]["pattern"], "^[0-9]{4}$");
}

#[test]
fn t224_saved_cards_contract_payments_lists_and_removes_the_saved_cards_of_the_signed_in_customer()
{
    let payments = load("payments");
    let list = operation(&payments, "get", "/me/payment-methods");
    let remove = operation(&payments, "delete", "/me/payment-methods/{id}");
    assert_eq!(list["x-access"], "auth");
    assert_eq!(remove["x-access"], "auth");
    assert_eq!(statuses(list), ["200", "401"]);
    assert_eq!(statuses(remove), ["204", "401", "404"]);
    assert_eq!(
        schema(&payments, "SavedPaymentMethod")["required"],
        json!(["id", "brand", "last4", "created_at"])
    );
}

#[test]
fn t224_saved_cards_contract_payment_method_saved_comes_from_payments_with_no_card_number() {
    let mut data = json!({
        "customer_id": "user-1",
        "provider_pm_id": "pm_1",
        "brand": "visa",
        "last4": "4242",
    });
    let saved = event("payment_method.saved", "payments", &data);
    let accepted = accept("payment_method.saved", &saved, "from payments");
    assert_eq!(accepted.data, data);

    data["number"] = json!("4242424242424242");
    let with_number = event("payment_method.saved", "payments", &data);
    assert_refused("payment_method.saved", &with_number, "with a card number");
}

#[test]
fn t224_saved_cards_contract_payment_method_removed_comes_from_payments() {
    let data = json!({ "customer_id": "user-1", "provider_pm_id": "pm_1" });
    let removed = event("payment_method.removed", "payments", &data);
    let accepted = accept("payment_method.removed", &removed, "from payments");
    assert_eq!(accepted.data, data);

    let from_customers = event("payment_method.removed", "customers", &data);
    assert_refused("payment_method.removed", &from_customers, "from customers");
}

// T133 payments shifts

#[test]
fn t133_payments_shifts_has_payments_yaml_at_0_5_0_or_later() {
    assert!(minor_version(&load("payments")) >= 5);
}

#[test]
fn t133_payments_shifts_has_for_shifts_manage_no_longer_a_skeleton() {
    let payments = load("payments");
    let rows = [
        ("/shifts/current", "get"),
        ("/shifts", "post"),
        ("/shifts/{id}/close", "post"),
    ];
    for (path, method) in rows {
        let operation = operation(&payments, method, path);
        let name = format!("{method} {path}");
        assert_eq!(operation["x-access"], "admin:shifts.manage", "{name}");
        assert_no_skeleton(operation, &name);
    }
}

#[test]
fn t133_payments_shifts_asks_an_idempotency_key_to_open_and_to_close_a_shift() {
    let payments = load("payments");
    for path in ["/shifts", "/shifts/{id}/close"] {
        assert_needs_idempotency_key(operation(&payments, "post", path), path);
    }
}

#[test]
fn t133_payments_shifts_answers_the_refusals_a_caller_must_handle() {
    assert_answers(
        "post",
        "/shifts",
        &["201", "400", "401", "403", "409", "422"],
    );
    assert_answers(
        "post",
        "/shifts/{id}/close",
        &["200", "400", "401", "403", "404", "409", "422"],
    );
    assert_answers("get", "/shifts/current", &["200", "401", "403"]);
}

#[test]
fn t133_payments_shifts_opens_with_a_float_and_closes_with_counted_cash_and_an_optional_note() {
    let payments = load("payments");
    let open = schema(&payments, "ShiftOpenInput");
    assert_eq!(open["required"], json!(["float_cents"]));
    let close = schema(&payments, "ShiftCloseInput");
    assert_eq!(close["required"], json!(["counted_cash_cents"]));
    assert_eq!(close["properties"]["note"]["maxLength"], 200);
}

#[test]
fn t133_payments_shifts_shows_the_float_the_totals_by_method_and_the_cash_count_of_a_shift() {
    let payments = load("payments");
    assert_eq!(
        schema(&payments, "Shift")["required"],
        json!([
            "id",
            "business_date",
            "status",
            "opened_by",
            "opened_by_name",
            "opened_at",
            "float_cents",
            "totals",
            "expected_cash_cents",
            "closed_by",
            "closed_by_name",
            "closed_at",
            "counted_cash_cents",
            "difference_cents",
            "note",
        ])
    );
    assert_eq!(
        schema(&payments, "ShiftTotals")["required"],
        json!([
            "cash_cents",
            "card_terminal_cents",
            "comped_cents",
            "cash_refunded_cents",
            "card_terminal_refunded_cents",
        ])
    );
    assert_eq!(
        schema(&payments, "CurrentShift")["required"],
        json!(["shift"])
    );
}

// T131 payments split, comps and bill

#[test]
fn t131_payments_split_comps_and_bill_has_for_and_is_no_longer_a_skeleton() {
    let payments = load("payments");
    let rows = [
        ("/orders/{id}/bill", "get", "admin:payments.collect"),
        ("/orders/{id}/split", "post", "admin:payments.collect"),
        ("/orders/{id}/split", "delete", "admin:payments.collect"),
        ("/orders/{id}/comps", "post", "admin:payments.comp"),
    ];
    for (path, method, access) in rows {
        let operation = operation(&payments, method, path);
        let name = format!("{method} {path}");
        assert_eq!(operation["x-access"], access, "{name}");
        assert_no_skeleton(operation, &name);
    }
}

#[test]
fn t131_payments_split_comps_and_bill_asks_an_idempotency_key_for_split_and_comps() {
    let payments = load("payments");
    for path in ["/orders/{id}/split", "/orders/{id}/comps"] {
        assert_needs_idempotency_key(operation(&payments, "post", path), path);
    }
}

#[test]
fn t131_payments_split_comps_and_bill_answers_the_refusals_a_caller_must_handle() {
    for path in ["/orders/{id}/split", "/orders/{id}/comps"] {
        assert_answers(
            "post",
            path,
            &["201", "400", "401", "403", "404", "409", "422", "503"],
        );
    }
    assert_answers("post", "/orders/{id}/payments", &["409"]);
}

#[test]
fn t131_payments_split_comps_and_bill_has_three_split_modes_and_three_comp_kinds() {
    let payments = load("payments");
    for name in ["SplitInput", "CompInput"] {
        let choices = schema(&payments, name)["oneOf"].as_array();
        assert_eq!(choices.map(Vec::len), Some(3), "{name}");
    }
    assert_eq!(
        schema(&payments, "CompReason")["enum"],
        json!(["regular_customer", "long_wait", "bar_error", "staff"])
    );
}

#[test]
fn t131_payments_split_comps_and_bill_lets_a_payment_name_the_split_part_it_settles() {
    let payments = load("payments");
    let input = keys(&schema(&payments, "PaymentInput")["properties"]);
    assert_has_all(&input, &["split_part_id"], "PaymentInput");
    let payment = texts(&schema(&payments, "Payment")["required"]);
    assert_has_all(&payment, &["split_part_id"], "Payment");
}

#[test]
fn t131_payments_split_comps_and_bill_shows_the_total_paid_comped_and_due_of_a_bill_with_its_lines_and_open_split()
 {
    let payments = load("payments");
    assert_eq!(
        schema(&payments, "Bill")["required"],
        json!([
            "order_id",
            "total_cents",
            "paid_cents",
            "comped_cents",
            "due_cents",
            "items",
            "comps",
            "split",
        ])
    );
}

#[test]
fn t131_payments_split_comps_and_bill_publishes_payment_comped_from_payments_for_ordering_and_reports()
 {
    let document = asyncapi();
    assert_has_all(
        &keys(&document["channels"]),
        &["payment.comped"],
        "the channels",
    );
    assert_has_all(
        &keys(&document["operations"]),
        &[
            "paymentsPublishPaymentComped",
            "orderingConsumePaymentComped",
            "reportsConsumePaymentComped",
        ],
        "the operations",
    );
    let message = &document["components"]["messages"]["payment.comped"];
    assert_eq!(
        message["payload"]["properties"]["data"]["required"],
        json!([
            "comp_id",
            "order_id",
            "kind",
            "amount_cents",
            "reason",
            "settled",
        ])
    );
}

/// An operation of payments declares all of these statuses.
fn assert_answers(method: &str, path: &str, wanted: &[&str]) {
    let payments = load("payments");
    let found = statuses(operation(&payments, method, path));
    assert_has_all(&found, wanted, &format!("{method} {path}"));
}

// The events of the shifts, comps, saved cards and gift cards

#[test]
fn shift_events_follow_the_contract() {
    assert_events_follow_the_contract(&shift_events());
}

#[test]
fn shift_events_have_structs_that_refuse_by_themselves() {
    assert_structs_refuse_by_themselves(
        "shift_events_have_structs_that_refuse_by_themselves",
        &shift_events(),
    );
}

#[test]
fn shift_events_do_not_know_the_webhook_type_setup_succeeded() {
    assert_no_event("setup.succeeded");
}

fn shift_events() -> [Sample; 5] {
    [
        Sample {
            event_type: "shift.closed",
            producer: "payments",
            data: json!({
                "shift_id": "shift-1",
                "expected_cash_cents": 25000,
                "counted_cash_cents": 24950,
            }),
            optional: &[],
            nullable: &[],
            not_negative: &[],
        },
        Sample {
            event_type: "payment.comped",
            producer: "payments",
            data: json!({
                "comp_id": "comp-1",
                "order_id": "ord-1",
                "kind": "amount",
                "amount_cents": 300,
                "reason": "long_wait",
                "settled": false,
            }),
            optional: &[],
            nullable: &[],
            not_negative: &[],
        },
        Sample {
            event_type: "payment_method.saved",
            producer: "payments",
            data: json!({
                "customer_id": "user-1",
                "provider_pm_id": "pm_1",
                "brand": "visa",
                "last4": "4242",
            }),
            optional: &[],
            nullable: &["/data/customer_id"],
            not_negative: &[],
        },
        Sample {
            event_type: "payment_method.removed",
            producer: "payments",
            data: json!({ "customer_id": "user-1", "provider_pm_id": "pm_1" }),
            optional: &[],
            nullable: &["/data/customer_id"],
            not_negative: &[],
        },
        Sample {
            event_type: "gift_card.paid",
            producer: "payments",
            data: json!({
                "gift_card_id": "gift-1",
                "payment_id": "pay-1",
                "amount_cents": 2500,
            }),
            optional: &[],
            nullable: &[],
            not_negative: &[],
        },
    ]
}
