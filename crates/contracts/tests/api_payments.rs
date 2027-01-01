//! The contract of the payments: history, online payments, the overpay check and refunds.

mod common;

use common::{
    Sample, accept, answer_schema, assert_events_follow_the_contract, assert_has_all,
    assert_needs_idempotency_key, assert_no_event, assert_no_skeleton, assert_refused,
    assert_structs_refuse_by_themselves, asyncapi, event, keys, load, minor_version, operation,
    parameter, parameters, schema, statuses, texts,
};
use serde_json::{Value, json};

// T134 GET /internal/payments/history

#[test]
fn t134_get_internal_payments_history_moves_payments_yaml_to_0_6_0_or_later() {
    assert!(minor_version(&load("payments")) >= 6);
}

#[test]
fn t134_get_internal_payments_history_is_for_services_only_and_pages_by_cursor() {
    let payments = load("payments");
    let history = operation(&payments, "get", "/internal/payments/history");
    assert_eq!(history["x-access"], "sys");
    assert_no_skeleton(history, "the history");
    let mut parameters = parameters(history);
    parameters.sort();
    assert_eq!(parameters, ["query:after", "query:limit"]);
    let limit = &parameter(history, "limit")["schema"];
    assert_eq!(limit["maximum"], 500);
    assert_eq!(limit["default"], 500);
}

#[test]
fn t134_get_internal_payments_history_answers_a_page_of_payments_with_their_refunds() {
    let payments = load("payments");
    let history = operation(&payments, "get", "/internal/payments/history");
    assert_eq!(
        answer_schema(history, "200")["$ref"],
        "#/components/schemas/PaymentHistoryPage"
    );
    let page = &schema(&payments, "PaymentHistoryPage")["properties"];
    assert_eq!(keys(page), ["next_cursor", "payments"]);
    assert_eq!(
        page["payments"]["items"]["$ref"],
        "#/components/schemas/PaymentHistoryEntry"
    );
    let entry = schema(&payments, "PaymentHistoryEntry");
    assert_eq!(
        keys(&entry["properties"]),
        [
            "amount_cents",
            "business_date",
            "change_cents",
            "created_at",
            "method",
            "order_id",
            "payment_id",
            "refunds",
            "venue_id",
        ]
    );
    let refund = schema(&payments, "PaymentHistoryRefund");
    assert_eq!(
        keys(&refund["properties"]),
        ["amount_cents", "business_date", "created_at", "refund_id"]
    );
    assert_eq!(entry["additionalProperties"], false);
    assert_eq!(refund["additionalProperties"], false);
}

#[test]
fn t134_get_internal_payments_history_refuses_a_missing_token_a_staff_cookie_and_a_bad_page_request()
 {
    let payments = load("payments");
    let history = operation(&payments, "get", "/internal/payments/history");
    assert_has_all(&statuses(history), &["401", "403", "422"], "the history");
}

// T222 online payments contract

#[test]
fn t222_online_payments_contract_serves_the_payment_session_of_an_order_to_anyone_no_longer_a_skeleton()
 {
    let payments = load("payments");
    let intent = operation(&payments, "post", "/orders/{id}/payment-intent");
    assert_eq!(intent["x-access"], "pub");
    assert_no_skeleton(intent, "the payment session");
    assert_eq!(statuses(intent), ["200", "404"]);
    let session = schema(&payments, "PaymentSession");
    assert_eq!(
        session["required"],
        json!([
            "session_id",
            "order_id",
            "status",
            "amount_cents",
            "currency",
            "redirect_url",
        ])
    );
    assert_eq!(session["properties"]["currency"]["enum"], json!(["EUR"]));
}

#[test]
fn t222_online_payments_contract_takes_the_signed_webhook_of_the_payments_simulator_only() {
    let payments = load("payments");
    let hook = operation(&payments, "post", "/webhooks/payments/{provider}");
    assert_eq!(hook["x-access"], "hook");
    assert_no_skeleton(hook, "the webhook");
    assert_eq!(
        parameter(hook, "provider")["schema"]["enum"],
        json!(["sim"])
    );
    assert_eq!(
        parameter(hook, "X-Sim-Signature")["schema"]["pattern"],
        "^t=[0-9]+,v1=[0-9a-f]{64}$"
    );
    assert_eq!(statuses(hook), ["200", "400", "401", "404"]);
    let body = schema(&payments, "PaymentWebhook");
    assert_eq!(body["required"], json!(["id", "type", "created", "data"]));
    assert_eq!(
        body["properties"]["type"]["enum"],
        json!(["payment.succeeded", "payment.failed", "refund.succeeded"])
    );
    assert_eq!(
        schema(&payments, "OnlineMethod")["enum"],
        json!(["card", "bizum", "wallet"])
    );
}

