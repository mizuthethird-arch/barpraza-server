//! The contract of the customers: staff list, preferences, consents, profile and ratings.

mod common;

use common::{
    accept, answer_schema, assert_has_all, assert_no_skeleton, assert_refused, asyncapi, event,
    event_operations, keys, load, operation, parameter, parameters, request_schema, schema,
    schema_reference, statuses, texts,
};
use serde_json::{Value, json};

// customers T150 staff list

#[test]
fn customers_t150_staff_list_get_is_declared_for_customers_view() {
    let customers = load("customers");
    for path in ["/customers", "/customers/{id}"] {
        let operation = operation(&customers, "get", path);
        assert_no_skeleton(operation, path);
        assert_eq!(operation["x-access"], "admin:customers.view", "{path}");
    }
}

#[test]
fn customers_t150_staff_list_answers_a_customerlist_and_a_customerdetail() {
    let customers = load("customers");
    let rows = [
        ("/customers", "CustomerList"),
        ("/customers/{id}", "CustomerDetail"),
    ];
    for (path, name) in rows {
        let operation = operation(&customers, "get", path);
        assert_eq!(
            *answer_schema(operation, "200"),
            schema_reference(name),
            "{path}"
        );
    }
}

#[test]
fn customers_t150_staff_list_filters_by_kind_and_searches_by_name_or_last_three_digits() {
    let customers = load("customers");
    let list = operation(&customers, "get", "/customers");
    let parameters = list["parameters"].as_array().into_iter().flatten();
    let names: Vec<&Value> = parameters.map(|parameter| &parameter["name"]).collect();
    assert_eq!(names, ["kind", "q", "cursor"]);
}

#[test]
fn customers_t150_staff_list_shows_only_masked_contact_data() {
    let customers = load("customers");
    let summary = schema(&customers, "CustomerSummary");
    assert_eq!(
        summary["required"],
        json!([
            "id",
            "name",
            "kind",
            "phone_masked",
            "email_masked",
            "orders_count",
            "last_order_at",
        ])
    );
    for field in ["phone", "email"] {
        assert_eq!(summary["properties"].get(field), None, "{field}");
    }
    assert_eq!(
        schema(&customers, "CustomerKind")["enum"],
        json!(["account", "guest"])
    );
}

#[test]
fn customers_t150_staff_list_lists_the_usual_items_in_the_detail() {
    let customers = load("customers");
    assert_has_all(
        &texts(&schema(&customers, "CustomerDetail")["required"]),
        &["usual_items", "first_order_at"],
        "CustomerDetail",
    );
}

// order.created carries what customers needs

#[test]
fn order_created_carries_what_customers_needs_adds_optional_name_phone_and_items() {
    let data = event_data("order.created");
    assert_eq!(
        data["required"],
        json!(["order_id", "number", "channel", "total_cents", "pickup_at"])
    );
    let fields = &data["properties"];
    assert_has_all(
        &keys(fields),
        &["customer_name", "customer_phone"],
        "order.created",
    );
    assert_eq!(
        fields["items"]["items"]["required"],
        json!(["variant_id", "name", "qty"])
    );
}

#[test]
fn order_created_carries_what_customers_needs_lets_checkout_take_an_optional_phone() {
    let ordering = load("ordering");
    let checkout = schema(&ordering, "PlaceOrder").to_string();
    assert!(checkout.contains("customer_phone"), "{checkout}");
}

/// The schema of the data of an event.
fn event_data(event_type: &str) -> Value {
    asyncapi()["components"]["messages"][event_type]["payload"]["properties"]["data"].take()
}

// customer.created

#[test]
fn customer_created_says_whether_the_customer_has_an_account_as_a_boolean() {
    let created = |has_account: Value| {
        let data = json!({ "customer_id": "c", "venue_id": "v", "has_account": has_account });
        event("customer.created", "customers", &data)
    };
    accept("customer.created", &created(json!(true)), "a boolean");
    assert_refused("customer.created", &created(json!("true")), "a text");
}

// customers T151 preferences and consents

#[test]
fn customers_t151_preferences_and_consents_is_declared_for_a_signed_in_customer() {
    let customers = load("customers");
    let rows = [
        ("/me/preferences", "get"),
        ("/me/preferences", "patch"),
        ("/me/consents", "get"),
        ("/me/consents", "post"),
    ];
    for (path, method) in rows {
        let what = format!("{method} {path}");
        let operation = operation(&customers, method, path);
        assert_no_skeleton(operation, &what);
        assert_eq!(operation["x-access"], "auth", "{what}");
        assert_has_all(&statuses(operation), &["401"], &what);
    }
}

