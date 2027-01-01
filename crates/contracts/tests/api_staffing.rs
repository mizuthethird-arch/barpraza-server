//! The contract of the stamp card and the time clock, with the names and PINs that identity serves.

mod common;

use common::{
    accept, answer_schema, assert_has_all, assert_no_skeleton, assert_refused, event, fits_pattern,
    follow, keys, load, operation, parameter, request_schema, schema, schema_reference,
    sorted_texts, statuses,
};
use contracts::openapi::Document;
use serde_json::{Value, json};

// T226 loyalty stamp card

#[test]
fn t226_loyalty_stamp_card_contract_growth_serves_the_stamp_card_of_the_signed_in_customer() {
    let growth = load("growth");
    let card = operation(&growth, "get", "/me/loyalty");
    assert_eq!(card["x-access"], "auth");
    assert_no_skeleton(card, "the stamp card");
    assert_eq!(statuses(card), ["200", "401"]);
    assert_eq!(load("customers").raw["paths"].get("/me/loyalty"), None);
    assert_eq!(
        schema(&growth, "LoyaltyCard")["required"],
        json!([
            "card_id",
            "stamps",
            "stamps_required",
            "rewards_available",
            "reward_label",
            "active",
        ])
    );
}

#[test]
fn t226_loyalty_stamp_card_contract_the_owner_configures_the_program_within_limits() {
    let growth = load("growth");
    let program = operation(&growth, "put", "/loyalty/program");
    assert_eq!(program["x-access"], "admin:growth.manage");
    assert_no_skeleton(program, "the program");
    assert_eq!(statuses(program), ["200", "400", "401", "403"]);
    let stamps = &schema(&growth, "LoyaltyProgram")["properties"]["stamps_required"];
    assert_eq!(stamps["minimum"], 2);
    assert_eq!(stamps["maximum"], 50);
}

#[test]
fn t226_loyalty_stamp_card_contract_the_bar_redeems_a_reward_once() {
    let growth = load("growth");
    let redeem = operation(&growth, "post", "/loyalty/cards/{id}/redeem");
    assert_eq!(redeem["x-access"], "admin:payments.comp");
    assert_eq!(statuses(redeem), ["200", "401", "403", "404", "409"]);
    assert_eq!(growth.raw["info"]["version"], "0.8.0");
}

#[test]
fn t226_loyalty_stamp_card_contract_loyalty_stamp_added_counts_stamps_and_rewards_as_numbers() {
    let mut data = json!({
        "customer_id": "u-1",
        "card_id": "c-1",
        "stamps": 3,
        "rewards_available": 1,
    });
    let stamp = event("loyalty.stamp_added", "growth", &data);
    let accepted = accept("loyalty.stamp_added", &stamp, "numbers");
    assert_eq!(accepted.data, data);

    data["stamps"] = json!("3");
    let stamp = event("loyalty.stamp_added", "growth", &data);
    assert_refused("loyalty.stamp_added", &stamp, "stamps as text");
}

// T230 contract versions

#[test]
fn t230_contract_versions_moves_staffing_and_identity_one_minor_version() {
    assert_eq!(load("staffing").raw["info"]["version"], "0.3.0");
    assert_eq!(load("identity").raw["info"]["version"], "0.7.0");
}

// T230 every route

/// Method and path of the routes of the time clock. The first four are in staffing.yaml.
const CLOCK_IN: (&str, &str) = ("post", "/timeclock/clock-in");
const CLOCK_OUT: (&str, &str) = ("post", "/timeclock/clock-out");
const ENTRIES: (&str, &str) = ("get", "/timeclock/entries");
const CORRECT: (&str, &str) = ("patch", "/timeclock/entries/{id}");
const STAFF_LIST: (&str, &str) = ("get", "/internal/staff");
const PIN_CHECK: (&str, &str) = ("post", "/internal/staff/{id}/pin-check");