#[test]
fn t222_online_payments_contract_stores_online_methods_on_payments_and_refunds_but_takes_only_counter_methods_by()
 {
    let payments = load("payments");
    assert_eq!(
        schema(&payments, "PaymentMethod")["enum"],
        json!(["cash", "card_terminal"])
    );
    assert_eq!(
        schema(&payments, "StoredPaymentMethod")["enum"],
        json!([
            "cash",
            "card_terminal",
            "card_online",
            "bizum",
            "wallet",
            "gift_card",
        ])
    );
}

#[test]
fn t222_online_payments_contract_refunds_online_payments_through_the_provider_and_answers_its_failure()
 {
    let payments = load("payments");
    let refunds = operation(&payments, "post", "/payments/{id}/refunds");
    assert_has_all(&statuses(refunds), &["502"], "the refunds");
    let version = payments.raw["info"]["version"].as_str().unwrap_or_default();
    assert!(version.starts_with("0."), "version {version}");
}

#[test]
fn t222_online_payments_contract_lets_a_customer_place_an_order_to_pay_online_at_the_counter_by_default()
 {
    let ordering = load("ordering");
    let place = &schema(&ordering, "PlaceOrder")["allOf"][1];
    let mode = &place["properties"]["payment_mode"];
    assert_eq!(mode["enum"], json!(["at_pickup", "online"]));
    assert_eq!(mode["default"], "at_pickup");
    assert_eq!(ordering.raw["info"]["version"], "0.17.0");
}

#[test]
fn t222_online_payments_contract_payment_requested_asks_payments_for_a_session_of_whole_cents() {
    let requested = |producer: &str, data: &Value| event("payment.requested", producer, data);

    let data = json!({ "order_id": "ord-1", "amount_cents": 1250 });
    let accepted = accept("payment.requested", &requested("ordering", &data), "1250");
    assert_eq!(accepted.data, data);

    let nothing = json!({ "order_id": "ord-1", "amount_cents": 0 });
    let nothing = requested("ordering", &nothing);
    assert_refused("payment.requested", &nothing, "0 cents");
    let from_payments = requested("payments", &data);
    assert_refused("payment.requested", &from_payments, "from payments");
}

#[test]
fn t222_online_payments_contract_payment_refund_requested_names_the_payment_the_amount_and_why() {
    let data = json!({
        "order_id": "ord-1",
        "payment_id": "pay-1",
        "amount_cents": 1250,
        "reason": "payment_after_timeout",
    });
    let full = event("payment.refund_requested", "ordering", &data);
    let accepted = accept("payment.refund_requested", &full, "with a reason");
    assert_eq!(accepted.data, data);

    let data = json!({ "order_id": "ord-1", "payment_id": "pay-1", "amount_cents": 1250 });
    let without_reason = event("payment.refund_requested", "ordering", &data);
    assert_refused("payment.refund_requested", &without_reason, "no reason");
}

// T130 POST /orders/{id}/payments overpay check

#[test]
fn t130_post_orders_id_payments_overpay_check_says_422_is_a_payment_above_what_is_left_to_pay() {
    assert_payment_refusal_says("422", "above");
    assert_payment_refusal_says("422", "idempotency_key_reused");
}

#[test]
fn t130_post_orders_id_payments_overpay_check_says_404_is_an_unknown_order() {
    assert_payment_refusal_says("404", "unknown order");
}

#[test]
fn t130_post_orders_id_payments_overpay_check_says_503_is_an_order_total_that_could_not_be_verified()
 {
    assert_payment_refusal_says("503", "order_total_unavailable");
}

/// The description of a refusal of POST /orders/{id}/payments contains the words.
fn assert_payment_refusal_says(status: &str, words: &str) {
    let payments = load("payments");
    let post = operation(&payments, "post", "/orders/{id}/payments");
    let description = &post["responses"][status]["description"];
    assert!(
        description
            .as_str()
            .is_some_and(|text| text.contains(words)),
        "{status} does not say {words}: {description}"
    );
}