#[test]
fn customers_t151_preferences_and_consents_takes_only_the_four_preferences_with_language_es_or_gl()
{
    let customers = load("customers");
    let input = schema(&customers, "PreferencesInput");
    assert_eq!(input["additionalProperties"], false);
    assert_eq!(
        keys(&input["properties"]),
        [
            "allergen_filter",
            "language",
            "notify_ready",
            "preferred_payment"
        ]
    );
    assert_eq!(input["properties"]["language"]["enum"], json!(["es", "gl"]));
    assert_eq!(
        schema(&customers, "Preferences")["required"],
        json!([
            "notify_ready",
            "preferred_payment",
            "language",
            "allergen_filter"
        ])
    );
}

#[test]
fn customers_t151_preferences_and_consents_records_a_consent_of_kind_privacy_marketing_or_push_with_its_policy()
 {
    let customers = load("customers");
    let input = schema(&customers, "ConsentInput");
    assert_eq!(input["additionalProperties"], false);
    assert_eq!(
        input["required"],
        json!(["kind", "granted", "policy_version", "source"])
    );
    assert_eq!(
        schema(&customers, "ConsentKind")["enum"],
        json!(["privacy", "marketing", "push"])
    );
    assert_eq!(
        schema(&customers, "Consent")["required"],
        json!(["kind", "granted", "policy_version", "source", "created_at"])
    );
}

#[test]
fn customers_t151_preferences_and_consents_answers_409_use_account_delete_when_the_privacy_consent_is_withdrawn()
 {
    let customers = load("customers");
    let consent = operation(&customers, "post", "/me/consents");
    assert_has_all(&statuses(consent), &["201", "400", "409"], "the consent");
}

// identity T151 profile

#[test]
fn identity_t151_profile_patch_me_takes_name_phone_and_email_and_answers_200_or_202() {
    let identity = load("identity");
    let profile = operation(&identity, "patch", "/me");
    assert_no_skeleton(profile, "the profile");
    assert_has_all(
        &statuses(profile),
        &["200", "202", "400", "409"],
        "the profile",
    );
    let input = schema(&identity, "ProfileInput");
    assert_eq!(input["additionalProperties"], false);
    assert_eq!(
        keys(&input["properties"]),
        ["display_name", "email", "phone"]
    );
}

#[test]
fn identity_t151_profile_post_me_email_confirm_takes_the_token_from_the_mail() {
    let identity = load("identity");
    let confirm = operation(&identity, "post", "/me/email/confirm");
    assert_eq!(confirm["x-access"], "pub");
    assert_eq!(
        schema(&identity, "EmailConfirmInput")["required"],
        json!(["token"])
    );
    assert_has_all(&statuses(confirm), &["400"], "the confirmation");
}

// consent.changed T151

#[test]
fn consent_changed_t151_carries_a_kind_of_privacy_marketing_or_push_and_a_boolean_granted() {
    let fields = event_data("consent.changed")["properties"].take();
    assert_eq!(
        fields["kind"]["enum"],
        json!(["privacy", "marketing", "push"])
    );
    assert_eq!(fields["granted"]["type"], "boolean");
}

// T228 order rating

#[test]
fn t228_order_rating_contract_growth_takes_the_rating_of_a_guest_with_the_tracking_token() {
    let growth = load("growth");
    let rate = operation(&growth, "post", "/orders/{id}/feedback");
    assert_eq!(rate["operationId"], "postOrdersByIdFeedback");
    assert_eq!(rate["x-access"], "pub");
    assert_no_skeleton(rate, "the rating");
    let token = parameter(rate, "X-Tracking-Token");
    assert_eq!(token["in"], "header");
    assert_eq!(token["required"], true);
    assert_eq!(statuses(rate), ["201", "400", "404", "409", "429"]);
    assert_eq!(
        request_schema(rate)["$ref"],
        "#/components/schemas/FeedbackInput"
    );
    assert_eq!(
        answer_schema(rate, "201")["$ref"],
        "#/components/schemas/Feedback"
    );
    assert_eq!(growth.raw["info"]["version"], "0.8.0");
}

#[test]
fn t228_order_rating_contract_customers_no_longer_has_the_rating_route_a_breaking_change() {
    let customers = load("customers");
    assert_eq!(customers.raw["paths"].get("/orders/{id}/feedback"), None);
    assert_eq!(customers.raw["info"]["version"], "2.1.0");
}

