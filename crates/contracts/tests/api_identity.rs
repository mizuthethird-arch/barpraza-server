//! The contract of sign-in and privacy: data requests, erasure, the staff session and the second step.

mod common;

use common::{
    answer_schema, assert_has_all, assert_no_skeleton, asyncapi, follow, keys, load, operation,
    schema, sorted_texts, statuses,
};
use contracts::openapi::Document;
use serde_json::{Value, json};

// customers T152 data requests

#[test]
fn customers_t152_data_requests_is_declared_for() {
    let customers = load("customers");
    let rows = [
        ("/me/data-export", "post", "auth"),
        ("/data-requests", "get", "admin:customers.privacy"),
        ("/data-requests/{id}", "patch", "admin:customers.privacy"),
        ("/data-exports/{token}", "get", "pub"),
        ("/internal/erasure-requests", "post", "sys"),
    ];
    for (path, method, access) in rows {
        let what = format!("{method} {path}");
        let operation = operation(&customers, method, path);
        assert_no_skeleton(operation, &what);
        assert_eq!(operation["x-access"], access, "{what}");
    }
}

#[test]
fn customers_t152_data_requests_describes_a_request_by_kind_status_and_dates_and_never_by_email() {
    let customers = load("customers");
    let request = schema(&customers, "DataRequest");
    assert_eq!(request["additionalProperties"], false);
    assert_eq!(
        request["required"],
        json!([
            "id",
            "kind",
            "status",
            "customer_name",
            "requested_at",
            "due_at",
            "resolved_at",
            "note",
        ])
    );
    assert_eq!(
        schema(&customers, "DataRequestKind")["enum"],
        json!(["access", "erasure"])
    );
    assert_eq!(
        schema(&customers, "DataRequestStatus")["enum"],
        json!(["pending", "waiting", "processing", "done", "rejected"])
    );
}

#[test]
fn customers_t152_data_requests_lets_the_owner_close_a_request_as_done_or_rejected_with_a_note() {
    let customers = load("customers");
    let patch = schema(&customers, "DataRequestPatch");
    assert_eq!(patch["required"], json!(["status"]));
    assert_eq!(
        patch["properties"]["status"]["enum"],
        json!(["done", "rejected"])
    );
    let close = operation(&customers, "patch", "/data-requests/{id}");
    assert_has_all(
        &statuses(close),
        &["200", "400", "401", "403", "404", "409"],
        "the data request",
    );
}

#[test]
fn customers_t152_data_requests_is_2_x_since_removing_orders_id_feedback_moved_to_growth_is_a_breaking_change()
 {
    assert_version_is(&load("customers"), "2", "0");
}

// identity T152 erasure

#[test]
fn identity_t152_erasure_delete_me_answers_202_and_asks_for_a_recent_sign_in() {
    let identity = load("identity");
    let erasure = operation(&identity, "delete", "/me");
    assert_no_skeleton(erasure, "the erasure");
    assert_has_all(
        &statuses(erasure),
        &["202", "401", "403", "502"],
        "the erasure",
    );
    assert_eq!(
        schema(&identity, "ErasureAccepted")["required"],
        json!(["request_id", "due_at", "status"])
    );
    assert_version_is(&identity, "0", "0");
}

/// The version is `<first>.<any number>.<last>`.
fn assert_version_is(document: &Document, first: &str, last: &str) {
    let version = document.raw["info"]["version"].as_str().unwrap_or_default();
    let parts: Vec<&str> = version.split('.').collect();
    let [found_first, middle, found_last] = parts[..] else {
        panic!("{version} has not three parts");
    };
    assert_eq!((found_first, found_last), (first, last), "{version}");
    assert!(
        !middle.is_empty() && middle.chars().all(|sign| sign.is_ascii_digit()),
        "{version}: the middle part is no number"
    );
}

// ordering T152 customer orders