fn route<'a>(document: &'a Document, (method, path): (&str, &str)) -> &'a Value {
    operation(document, method, path)
}

#[test]
fn t230_every_route_is_specified_with_its_access() {
    let staffing = load("staffing");
    let identity = load("identity");
    let own = "admin:timeclock.self";
    let rows = [
        (&staffing, CLOCK_IN, "postTimeclockClockIn", own),
        (&staffing, CLOCK_OUT, "postTimeclockClockOut", own),
        (&staffing, ENTRIES, "getTimeclockEntries", own),
        (
            &staffing,
            CORRECT,
            "patchTimeclockEntriesById",
            "admin:schedule.manage",
        ),
        (&identity, STAFF_LIST, "getInternalStaff", "sys"),
        (&identity, PIN_CHECK, "postInternalStaffByIdPinCheck", "sys"),
    ];
    for (document, name, id, access) in rows {
        let operation = route(document, name);
        assert_eq!(operation["operationId"], id);
        assert_eq!(operation["x-access"], access, "{id}");
        assert_no_skeleton(operation, id);
    }
}

#[test]
fn t230_every_route_takes_the_id_from_the_path() {
    let rows = [(load("staffing"), CORRECT), (load("identity"), PIN_CHECK)];
    for (document, name) in rows {
        let id = parameter(route(&document, name), "id");
        assert_eq!(id["in"], "path", "{name:?}");
        assert_eq!(id["required"], true, "{name:?}");
    }
}

// T230 punches

#[test]
fn t230_punches_answers_the_entry_or_one_of_its_errors() {
    let staffing = load("staffing");
    for (name, ok) in [(CLOCK_IN, "201"), (CLOCK_OUT, "200")] {
        let punch = route(&staffing, name);
        assert_eq!(
            statuses(punch),
            [ok, "400", "401", "403", "404", "409", "423", "503"],
            "{name:?}"
        );
        assert_eq!(
            answer_schema(punch, ok)["$ref"],
            "#/components/schemas/TimeEntry",
            "{name:?}"
        );
    }
}

#[test]
fn t230_punches_takes_the_own_pin_or_a_person_with_a_reason_never_both() {
    let staffing = load("staffing");
    for name in [CLOCK_IN, CLOCK_OUT] {
        let punch = route(&staffing, name);
        assert_eq!(punch["requestBody"]["required"], true, "{name:?}");
        let body = follow(&staffing, request_schema(punch));
        let choices = body["oneOf"].as_array().expect("the body is a choice");
        assert_eq!(choices.len(), 2, "{name:?}");
        for choice in ["OwnPunch", "PunchForStaff"] {
            assert!(
                choices.contains(&schema_reference(choice)),
                "{name:?}: {choice} is not in {choices:?}"
            );
        }
    }
}

#[test]
fn t230_punches_the_own_punch_is_only_a_pin_of_4_to_8_digits() {
    let staffing = load("staffing");
    let punch = schema(&staffing, "OwnPunch");
    assert_eq!(punch["required"], json!(["pin"]));
    assert_eq!(keys(&punch["properties"]), ["pin"]);
    assert_eq!(punch["additionalProperties"], false);
    let pin = &punch["properties"]["pin"];
    assert_eq!(pin["type"], "string");
    assert_eq!(pin["pattern"], r"^\d{4,8}$");
}

#[test]
fn t230_punches_a_punch_for_somebody_else_always_says_why() {
    let staffing = load("staffing");
    let punch = schema(&staffing, "PunchForStaff");
    assert_eq!(sorted_texts(&punch["required"]), ["reason", "staff_id"]);
    assert_eq!(keys(&punch["properties"]), ["reason", "staff_id"]);
    assert_eq!(punch["additionalProperties"], false);
    let reason = &punch["properties"]["reason"];
    assert_eq!(reason["type"], "string");
    assert_eq!(reason["minLength"], 3);
    assert_eq!(reason["maxLength"], 500);
}

// T230 record of a month

