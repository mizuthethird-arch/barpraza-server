//! The contract of approvals, second factors, alerts, stations, rota and tips, and of the routes
//! of reservations, gift cards, sync and analytics.

mod common;

use common::{
    accept, assert_access, assert_answers, assert_closed, assert_has_all, assert_refused, event,
    fits_pattern, items_sent, keys, load, operation, schema, statuses,
};
use serde_json::{Value, json};

// The routes of approvals, second factors, alerts, stations, rota and tips

const TAKE: &str = "admin:orders.take";
const VIEW: &str = "admin:orders.view";
const BUMP: &str = "admin:console.status";
const SCHEDULE: &str = "admin:schedule.manage";
const OWN: &str = "admin:timeclock.self";

/// Service, method, path, access, status and the schema of the answer.
#[rustfmt::skip]
const ANSWERS: [[&str; 6]; 24] = [
    ["identity", "get", "/me/mfa", "auth", "200", "MfaState"],
    ["identity", "post", "/me/mfa/totp", "auth", "200", "TotpEnrolment"],
    ["identity", "post", "/me/mfa/totp/confirm", "auth", "200", "RecoveryCodes"],
    ["identity", "post", "/me/mfa/recovery-codes", "auth", "200", "RecoveryCodes"],
    ["identity", "post", "/me/passkeys", "auth", "201", "Passkey"],
    ["ops", "get", "/approvals", "admin:audit.view", "200", "ApprovalList"],
    ["ops", "post", "/approvals", TAKE, "201", "ApprovalRequested"],
    ["ops", "post", "/approvals/{id}/decide", TAKE, "200", "Approval"],
    ["payments", "post", "/internal/orders/{id}/comps", "sys", "201", "Comp"],
    ["notify", "get", "/alert-rules", VIEW, "200", "AlertRules"],
    ["notify", "put", "/alert-rules", "admin:settings.manage", "200", "AlertRules"],
    ["hardware", "get", "/stations", VIEW, "200", "Stations"],
    ["hardware", "put", "/stations", "admin:hardware.manage", "200", "Stations"],
    ["hardware", "get", "/stations/{id}/queue", VIEW, "200", "StationQueue"],
    ["staffing", "get", "/rota", SCHEDULE, "200", "Rota"],
    ["staffing", "put", "/rota", SCHEDULE, "200", "Rota"],
    ["staffing", "get", "/me/rota", OWN, "200", "MyRota"],
    ["staffing", "post", "/me/rota/calendar", OWN, "201", "CalendarFeed"],
    ["staffing", "get", "/me/tips", OWN, "200", "MyTips"],
    ["staffing", "get", "/tips/pools", SCHEDULE, "200", "TipPoolList"],
    ["staffing", "post", "/tips/pools", SCHEDULE, "201", "TipPool"],
    ["staffing", "patch", "/tips/pools/{id}", SCHEDULE, "200", "TipPool"],
    ["staffing", "post", "/tips/pools/{id}/close", SCHEDULE, "200", "TipPool"],
    ["growth", "get", "/promotions", "admin:growth.manage", "200", "PromotionList"],
];

#[test]
fn the_routes_of_approvals_second_factors_alerts_stations_rota_and_tips_is_for_and_answers() {
    for [service, method, path, access, status, answer] in ANSWERS {
        let document = load(service);
        let what = format!("{service} {method} {path}");
        let operation = operation(&document, method, path);
        assert_access(operation, access, &what);
        assert_answers(operation, &[status], answer);
        assert_closed(schema(&document, answer), &what);
    }
}

#[test]
#[rustfmt::skip]
fn the_routes_of_approvals_second_factors_alerts_stations_rota_and_tips_is_for_and_answers_without_a_body() {
    let rows = [
        ["identity", "post", "/me/mfa/totp/disable", "auth"],
        ["identity", "delete", "/me/passkeys/{id}", "auth"],
        ["ordering", "post", "/internal/orders/{id}/cancel", "sys"],
        ["hardware", "post", "/stations/{id}/tickets/{ticketId}/bump", BUMP],
        ["hardware", "post", "/stations/{id}/tickets/{ticketId}/recall", BUMP],
    ];
    for [service, method, path, access] in rows {
        let document = load(service);
        let what = format!("{service} {method} {path}");
        let operation = operation(&document, method, path);
        assert_access(operation, access, &what);
        assert_has_all(&statuses(operation), &["204"], &what);
        assert_eq!(operation["responses"]["204"].get("content"), None, "{what}");
    }
}

#[test]
fn the_routes_of_approvals_second_factors_alerts_stations_rota_and_tips_opens_before_the_sign_in_and_limits_it()
 {
    let identity = load("identity");
    for path in ["/auth/passkey", "/auth/passkey/options"] {
        let operation = operation(&identity, "post", path);
        assert_access(operation, "pub", path);
        assert_has_all(&statuses(operation), &["429"], path);
    }
}