#[test]
fn ordering_t152_customer_orders_get_internal_customers_id_orders_is_for_services_only() {
    let ordering = load("ordering");
    let orders = operation(&ordering, "get", "/internal/customers/{id}/orders");
    assert_eq!(orders["x-access"], "sys");
}

// Erasure events

#[test]
fn erasure_events_erasure_done_is_sent_by_every_service_that_keeps_data_of_a_customer_never_by_customers()
 {
    assert_eq!(
        event_fields("erasure.done")["producer"]["enum"],
        json!([
            "ordering", "payments", "notify", "growth", "booking", "channels"
        ])
    );
}

#[test]
fn customer_erasure_requested_t152_names_the_orders_of_the_customer_so_every_service_can_find_its_own_rows()
 {
    let data = event_fields("customer.erasure_requested")["data"].take();
    assert_eq!(
        data["required"],
        json!(["customer_id", "request_id", "due_at", "order_ids"])
    );
    let order_ids = &data["properties"]["order_ids"];
    assert_eq!(order_ids["type"], "array");
    assert_eq!(order_ids["items"]["type"], "string");
}

/// The schema of each field of an event, the envelope included.
fn event_fields(event_type: &str) -> Value {
    asyncapi()["components"]["messages"][event_type]["payload"]["properties"].take()
}

// identity T152 internal profile

#[test]
fn identity_t152_internal_profile_get_internal_customers_id_is_for_services_only_and_answers_the_profile()
 {
    let identity = load("identity");
    let profile = operation(&identity, "get", "/internal/customers/{id}");
    assert_eq!(profile["x-access"], "sys");
    assert_has_all(
        &statuses(profile),
        &["200", "401", "403", "404"],
        "the profile",
    );
}

// T275 what each service keeps about a customer

#[test]
fn t275_what_each_service_keeps_about_a_customer_answers_it_to_services_only() {
    for service in ["growth", "booking", "channels", "payments", "notify"] {
        let document = load(service);
        let data = operation(&document, "get", "/internal/customers/{id}/data");
        assert_eq!(data["x-access"], "sys", "{service}");
        assert_eq!(statuses(data), ["200", "401", "403"], "{service}");
    }
}

// Remembered device routes

#[test]
fn remembered_device_routes_need_no_staff_session_they_read_the_device_cookie() {
    let identity = load("identity");
    for method in ["get", "delete"] {
        let device = operation(&identity, method, "/staff/auth/device");
        assert_eq!(device["x-access"], "pub", "{method}");
    }
}

// identity T123 GET /staff/auth/me

/// What both the auth code and the dashboard read, sorted.
const ME_FIELDS: [&str; 7] = [
    "display_name",
    "expires_at",
    "has_pin",
    "permissions",
    "role",
    "role_name",
    "staff_id",
];

#[test]
fn identity_t123_get_staff_auth_me_contract_answers_200_with_the_staffme_schema() {
    let identity = load("identity");
    let me = operation(&identity, "get", "/staff/auth/me");
    assert_eq!(
        answer_schema(me, "200")["$ref"],
        "#/components/schemas/StaffMe"
    );
}

#[test]
fn identity_t123_get_staff_auth_me_contract_lists_exactly_the_fields_both_the_auth_code_and_the_dashboard_read()
 {
    let identity = load("identity");
    assert_eq!(keys(&schema(&identity, "StaffMe")["properties"]), ME_FIELDS);
}

#[test]
fn identity_t123_get_staff_auth_me_contract_requires_every_field_and_allows_no_other() {
    let identity = load("identity");
    let me = schema(&identity, "StaffMe");
    assert_eq!(sorted_texts(&me["required"]), ME_FIELDS);
    assert_eq!(me["additionalProperties"], false);
}

#[test]
fn identity_t123_get_staff_auth_me_contract_types_each_field() {
    let identity = load("identity");
    let fields = &schema(&identity, "StaffMe")["properties"];
    assert_eq!(fields["staff_id"]["type"], "string");
    assert_eq!(fields["staff_id"]["format"], "uuid");
    assert_eq!(fields["has_pin"]["type"], "boolean");
    assert_eq!(fields["permissions"]["type"], "array");
    assert_eq!(fields["expires_at"]["type"], "string");
    assert_eq!(fields["expires_at"]["format"], "date-time");
}

