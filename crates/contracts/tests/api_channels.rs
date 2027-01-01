//! The contract of the channels: aggregators, webhooks, keys and WhatsApp. Also the feature flags,
//! the week of the reservations and the guests of an event.

mod common;

use common::{
    accept, answer_schema, assert_closed, assert_exact_fields, assert_fields, assert_has_all,
    assert_includes, assert_refers_to, assert_refused, assert_routes_answer, assert_specified,
    event, fits_pattern, keys, load, operation, parameter, request_schema, schema, statuses,
};
use contracts::openapi::Document;
use serde_json::{Value, json};

// The routes of the channels group

const INTEGRATIONS: &str = "admin:integrations.manage";
const ORDERS_VIEW: &str = "admin:orders.view";
const CONTENT_MANAGE: &str = "admin:content.manage";

#[rustfmt::skip]
const ROUTES: [[&str; 5]; 27] = [
    ["channels", "post", "/webhooks/aggregators/{provider}", "hook", "Received"],
    ["channels", "get", "/channels", INTEGRATIONS, "ChannelList"],
    ["channels", "put", "/channels/{id}", INTEGRATIONS, "Channel"],
    ["channels", "post", "/channels/{id}/pause", INTEGRATIONS, "Channel"],
    ["channels", "post", "/channels/{id}/menu-sync", INTEGRATIONS, "MenuSync"],
    ["channels", "get", "/external-orders", ORDERS_VIEW, "ExternalOrderList"],
    ["channels", "get", "/integrations", INTEGRATIONS, "IntegrationList"],
    ["channels", "get", "/whatsapp/threads", ORDERS_VIEW, "WhatsappThreadList"],
    ["channels", "get", "/api-keys", INTEGRATIONS, "ApiKeyList"],
    ["channels", "post", "/api-keys", INTEGRATIONS, "ApiKeyCreated"],
    ["channels", "get", "/webhook-subscriptions", INTEGRATIONS, "WebhookSubscriptionList"],
    ["channels", "post", "/webhook-subscriptions", INTEGRATIONS, "WebhookSubscriptionCreated"],
    ["channels", "patch", "/webhook-subscriptions/{id}", INTEGRATIONS, "WebhookSubscription"],
    ["channels", "post", "/webhook-subscriptions/{id}/rotate-secret", INTEGRATIONS, "WebhookSubscriptionCreated"],
    ["channels", "get", "/webhook-deliveries", INTEGRATIONS, "WebhookDeliveryList"],
    ["channels", "get", "/public/orders", "pub", "PublicOrderPage"],
    ["notify", "post", "/webhooks/whatsapp", "hook", "Received"],
    ["notify", "post", "/webhooks/sms/{provider}", "hook", "Received"],
    ["notify", "post", "/internal/review-messages", "sys", "MessageSent"],
    ["ordering", "get", "/internal/orders", "sys", "InternalOrderPage"],
    ["ordering", "post", "/internal/channel-orders", "sys", "ChannelOrderPlaced"],
    ["venue", "get", "/integrations/google-business", INTEGRATIONS, "GoogleListing"],
    ["venue", "post", "/integrations/google-business/sync", INTEGRATIONS, "GoogleListing"],
    ["growth", "post", "/review-requests/send", "admin:growth.manage", "ReviewRequest"],
    ["content", "get", "/social/posts", CONTENT_MANAGE, "SocialPostList"],
    ["content", "post", "/social/posts", CONTENT_MANAGE, "SocialPost"],
    ["content", "post", "/social/posts/{id}/retry", CONTENT_MANAGE, "SocialPost"],
];

#[test]
fn the_routes_of_the_channels_group_is_for_and_answers() {
    assert_routes_answer(&ROUTES);
}

#[test]
fn the_routes_of_the_channels_group_answers_401_to_a_webhook_of_with_a_bad_signature() {
    let rows = [
        ("channels", "/webhooks/aggregators/{provider}"),
        ("notify", "/webhooks/whatsapp"),
        ("notify", "/webhooks/sms/{provider}"),
    ];
    for (service, path) in rows {
        let document = load(service);
        let webhook = operation(&document, "post", path);
        assert_has_all(&statuses(webhook), &["401"], path);
    }
}