#[test]
fn the_routes_of_approvals_second_factors_alerts_stations_rota_and_tips_takes_the_second_factor_in_the_password()
 {
    let identity = load("identity");
    let login = schema(&identity, "LoginRequest");
    assert_eq!(login["required"], json!(["email", "password"]));
    let fields = keys(&login["properties"]);
    assert_has_all(&fields, &["code", "recovery_code"], "LoginRequest");
}

#[test]
fn the_routes_of_approvals_second_factors_alerts_stations_rota_and_tips_answers_a_wrong_pin_a_lock_an_old()
 {
    let ops = load("ops");
    assert_eq!(
        statuses(operation(&ops, "post", "/approvals/{id}/decide")),
        [
            "200", "400", "401", "403", "404", "409", "410", "423", "503"
        ]
    );
}

#[test]
fn the_routes_of_approvals_second_factors_alerts_stations_rota_and_tips_never_needs_a_pin_to_reject()
 {
    let ops = load("ops");
    let choices = &schema(&ops, "ApprovalDecision")["oneOf"];
    let approve = json!(["decision", "approver_id", "pin"]);
    assert_eq!(choices[0]["required"], approve);
    assert_eq!(choices[1]["required"], json!(["decision"]));
}

#[test]
fn the_routes_of_approvals_second_factors_alerts_stations_rota_and_tips_serves_the_calendar_feed_as_text()
 {
    let staffing = load("staffing");
    let feed = operation(&staffing, "get", "/rota/calendar/{file}");
    assert_access(feed, "pub", "the feed");
    let content = &feed["responses"]["200"]["content"];
    assert_eq!(keys(content), ["text/calendar"]);
}

/// Each text fits the pattern of a field of a schema, or it does not.
fn assert_pattern(service: &str, name: &str, field: &str, rows: &[(&str, bool)]) {
    let document = load(service);
    let field = &schema(&document, name)["properties"][field];
    for (text, is_valid) in rows {
        assert_eq!(fits_pattern(field, text), *is_valid, "{name}: {text}");
    }
}

#[test]
fn the_routes_of_approvals_second_factors_alerts_stations_rota_and_tips_takes_as_a_quiet_hour() {
    let rows = [
        ("23:30", true),
        ("07:00", true),
        ("24:00", false),
        ("7:00", false),
    ];
    assert_pattern("notify", "QuietHours", "from", &rows);
}

#[test]
fn the_routes_of_approvals_second_factors_alerts_stations_rota_and_tips_releases_contracts_0_85_0_with_every()
 {
    let rows = [
        ("identity", "0.7.0"),
        ("ops", "0.6.0"),
        ("ordering", "0.17.0"),
        ("payments", "0.11.0"),
        ("notify", "0.8.0"),
        ("hardware", "0.4.0"),
        ("staffing", "0.3.0"),
        ("growth", "0.8.0"),
    ];
    for (service, version) in rows {
        assert_eq!(load(service).raw["info"]["version"], version, "{service}");
    }
    // Cargo takes this version from the Cargo.toml of the crate contracts.
    assert_eq!(env!("CARGO_PKG_VERSION"), "0.85.0");
}

// The events

/// The event of a ticket whose line has one more field.
fn sent_with(name: &str, value: &str) -> Value {
    let mut ticket = ticket_of_a_table();
    ticket["items"][0][name] = json!(value);
    items_sent(Some(ticket))
}

fn ticket_of_a_table() -> Value {
    json!({
        "number": "7",
        "channel": "table",
        "table_label": "Mesa 4",
        "items": [{ "id": "l-1", "name": "Pulpo", "qty": 1, "note": null }],
    })
}

#[test]
fn the_events_names_the_dish_of_a_line_sent_to_the_kitchen_optionally() {
    let named = sent_with("product_id", "p-1");
    accept("order.items_sent", &named, "with the dish");
    let unnamed = items_sent(Some(ticket_of_a_table()));
    accept("order.items_sent", &unnamed, "without the dish");
    let customer = sent_with("customer", "Ana");
    assert_refused("order.items_sent", &customer, "with a customer");
}

#[test]
fn the_events_raises_an_alert_of_kind() {
    for kind in ["print_failed", "data_request"] {
        let data = json!({ "kind": kind, "roles": ["owner"] });
        accept(
            "alert.raised",
            &event("alert.raised", "notify", &data),
            kind,
        );
    }
}

// Part 1 group 5

const RESERVATIONS: &str = "admin:reservations.manage";
const GROWTH: &str = "admin:growth.manage";