#[test]
fn t230_record_of_a_month_needs_a_month_and_can_take_a_person_and_a_format() {
    let staffing = load("staffing");
    let entries = route(&staffing, ENTRIES);
    let month = parameter(entries, "month");
    assert_eq!(month["in"], "query");
    assert_eq!(month["required"], true);
    for (text, is_valid) in [("2026-12", true), ("2026-1", false), ("2026-12-01", false)] {
        assert_eq!(fits_pattern(&month["schema"], text), is_valid, "{text}");
    }

    for name in ["staff_id", "format"] {
        let optional = parameter(entries, name);
        assert_eq!(optional["in"], "query", "{name}");
        assert_ne!(optional["required"], true, "{name}");
    }
    let format = parameter(entries, "format");
    assert_eq!(format["schema"]["enum"], json!(["json", "csv", "pdf"]));
}

#[test]
fn t230_record_of_a_month_answers_json_csv_or_pdf() {
    let staffing = load("staffing");
    let entries = route(&staffing, ENTRIES);
    assert_eq!(statuses(entries), ["200", "400", "401", "403", "503"]);
    assert_eq!(
        keys(&entries["responses"]["200"]["content"]),
        ["application/json", "application/pdf", "text/csv"]
    );
    assert_eq!(
        answer_schema(entries, "200")["$ref"],
        "#/components/schemas/TimeEntryList"
    );
}

#[test]
fn t230_record_of_a_month_lists_the_entries_and_the_people_to_choose_from() {
    let staffing = load("staffing");
    let list = schema(&staffing, "TimeEntryList");
    assert_eq!(sorted_texts(&list["required"]), ["items", "people"]);
    for (field, item) in [("items", "TimeEntry"), ("people", "StaffName")] {
        let property = &list["properties"][field];
        assert_eq!(property["type"], "array", "{field}");
        assert_eq!(
            property["items"]["$ref"],
            format!("#/components/schemas/{item}")
        );
    }
    let person = schema(&staffing, "StaffName");
    assert_eq!(sorted_texts(&person["required"]), ["id", "name"]);
    assert_eq!(keys(&person["properties"]), ["id", "name"]);
}

// T230 time entry

#[test]
fn t230_time_entry_always_has_every_field_and_no_other() {
    let staffing = load("staffing");
    let fields = [
        "clock_in_at",
        "clock_out_at",
        "corrects_id",
        "device_id",
        "edit_reason",
        "edited_by",
        "edited_by_name",
        "id",
        "method",
        "staff_id",
        "staff_name",
        "superseded",
    ];
    let entry = schema(&staffing, "TimeEntry");
    assert_eq!(keys(&entry["properties"]), fields);
    assert_eq!(sorted_texts(&entry["required"]), fields);
    assert_eq!(entry["additionalProperties"], false);
}

#[test]
fn t230_time_entry_can_be_null() {
    let staffing = load("staffing");
    let fields = &schema(&staffing, "TimeEntry")["properties"];
    for field in [
        "clock_out_at",
        "device_id",
        "edited_by",
        "edited_by_name",
        "edit_reason",
        "corrects_id",
    ] {
        assert_eq!(fields[field]["type"], json!(["string", "null"]), "{field}");
    }
}

#[test]
fn t230_time_entry_is_never_null() {
    let staffing = load("staffing");
    let fields = &schema(&staffing, "TimeEntry")["properties"];
    for field in ["id", "staff_id", "staff_name", "clock_in_at"] {
        assert_eq!(fields[field]["type"], "string", "{field}");
    }
}

#[test]
fn t230_time_entry_says_how_it_was_made_and_if_a_correction_replaced_it() {
    let staffing = load("staffing");
    let fields = &schema(&staffing, "TimeEntry")["properties"];
    assert_eq!(fields["method"]["enum"], json!(["pin", "app", "owner"]));
    assert_eq!(fields["superseded"]["type"], "boolean");
}

// T230 correction