#[test]
fn the_routes_of_the_channels_group_needs_an_idempotency_key_to_place_an_order_of_a_channel() {
    let ordering = load("ordering");
    assert_eq!(
        operation(&ordering, "post", "/internal/channel-orders")["parameters"],
        json!([{ "$ref": "#/components/parameters/IdempotencyKey" }])
    );
}

#[test]
fn the_routes_of_the_channels_group_shows_a_secret_only_when_it_is_created() {
    let channels = load("channels");
    let rows = [
        ("ApiKey", "secret"),
        ("WebhookSubscription", "secret"),
        ("Channel", "key"),
    ];
    for (name, hidden) in rows {
        let fields = keys(&schema(&channels, name)["properties"]);
        assert!(!fields.is_empty(), "{name} has no fields");
        assert!(!fields.contains(&hidden), "{name} shows {hidden}");
    }
}

#[test]
fn the_routes_of_the_channels_group_keeps_personal_data_out_of() {
    for (service, name) in [
        ("ordering", "InternalOrderPage"),
        ("channels", "PublicOrder"),
    ] {
        let text = schema(&load(service), name).to_string();
        for word in ["customer", "phone", "email", "note"] {
            assert!(!text.contains(word), "{name} has {word}: {text}");
        }
    }
}

#[test]
fn the_routes_of_the_channels_group_takes_as_a_webhook_address() {
    let channels = load("channels");
    let url = &schema(&channels, "WebhookSubscriptionInput")["properties"]["url"];
    let rows = [
        ("https://example.com/hook", true),
        ("http://example.com/hook", false),
    ];
    for (address, is_valid) in rows {
        assert_eq!(fits_pattern(url, address), is_valid, "{address}");
    }
}

#[test]
fn the_routes_of_the_channels_group_releases_contracts_0_85_0_with_every_changed_contract_one_minor_version_up()
 {
    let rows = [
        ("channels", "0.3.0"),
        ("notify", "0.8.0"),
        ("ordering", "0.17.0"),
        ("venue", "0.10.0"),
        ("growth", "0.8.0"),
        ("content", "0.8.0"),
    ];
    for (service, version) in rows {
        assert_eq!(load(service).raw["info"]["version"], version, "{service}");
    }
    // Cargo takes this version from the Cargo.toml of the crate contracts.
    assert_eq!(env!("CARGO_PKG_VERSION"), "0.85.0");
}

// whatsapp.message_received

fn message() -> Value {
    json!({
        "message_id": "wamid.1",
        "phone": "34600111222",
        "text": "Hola",
        "sent_at": "2026-12-23T12:00:00.000Z",
    })
}

fn received(data: &Value) -> Value {
    event("whatsapp.message_received", "notify", data)
}

#[test]
fn whatsapp_message_received_takes_a_message() {
    let event = received(&message());
    accept("whatsapp.message_received", &event, "a message");
}

#[test]
fn whatsapp_message_received_refuses_a_message_without_phone_or_with_another_field() {
    let without_phone = json!({
        "message_id": "wamid.1",
        "text": "Hola",
        "sent_at": "2026-12-23T12:00:00.000Z",
    });
    let mut another_field = message();
    another_field["name"] = json!("Ana");
    for (what, data) in [
        ("without phone", without_phone),
        ("with a name", another_field),
    ] {
        assert_refused("whatsapp.message_received", &received(&data), what);
    }
}

// Part 1 gaps

fn set_flag(ops: &Document) -> &Value {
    operation(ops, "patch", "/feature-flags/{key}")
}

fn week(booking: &Document) -> &Value {
    operation(booking, "get", "/reservations/week")
}

fn rsvps(booking: &Document) -> &Value {
    operation(booking, "get", "/events/{id}/rsvps")
}

#[test]
fn part_1_gaps_moves_ops_and_booking_one_minor_version_up() {
    assert_eq!(load("ops").raw["info"]["version"], "0.6.0");
    assert_eq!(load("booking").raw["info"]["version"], "0.5.0");
}