#[rustfmt::skip]
const READY: [[&str; 4]; 27] = [
    ["booking", "post", "/reservations", "pub"],
    ["booking", "get", "/reservations", RESERVATIONS],
    ["booking", "get", "/reservations/availability", "pub"],
    ["booking", "post", "/reservations/manual", RESERVATIONS],
    ["booking", "patch", "/reservations/{id}", RESERVATIONS],
    ["booking", "get", "/events/{id}/rsvp", "pub"],
    ["booking", "post", "/events/{id}/rsvp", "pub"],
    ["booking", "delete", "/events/{id}/rsvp/{rsvp_id}", "pub"],
    ["booking", "get", "/events/{id}/rsvps", RESERVATIONS],
    ["booking", "post", "/waitlist", "pub"],
    ["booking", "get", "/waitlist", RESERVATIONS],
    ["booking", "post", "/waitlist/notify", RESERVATIONS],
    ["growth", "post", "/gift-cards", "pub"],
    ["growth", "get", "/gift-cards", GROWTH],
    ["growth", "get", "/gift-cards/{id}", "pub"],
    ["growth", "get", "/gift-cards/{id}/movements", GROWTH],
    ["growth", "post", "/gift-cards/issue", GROWTH],
    ["growth", "post", "/gift-cards/balance", "pub"],
    ["growth", "post", "/gift-cards/redeem", "pub"],
    ["payments", "post", "/internal/gift-cards/{id}/session", "sys"],
    ["payments", "post", "/internal/gift-cards/{id}/sale", "sys"],
    ["payments", "post", "/internal/orders/{id}/gift-payments", "sys"],
    ["ordering", "post", "/internal/orders/{id}/status", "sys"],
    ["ops", "post", "/sync", "admin:console.status"],
    ["reports", "post", "/analytics/events", "pub"],
    ["reports", "post", "/analytics/errors", "pub"],
    ["notify", "post", "/internal/notifications", "sys"],
];

#[test]
fn part_1_group_5_is_ready_for() {
    for [service, method, path, access] in READY {
        let what = format!("{service} {method} {path}");
        assert_access(operation(&load(service), method, path), access, &what);
    }
}

#[test]
fn part_1_group_5_no_longer_owns() {
    let rows = [
        ("payments", "/gift-cards"),
        ("payments", "/gift-cards/redeem"),
        ("content", "/events/{id}/rsvp"),
        ("ordering", "/sync"),
    ];
    for (service, path) in rows {
        let document = load(service);
        let paths = keys(&document.raw["paths"]);
        assert!(!paths.is_empty(), "{service} has no paths");
        assert!(!paths.contains(&path), "{service} still owns {path}");
    }
}

#[test]
fn part_1_group_5_takes_as_a_gift_card_code() {
    let growth = load("growth");
    let schema = &schema(&growth, "GiftCardCode")["properties"]["code"];
    let limit = |key: &str| schema[key].as_u64().expect("the code has both limits");
    let allowed = limit("minLength")..=limit("maxLength");
    let too_long = "x".repeat(41);
    let rows = [
        ("BPRZ-7K4M-2QXR-9TWB-C3HN", true),
        ("short", false),
        (&too_long, false),
    ];
    for (code, is_valid) in rows {
        let length = code.len() as u64;
        assert_eq!(allowed.contains(&length), is_valid, "{code}");
    }
}

#[test]
fn part_1_group_5_takes_as_a_phone_for_a_reservation() {
    let rows = [
        ("+34 600 123 456", true),
        ("600123456", true),
        ("12345", false),
        ("600-abc-456", false),
    ];
    assert_pattern("booking", "ReservationInput", "phone", &rows);
}

#[test]
fn part_1_group_5_takes_as_a_counted_page() {
    let rows = [
        ("/menu/hamburguesas", true),
        ("/pedido?id=1", false),
        ("https://example.com", false),
    ];
    assert_pattern("reports", "AnalyticsEvent", "page", &rows);
}

#[test]
fn part_1_group_5_counts_only_names_and_pages_never_a_person() {
    let reports = load("reports");
    let counted = schema(&reports, "AnalyticsEvent");
    assert_eq!(keys(&counted["properties"]), ["lang", "name", "page"]);
    assert_closed(counted, "AnalyticsEvent");
}

/// The schemas of a service as one text.
fn schemas_text(service: &str) -> String {
    load(service).raw["components"]["schemas"].to_string()
}

#[test]
fn part_1_group_5_adds_gift_card_as_a_payment_method() {
    assert!(schemas_text("payments").contains(r#""wallet","gift_card""#));
}

#[test]
fn part_1_group_5_tells_the_staff_when_an_approved_action_is_refused() {
    let ops = load("ops");
    let request = operation(&ops, "post", "/approvals").to_string();
    assert!(request.contains("action_refused"), "{request}");
}

#[test]
fn part_1_group_5_alerts_the_staff_of_a_new_reservation() {
    assert!(schemas_text("notify").contains(r#""reservation.created""#));
}
