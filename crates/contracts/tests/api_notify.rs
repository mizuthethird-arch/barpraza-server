//! The contract of promo codes, alerts and push messages.

mod common;

use common::{
    accept, answer_schema, assert_has_all, assert_no_skeleton, assert_refused, event,
    event_operations, keys, load, operation, operation_named, request_schema, schema,
    schema_reference, statuses,
};
use serde_json::{Value, json};

// T227 promo codes

#[test]
fn t227_promo_codes_contract_the_owner_creates_a_code_and_a_duplicate_answers_409() {
    let growth = load("growth");
    let create = operation(&growth, "post", "/promotions");
    assert_eq!(create["x-access"], "admin:growth.manage");
    assert_no_skeleton(create, "the new code");
    assert_eq!(statuses(create), ["201", "400", "401", "403", "409"]);
    let input = schema(&growth, "PromotionInput");
    assert_eq!(input["required"], json!(["code", "kind", "value"]));
    assert_eq!(
        input["properties"]["kind"]["enum"],
        json!(["percent", "fixed"])
    );
}

#[test]
fn t227_promo_codes_contract_the_public_check_and_the_internal_evaluate_answer_the_same_discount() {
    let growth = load("growth");
    let check = operation(&growth, "post", "/orders/quote/promo");
    let evaluate = operation(&growth, "post", "/internal/promotions/evaluate");
    assert_eq!(check["x-access"], "pub");
    assert_eq!(evaluate["x-access"], "sys");
    assert_eq!(statuses(check), ["200", "400", "409"]);
    assert_eq!(statuses(evaluate), ["200", "400", "401", "403", "409"]);
    assert_eq!(
        schema(&growth, "PromoDiscount")["required"],
        json!(["promotion_id", "code", "discount_cents", "total_cents"])
    );
    assert_eq!(growth.raw["info"]["version"], "0.8.0");
}

#[test]
fn t227_promo_codes_contract_the_quote_takes_a_promo_code_and_answers_the_discount_and_its_warnings()
 {
    let ordering = load("ordering");
    assert_has_all(
        &keys(&schema(&ordering, "QuoteRequest")["properties"]),
        &["promo_code"],
        "QuoteRequest",
    );
    assert_eq!(
        schema(&ordering, "OrderQuote")["required"],
        json!([
            "items",
            "subtotal_cents",
            "discount_cents",
            "total_cents",
            "pickup_at",
            "warnings",
        ])
    );
}

#[test]
fn t227_promo_codes_contract_order_created_tells_growth_which_promotion_the_order_used() {
    let mut data = json!({
        "order_id": "o-1",
        "number": 7,
        "channel": "app",
        "total_cents": 900,
        "pickup_at": "2026-12-21T12:00:00.000Z",
        "promotion_id": "5c2f1f0e-7a3b-4f43-8a54-2d7f3f1c9b10",
        "discount_cents": 100,
    });
    let created = event("order.created", "ordering", &data);
    let accepted = accept("order.created", &created, "with a promotion");
    assert_eq!(accepted.data["discount_cents"], 100);

    data["discount_cents"] = json!("1");
    let created = event("order.created", "ordering", &data);
    assert_refused("order.created", &created, "a discount as text");
}

// notify T214 alert rules

#[test]
fn notify_t214_alert_rules_getalertrules_answers_the_alertrules_list_to_staff_with_orders_view() {
    let notify = load("notify");
    let rules = operation(&notify, "get", "/alert-rules");
    assert_no_skeleton(rules, "the alert rules");
    assert_eq!(rules["x-access"], "admin:orders.view");
    assert_eq!(*answer_schema(rules, "200"), schema_reference("AlertRules"));
    assert_has_all(&statuses(rules), &["401", "403"], "the alert rules");
}

#[test]
fn notify_t214_alert_rules_alertrule_names_the_event_channel_threshold_roles_and_switch() {
    let notify = load("notify");
    let rule = schema(&notify, "AlertRule");
    assert_eq!(
        rule["required"],
        json!([
            "id",
            "event",
            "channel",
            "threshold_min",
            "roles",
            "enabled"
        ])
    );
    assert_eq!(
        rule["properties"]["event"]["enum"],
        json!([
            "order.created",
            "order.late",
            "stock.low",
            "print.failed",
            "customer.erasure_requested",
            "reservation.created",
        ])
    );
    assert_eq!(
        rule["properties"]["channel"]["enum"],
        json!(["sound", "push"])
    );
    assert_eq!(rule["additionalProperties"], false);
    assert_eq!(
        schema(&notify, "AlertRules")["required"],
        json!(["rules", "quiet_hours"])
    );
}