#[test]
fn part_1_gaps_is_specified_with_its_access_and_its_answers() {
    let booking = load("booking");
    let reservations = "admin:reservations.manage";
    assert_specified(
        set_flag(&load("ops")),
        "patchFeatureFlagsByKey",
        "admin:settings.manage",
        &["200", "400", "401", "403", "404"],
    );
    assert_specified(
        week(&booking),
        "getReservationsWeek",
        reservations,
        &["200", "401", "403", "422"],
    );
    assert_specified(
        rsvps(&booking),
        "getEventsByIdRsvps",
        reservations,
        &["200", "401", "403", "422"],
    );
}

// PATCH /feature-flags/{key}

#[test]
fn patch_feature_flags_key_takes_the_key_in_the_path_and_gives_the_flag_back() {
    let ops = load("ops");
    let set_flag = set_flag(&ops);
    assert_includes(
        parameter(set_flag, "key"),
        &json!({ "in": "path", "required": true }),
        "the key",
    );
    assert_eq!(set_flag["requestBody"]["required"], true);
    assert_refers_to(request_schema(set_flag), "FeatureFlagChange", "the body");
    assert_refers_to(answer_schema(set_flag, "200"), "FeatureFlag", "200");
}

#[test]
fn patch_feature_flags_key_takes_only_enabled() {
    let ops = load("ops");
    let change = schema(&ops, "FeatureFlagChange");
    assert_exact_fields(change, &["enabled"], "FeatureFlagChange");
    assert_eq!(change["properties"]["enabled"]["type"], "boolean");
}

// GET /reservations/week

#[test]
fn get_reservations_week_needs_a_date_and_gives_the_week() {
    let booking = load("booking");
    let week = week(&booking);
    assert_includes(
        parameter(week, "date"),
        &json!({ "in": "query", "required": true, "schema": { "format": "date" } }),
        "the date",
    );
    assert_refers_to(answer_schema(week, "200"), "ReservationWeek", "200");
    assert_refers_to(answer_schema(week, "422"), "Error", "422");
}

#[test]
fn get_reservations_week_has_exactly_seven_days() {
    let booking = load("booking");
    let week = schema(&booking, "ReservationWeek");
    let fields = ["from", "to", "capacity", "days"];
    assert_fields(week, &fields, "ReservationWeek");
    let days = &week["properties"]["days"];
    assert_includes(
        days,
        &json!({ "type": "array", "minItems": 7, "maxItems": 7 }),
        "the days",
    );
    assert_refers_to(&days["items"], "ReservationWeekDay", "the days");
}

#[test]
fn get_reservations_week_has_the_totals_and_the_reservations_of_each_day() {
    let booking = load("booking");
    let day = schema(&booking, "ReservationWeekDay");
    let fields = ["date", "count", "pending", "people", "items"];
    assert_fields(day, &fields, "ReservationWeekDay");
    let items = &day["properties"]["items"];
    assert_refers_to(&items["items"], "ReservationWeekItem", "the items");
}

#[test]
fn get_reservations_week_never_carries_a_phone_or_a_note() {
    let booking = load("booking");
    let item = schema(&booking, "ReservationWeekItem");
    let fields = ["id", "status", "name", "party_size", "starts_at"];
    assert_fields(item, &fields, "ReservationWeekItem");
    assert_closed(item, "ReservationWeekItem");
}

// GET /events/{id}/rsvps

#[test]
fn get_events_id_rsvps_takes_json_or_csv_json_by_default() {
    let booking = load("booking");
    let format = parameter(rsvps(&booking), "format");
    assert_eq!(format["in"], "query");
    assert_ne!(format["required"], true);
    assert_includes(
        &format["schema"],
        &json!({ "type": "string", "enum": ["json", "csv"], "default": "json" }),
        "the format",
    );
}

#[test]
fn get_events_id_rsvps_gives_the_list_as_json_and_as_csv_text() {
    let booking = load("booking");
    let rsvps = rsvps(&booking);
    assert_refers_to(answer_schema(rsvps, "200"), "RsvpList", "200");
    let csv = &rsvps["responses"]["200"]["content"]["text/csv"];
    assert_eq!(csv["schema"]["type"], "string");
    assert_refers_to(answer_schema(rsvps, "422"), "Error", "422");
}