#[test]
fn t228_order_rating_contract_a_rating_is_1_to_5_with_an_optional_short_comment() {
    let growth = load("growth");
    let input = schema(&growth, "FeedbackInput");
    assert_eq!(input["required"], json!(["rating"]));
    assert_eq!(input["additionalProperties"], false);
    let rating = &input["properties"]["rating"];
    assert_eq!(rating["type"], "integer");
    assert_eq!(rating["minimum"], 1);
    assert_eq!(rating["maximum"], 5);
    let comment = &input["properties"]["comment"];
    assert_eq!(comment["type"], json!(["string", "null"]));
    assert_eq!(comment["maxLength"], 500);
}

#[test]
fn t228_order_rating_contract_staff_with_reports_view_read_the_ratings_page_by_page() {
    let growth = load("growth");
    let list = operation(&growth, "get", "/feedback");
    assert_eq!(list["operationId"], "getFeedback");
    assert_eq!(list["x-access"], "admin:reports.view");
    assert_no_skeleton(list, "the ratings");
    assert_eq!(parameters(list), ["query:cursor", "query:limit"]);
    let limit = &parameter(list, "limit")["schema"];
    assert_eq!(limit["minimum"], 1);
    assert_eq!(limit["maximum"], 100);
    assert_eq!(limit["default"], 50);
    assert_eq!(statuses(list), ["200", "400", "401", "403"]);
    assert_eq!(
        answer_schema(list, "200")["$ref"],
        "#/components/schemas/FeedbackPage"
    );
}

#[test]
fn t228_order_rating_contract_a_page_has_the_ratings_and_the_next_cursor() {
    let growth = load("growth");
    let page = schema(&growth, "FeedbackPage");
    assert_eq!(page["required"], json!(["items", "next_cursor"]));
    assert_eq!(
        page["properties"]["items"]["items"]["$ref"],
        "#/components/schemas/Feedback"
    );
    assert_eq!(
        page["properties"]["next_cursor"]["type"],
        json!(["string", "null"])
    );
    let feedback = schema(&growth, "Feedback");
    assert_eq!(
        feedback["required"],
        json!([
            "id",
            "order_id",
            "order_number",
            "rating",
            "comment",
            "created_at"
        ])
    );
    assert_eq!(feedback["additionalProperties"], false);
    assert_eq!(feedback["properties"]["order_number"]["type"], "integer");
    assert_eq!(
        feedback["properties"]["comment"]["type"],
        json!(["string", "null"])
    );
}

// T228 rating events

#[test]
fn t228_rating_events_feedback_received_carries_the_order_and_the_rating() {
    let data = received(json!({}));
    let event = event("feedback.received", "growth", &data);
    assert_eq!(accept("feedback.received", &event, "a rating").data, data);
}

#[test]
fn t228_rating_events_feedback_received_refuses() {
    let rows = [
        ("the comment", received(json!({ "comment": "Llegó frío" }))),
        ("a rating as text", received(json!({ "rating": "2" }))),
        ("a number as text", received(json!({ "number": "44" }))),
        (
            "no feedback_id",
            json!({ "order_id": "o-1", "number": 44, "rating": 2 }),
        ),
    ];
    for (what, data) in rows {
        let event = event("feedback.received", "growth", &data);
        assert_refused("feedback.received", &event, what);
    }
}

#[test]
fn t228_rating_events_growth_publishes_feedback_received_and_notify_consumes_it() {
    assert_eq!(
        event_operations("feedback.received"),
        [
            "growthPublishFeedbackReceived:send",
            "notifyConsumeFeedbackReceived:receive",
        ]
    );
}

#[test]
fn t228_rating_events_alert_raised_carries_a_low_rating_for_the_owner() {
    let rating = |rating: Value| {
        json!({
            "kind": "low_rating",
            "roles": ["owner"],
            "order_id": "o-1",
            "number": 44,
            "rating": rating,
        })
    };
    let late = json!({
        "kind": "late_order",
        "roles": ["owner"],
        "order_id": "o-1",
        "number": 44,
        "minutes": 12,
    });
    let alert = |data: &Value| event("alert.raised", "notify", data);
    accept("alert.raised", &alert(&rating(json!(2))), "a low rating");
    assert_refused(
        "alert.raised",
        &alert(&rating(json!("2"))),
        "a rating as text",
    );
    accept("alert.raised", &alert(&late), "a late order");
}

/// The data of feedback.received with some fields changed or added.
fn received(changes: Value) -> Value {
    let mut data = json!({
        "feedback_id": "f-1",
        "order_id": "o-1",
        "number": 44,
        "rating": 2,
    });
    for (key, value) in changes.as_object().into_iter().flatten() {
        data[key] = value.clone();
    }
    data
}