// alert.raised

#[test]
fn alert_raised_event_carries_a_late_order_with_its_number_and_minutes() {
    let data = json!({
        "kind": "late_order",
        "roles": ["owner", "staff"],
        "order_id": "o-1",
        "number": 45,
        "minutes": 12,
    });
    accept("alert.raised", &alert(&data), "a late order");
}

#[test]
fn alert_raised_event_carries_a_low_stock_alert_for_the_owner() {
    let data = json!({ "kind": "low_stock", "roles": ["owner"], "stock_item_id": "s-1" });
    accept("alert.raised", &alert(&data), "low stock");
}

#[test]
fn alert_raised_event_refuses() {
    let rows = [
        (
            "an unknown kind",
            json!({ "kind": "other", "roles": ["owner"] }),
        ),
        ("no roles", json!({ "kind": "low_stock" })),
        (
            "extra fields",
            json!({ "kind": "low_stock", "roles": ["owner"], "email": "a@b.test" }),
        ),
    ];
    for (what, data) in rows {
        assert_refused("alert.raised", &alert(&data), what);
    }
}

#[test]
fn alert_raised_event_is_published_by_notify_and_consumed_by_realtime() {
    assert_eq!(
        event_operations("alert.raised"),
        [
            "notifyPublishAlertRaised:send",
            "realtimeConsumeAlertRaised:receive",
        ]
    );
}

fn alert(data: &Value) -> Value {
    event("alert.raised", "notify", data)
}

// notify T212 web push

#[test]
fn notify_t212_web_push_getpushvapidkey_is_public_and_answers_the_public_key() {
    let notify = load("notify");
    let key = operation_named(&notify, "getPushVapidKey");
    assert_no_skeleton(key, "getPushVapidKey");
    assert_eq!(key["x-access"], "pub");
    assert_eq!(*answer_schema(key, "200"), schema_reference("VapidKey"));
    assert_eq!(
        schema(&notify, "VapidKey")["required"],
        json!(["public_key"])
    );
}

#[test]
fn notify_t212_web_push_postpushsubscriptions_takes_a_pushsubscriptionrequest_and_answers_201_with_an_id()
 {
    let notify = load("notify");
    let subscribe = operation_named(&notify, "postPushSubscriptions");
    assert_no_skeleton(subscribe, "postPushSubscriptions");
    assert_eq!(subscribe["x-access"], "pub");
    assert_eq!(
        *request_schema(subscribe),
        schema_reference("PushSubscriptionRequest")
    );
    assert_eq!(
        *answer_schema(subscribe, "201"),
        schema_reference("PushSubscription")
    );
    assert_has_all(
        &statuses(subscribe),
        &["400", "401", "403", "404"],
        "postPushSubscriptions",
    );
}

#[test]
fn notify_t212_web_push_pushsubscriptionrequest_names_the_kind_the_browser_subscription_and_the_guest_proof()
 {
    let notify = load("notify");
    let request = schema(&notify, "PushSubscriptionRequest");
    assert_eq!(request["required"], json!(["kind", "subscription"]));
    assert_eq!(
        keys(&request["properties"]),
        [
            "kind",
            "locale",
            "order_id",
            "subscription",
            "tracking_token"
        ]
    );
    assert_eq!(request["additionalProperties"], false);
}

#[test]
fn notify_t212_web_push_deletepushsubscriptionsbyid_answers_204_and_404() {
    let notify = load("notify");
    let delete = operation_named(&notify, "deletePushSubscriptionsById");
    assert_no_skeleton(delete, "deletePushSubscriptionsById");
    assert_eq!(delete["x-access"], "pub");
    assert_has_all(
        &statuses(delete),
        &["204", "404"],
        "deletePushSubscriptionsById",
    );
}

#[test]
fn notify_t212_web_push_order_created_accepts_an_optional_tracking_token_hash_and_still_accepts_the_old_payload()
 {
    let mut data = json!({
        "order_id": "ord-1",
        "number": 1,
        "channel": "pwa",
        "total_cents": 1200,
        "pickup_at": "2026-12-07T12:30:00.000Z",
    });
    let old = event("order.created", "ordering", &data);
    accept("order.created", &old, "the old payload");

    let hash = "a".repeat(64);
    data["tracking_token_hash"] = json!(hash);
    let with_hash = event("order.created", "ordering", &data);
    let accepted = accept("order.created", &with_hash, "with the hash");
    assert_eq!(accepted.data["tracking_token_hash"], hash);
}