// The second step of an owner

#[test]
fn the_second_step_of_an_owner_is_ready_public_and_says_how_it_answers() {
    let identity = load("identity");
    let rows = [
        ("get", "", vec!["200", "401"]),
        ("post", "", vec!["200", "400", "401", "403", "429"]),
        ("post", "/totp", vec!["200", "401", "403", "409"]),
        (
            "post",
            "/totp/confirm",
            vec!["200", "400", "401", "403", "409", "429"],
        ),
        ("post", "/passkey/options", vec!["200", "401", "403", "409"]),
        ("post", "/passkey", vec!["200", "400", "401", "403", "409"]),
    ];
    for (method, step, wanted) in rows {
        let path = second_factor(step);
        let what = format!("{method} {path}");
        let operation = operation(&identity, method, &path);
        assert_eq!(operation["x-access"], "pub", "{what}");
        assert_no_skeleton(operation, &what);
        assert_has_all(&statuses(operation), &wanted, &what);
    }
}

#[test]
fn the_second_step_of_an_owner_answers_like_the_sign_in_and_the_enrolment_it_stands_for() {
    let identity = load("identity");
    let rows = [
        ("", vec!["StaffSessionResponse"]),
        ("/totp", vec!["TotpEnrolment"]),
        (
            "/totp/confirm",
            vec!["StaffSessionResponse", "RecoveryCodes"],
        ),
        ("/passkey", vec!["StaffSessionResponse", "RecoveryCodes"]),
    ];
    for (step, names) in rows {
        for name in names {
            assert_answer_names(&identity, &second_factor(step), "200", name);
        }
    }
}

#[test]
fn the_second_step_of_an_owner_has_the_error_with_the_step_and_the_methods() {
    let identity = load("identity");
    let error = &schema(&identity, "SecondFactorRequiredError")["properties"]["error"];
    assert_has_all(
        &sorted_texts(&error["required"]),
        &["code", "step", "methods"],
        "the error",
    );
    let fields = &error["properties"];
    assert_eq!(fields["code"]["const"], "second_factor_required");
    assert_eq!(fields["step"]["enum"], json!(["setup", "verify"]));
    assert_eq!(
        fields["methods"]["items"]["enum"],
        json!(["totp", "passkey", "recovery_code"])
    );
}

#[test]
fn the_second_step_of_an_owner_is_asked_for_by_with_a_403() {
    let identity = load("identity");
    for path in [
        "/staff/auth/login",
        "/staff/auth/magic-link/verify",
        "/auth/google",
    ] {
        assert_answer_names(&identity, path, "403", "SecondFactorRequiredError");
    }
}

#[test]
fn the_second_step_of_an_owner_says_that_the_last_factor_stays() {
    let identity = load("identity");
    let rows = [
        ("post", "/me/mfa/totp/disable"),
        ("delete", "/me/passkeys/{id}"),
    ];
    for (method, path) in rows {
        let operation = operation(&identity, method, path);
        let refusal = follow(&identity, &operation["responses"]["409"]);
        let description = refusal["description"].as_str().unwrap_or_default();
        assert!(
            description.contains("last_factor"),
            "{method} {path} answers 409 with {description:?}"
        );
    }
}

fn second_factor(step: &str) -> String {
    format!("/staff/auth/second-factor{step}")
}

/// The schema that a POST answers with a status names another schema, in any place.
fn assert_answer_names(document: &Document, path: &str, status: &str, name: &str) {
    let operation = operation(document, "post", path);
    let answer = follow(document, &operation["responses"][status]);
    let schema = answer["content"]["application/json"]["schema"].to_string();
    assert!(
        schema.contains(name),
        "post {path} answers {status} without {name}: {schema}"
    );
}