#[test]
fn t230_correction_answers_the_corrected_entry_or_one_of_its_errors() {
    let staffing = load("staffing");
    let correct = route(&staffing, CORRECT);
    assert_eq!(
        statuses(correct),
        ["200", "400", "401", "403", "404", "409", "503"]
    );
    assert_eq!(
        answer_schema(correct, "200")["$ref"],
        "#/components/schemas/TimeEntry"
    );
}

#[test]
fn t230_correction_needs_a_reason_and_the_times_are_optional() {
    let staffing = load("staffing");
    let correct = route(&staffing, CORRECT);
    assert_eq!(correct["requestBody"]["required"], true);
    assert_eq!(
        request_schema(correct)["$ref"],
        "#/components/schemas/EntryCorrection"
    );
    let correction = schema(&staffing, "EntryCorrection");
    assert_eq!(correction["required"], json!(["reason"]));
    assert_eq!(
        keys(&correction["properties"]),
        ["clock_in_at", "clock_out_at", "reason"]
    );
    assert_eq!(correction["additionalProperties"], false);
}

// T230 identity unavailable

#[test]
fn t230_identity_unavailable_says_when_to_try_again() {
    let staffing = load("staffing");
    for name in [CLOCK_IN, CLOCK_OUT, ENTRIES, CORRECT] {
        let operation = route(&staffing, name);
        let unavailable = follow(&staffing, &operation["responses"]["503"]);
        assert_has_all(
            &keys(&unavailable["headers"]),
            &["Retry-After"],
            &format!("{name:?}"),
        );
    }
}

// T230 identity contract

#[test]
fn t230_identity_contract_a_service_reads_the_names_of_the_staff_and_nothing_private() {
    let identity = load("identity");
    let list = route(&identity, STAFF_LIST);
    assert_eq!(statuses(list), ["200", "401", "403"]);
    let answer = follow(&identity, answer_schema(list, "200"));
    assert_eq!(answer["required"], json!(["staff"]));
    let staff = &answer["properties"]["staff"];
    assert_eq!(staff["type"], "array");
    let person = follow(&identity, &staff["items"]);
    assert_eq!(
        sorted_texts(&person["required"]),
        ["id", "is_active", "name"]
    );
    assert_eq!(keys(&person["properties"]), ["id", "is_active", "name"]);
    assert_eq!(person["properties"]["is_active"]["type"], "boolean");
}

#[test]
fn t230_identity_contract_a_service_checks_one_pin() {
    let identity = load("identity");
    let check = route(&identity, PIN_CHECK);
    assert_eq!(statuses(check), ["200", "400", "401", "403", "404"]);
    assert_eq!(check["requestBody"]["required"], true);
    let body = follow(&identity, request_schema(check));
    assert_eq!(body["required"], json!(["pin"]));
    assert_eq!(keys(&body["properties"]), ["pin"]);
    assert_eq!(body["additionalProperties"], false);
    assert_eq!(body["properties"]["pin"]["pattern"], r"^\d{4,8}$");
}

#[test]
fn t230_identity_contract_the_answer_says_the_result_the_attempts_left_and_the_end_of_the_lock() {
    let identity = load("identity");
    let check = route(&identity, PIN_CHECK);
    assert_eq!(
        answer_schema(check, "200")["$ref"],
        "#/components/schemas/PinCheck"
    );
    let result = schema(&identity, "PinCheck");
    let names = ["attempts_left", "locked_until", "result"];
    assert_eq!(sorted_texts(&result["required"]), names);
    let fields = &result["properties"];
    assert_eq!(keys(fields), names);
    assert_eq!(
        fields["result"]["enum"],
        json!(["ok", "wrong_pin", "locked", "no_pin"])
    );
    assert_eq!(fields["attempts_left"]["type"], json!(["integer", "null"]));
    assert_eq!(fields["locked_until"]["type"], json!(["string", "null"]));
    assert_eq!(fields["locked_until"]["format"], "date-time");
}