// T132 payments refunds

#[test]
fn t132_payments_refunds_has_post_payments_id_refunds_for_payments_refund_no_longer_a_skeleton() {
    let payments = load("payments");
    let refunds = operation(&payments, "post", "/payments/{id}/refunds");
    assert_eq!(refunds["x-access"], "admin:payments.refund");
    assert_no_skeleton(refunds, "the refunds");
}

#[test]
fn t132_payments_refunds_asks_an_idempotency_key_and_answers_the_refusals_a_caller_must_handle() {
    let payments = load("payments");
    let refunds = operation(&payments, "post", "/payments/{id}/refunds");
    assert_needs_idempotency_key(refunds, "the refunds");
    assert_has_all(
        &statuses(refunds),
        &["201", "400", "401", "403", "404", "409", "422"],
        "the refunds",
    );
}

#[test]
fn t132_payments_refunds_takes_whole_cents_and_a_reason() {
    let payments = load("payments");
    let input = schema(&payments, "RefundInput");
    assert_eq!(input["required"], json!(["amount_cents", "reason"]));
    assert_eq!(input["properties"]["reason"]["maxLength"], 200);
}

#[test]
fn t132_payments_refunds_shows_who_refunded_what_when_and_why() {
    let payments = load("payments");
    assert_eq!(
        schema(&payments, "Refund")["required"],
        json!([
            "id",
            "payment_id",
            "order_id",
            "method",
            "amount_cents",
            "reason",
            "refunded_by",
            "refunded_by_name",
            "created_at",
        ])
    );
}

#[test]
fn t132_payments_refunds_lets_a_payment_and_an_order_say_how_much_was_refunded() {
    let payments = load("payments");
    for name in ["Payment", "OrderPayments"] {
        let required = texts(&schema(&payments, name)["required"]);
        assert_has_all(&required, &["refunded_cents"], name);
    }
}

#[test]
fn t132_payments_refunds_publishes_payment_refunded_with_the_order_and_the_method() {
    let message = &asyncapi()["components"]["messages"]["payment.refunded"];
    assert_eq!(
        message["payload"]["properties"]["data"]["required"],
        json!([
            "refund_id",
            "payment_id",
            "order_id",
            "method",
            "amount_cents",
        ])
    );
}

// The events of the payments

#[test]
fn payment_events_follow_the_contract() {
    assert_events_follow_the_contract(&payment_events());
}

#[test]
fn payment_events_have_structs_that_refuse_by_themselves() {
    assert_structs_refuse_by_themselves(
        "payment_events_have_structs_that_refuse_by_themselves",
        &payment_events(),
    );
}

#[test]
fn payment_events_do_not_know_the_webhook_type_refund_succeeded() {
    assert_no_event("refund.succeeded");
}

fn payment_events() -> [Sample; 5] {
    [
        Sample {
            event_type: "payment.succeeded",
            producer: "payments",
            data: json!({
                "payment_id": "pay-1",
                "order_id": "ord-1",
                "method": "cash",
                "amount_cents": 1250,
            }),
            optional: &[],
            nullable: &[],
            not_negative: &[],
        },
        Sample {
            event_type: "payment.refunded",
            producer: "payments",
            data: json!({
                "refund_id": "ref-1",
                "payment_id": "pay-1",
                "order_id": "ord-1",
                "method": "cash",
                "amount_cents": 1250,
            }),
            optional: &[],
            nullable: &[],
            not_negative: &[],
        },
        Sample {
            event_type: "payment.failed",
            producer: "payments",
            data: json!({
                "payment_id": "pay-1",
                "order_id": "ord-1",
                "reason": "card declined",
            }),
            optional: &[],
            nullable: &["/data/reason"],
            not_negative: &[],
        },
        Sample {
            event_type: "payment.requested",
            producer: "ordering",
            data: json!({ "order_id": "ord-1", "amount_cents": 1250 }),
            optional: &[],
            nullable: &[],
            not_negative: &["/data/amount_cents"],
        },
        Sample {
            event_type: "payment.refund_requested",
            producer: "ordering",
            data: json!({
                "order_id": "ord-1",
                "payment_id": "pay-1",
                "amount_cents": 1250,
                "reason": "payment_after_timeout",
            }),
            optional: &[],
            nullable: &[],
            not_negative: &["/data/amount_cents"],
        },
    ]
}
