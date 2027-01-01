//! The contract of the QR of a table and of the printers.

mod common;

use common::{
    accept, answer_schema, assert_access, assert_closed, assert_exact_fields, assert_has_all,
    assert_includes, assert_needs_idempotency_key, assert_refers_to, assert_refused,
    assert_specified, event, follow, keys, load, operation, parameter, request_schema, schema,
    sorted_texts, statuses, texts,
};
use contracts::openapi::Document;
use serde_json::{Value, json};

/// Method and path of the routes of the QR, in booking.yaml, venue.yaml and ordering.yaml.
const ROTATE: (&str, &str) = ("post", "/tables/{id}/qr");
const READ: (&str, &str) = ("get", "/qr/{token}");
const RESOLVE: (&str, &str) = ("get", "/internal/qr/{token}");
const TABLE: (&str, &str) = ("get", "/internal/venue/tables/{id}");
const ORDER: (&str, &str) = ("post", "/qr/{token}/orders");

/// Method and path of the routes of hardware.yaml.
const LIST: (&str, &str) = ("get", "/printers");
const ADD: (&str, &str) = ("post", "/printers");
const REVOKE: (&str, &str) = ("delete", "/printers/{id}");
const NEXT: (&str, &str) = ("get", "/print-jobs/next");
const ACK: (&str, &str) = ("post", "/print-jobs/{id}/ack");

fn route<'a>(document: &'a Document, (method, path): (&str, &str)) -> &'a Value {
    operation(document, method, path)
}

fn assert_takes_from_path(operation: &Value, name: &str, what: &str) {
    assert_includes(
        parameter(operation, name),
        &json!({ "name": name, "in": "path", "required": true }),
        what,
    );
}

// T229 contract versions

#[test]
fn t229_contract_versions_moves_the_three_contracts_one_minor_version() {
    let rows = [
        ("booking", "0.5.0"),
        ("venue", "0.10.0"),
        ("ordering", "0.17.0"),
    ];
    for (service, version) in rows {
        assert_eq!(load(service).raw["info"]["version"], version, "{service}");
    }
}

// T229 every route

#[test]
fn t229_every_route_is_specified_with_its_access_and_its_path_parameter() {
    let booking = load("booking");
    let venue = load("venue");
    let ordering = load("ordering");
    let settings = "admin:settings.manage";
    let rows = [
        (&booking, ROTATE, "postTablesByIdQr", settings, "id"),
        (&booking, READ, "getQrByToken", "pub", "token"),
        (&booking, RESOLVE, "getInternalQrByToken", "sys", "token"),
        (&venue, TABLE, "getInternalVenueTable", "sys", "id"),
        (&ordering, ORDER, "postQrByTokenOrders", "pub", "token"),
    ];
    for (document, name, id, access, parameter) in rows {
        let operation = route(document, name);
        assert_eq!(operation["operationId"], id);
        assert_access(operation, access, id);
        assert_takes_from_path(operation, parameter, id);
    }
}

// T229 booking contract

#[test]
fn t229_booking_contract_a_manager_creates_or_rotates_the_qr_of_a_table() {
    let booking = load("booking");
    let rotate = route(&booking, ROTATE);
    assert_eq!(statuses(rotate), ["201", "401", "403", "404", "503"]);
    assert_refers_to(answer_schema(rotate, "201"), "TableQr", "201");
    let headers = keys(&rotate["responses"]["503"]["headers"]);
    assert_has_all(&headers, &["Retry-After"], "503");
}

#[test]
fn t229_booking_contract_anyone_reads_the_table_of_a_qr() {
    let booking = load("booking");
    let read = route(&booking, READ);
    assert_eq!(statuses(read), ["200", "404", "410", "429", "503"]);
    assert_refers_to(answer_schema(read, "200"), "QrTable", "200");
}

#[test]
fn t229_booking_contract_a_service_resolves_a_qr() {
    let booking = load("booking");
    let resolve = route(&booking, RESOLVE);
    assert_eq!(
        statuses(resolve),
        ["200", "401", "403", "404", "410", "503"]
    );
    assert_refers_to(answer_schema(resolve, "200"), "QrTable", "200");
}

#[test]
fn t229_booking_contract_only_the_answer_of_a_rotation_has_the_token_128_random_bits_in_hex() {
    let booking = load("booking");
    let rotated = schema(&booking, "TableQr");
    let fields = ["table_id", "table_label", "token", "url"];
    assert_eq!(rotated["required"], json!(fields));
    assert_exact_fields(rotated, &fields, "TableQr");
    assert_eq!(rotated["properties"]["token"]["pattern"], "^[0-9a-f]{32}$");
    let table = schema(&booking, "QrTable");
    let fields = ["table_id", "table_label", "zone_name"];
    assert_eq!(table["required"], json!(fields));
    assert_exact_fields(table, &fields, "QrTable");
}

// T229 venue contract

#[test]
fn t229_venue_contract_a_service_reads_one_table() {
    let venue = load("venue");
    let read = route(&venue, TABLE);
    assert_eq!(statuses(read), ["200", "401", "403", "404"]);
    assert_refers_to(answer_schema(read, "200"), "VenueTable", "200");
    let table = schema(&venue, "VenueTable");
    assert_eq!(
        table["required"],
        json!(["id", "label", "zone_name", "is_active"])
    );
    assert_closed(table, "VenueTable");
    assert_eq!(table["properties"]["is_active"]["type"], "boolean");
}

// T229 ordering contract

#[test]
fn t229_ordering_contract_a_guest_orders_from_the_qr_with_an_idempotency_key() {
    let ordering = load("ordering");
    let order = route(&ordering, ORDER);
    assert_needs_idempotency_key(order, "the order");
    assert_eq!(
        statuses(order),
        ["201", "400", "404", "409", "410", "422", "429", "503"]
    );
    assert_eq!(order["requestBody"]["required"], true);
    assert_refers_to(request_schema(order), "QrOrder", "the body");
    assert_refers_to(answer_schema(order, "201"), "PlacedOrder", "201");
    let headers = keys(&order["responses"]["201"]["headers"]);
    assert_has_all(&headers, &["Set-Cookie"], "201");
}

#[test]
fn t229_ordering_contract_the_order_has_no_pickup_payment_mode_table_or_price() {
    let ordering = load("ordering");
    let order = schema(&ordering, "QrOrder");
    assert_eq!(sorted_texts(&order["required"]), ["customer_name", "items"]);
    assert_closed(order, "QrOrder");
    assert_eq!(
        keys(&order["properties"]),
        [
            "customer_email",
            "customer_name",
            "customer_phone",
            "items",
            "locale",
            "notes",
            "promo_code",
        ]
    );
}

#[test]
fn t229_ordering_contract_a_quote_can_price_a_table_cart() {
    let ordering = load("ordering");
    let pickup = &schema(&ordering, "QuoteRequest")["properties"]["pickup"];
    let description = pickup["description"].as_str().unwrap_or_default();
    assert!(description.contains("\"table\""), "{description}");
}

#[test]
fn t229_ordering_contract_a_console_card_always_says_its_table_null_for_other_orders() {
    let ordering = load("ordering");
    let card = schema(&ordering, "ConsoleCard");
    assert_has_all(&texts(&card["required"]), &["table_label"], "ConsoleCard");
    assert_eq!(
        card["properties"]["table_label"]["type"],
        json!(["string", "null"])
    );
}

// T232 contract versions

#[test]
fn t232_contract_versions_releases_contracts_0_85_0_with_the_version_of_hardware() {
    let hardware = load("hardware");
    // Cargo takes this version from the Cargo.toml of the crate contracts.
    assert_eq!(env!("CARGO_PKG_VERSION"), "0.85.0");
    assert_eq!(hardware.raw["info"]["version"], "0.4.0");
}

// T232 every route

#[test]
fn t232_every_route_is_specified_with_its_access_and_its_answers() {
    let hardware = load("hardware");
    let manage = "admin:hardware.manage";
    let rows = [
        (LIST, "getPrinters", manage, vec!["200", "401", "403"]),
        (
            ADD,
            "postPrinters",
            manage,
            vec!["201", "400", "401", "403", "409"],
        ),
        (
            REVOKE,
            "deletePrintersById",
            manage,
            vec!["204", "401", "403", "404"],
        ),
        (NEXT, "getPrintJobsNext", "auth", vec!["200", "204", "401"]),
        (
            ACK,
            "postPrintJobsByIdAck",
            "auth",
            vec!["204", "400", "401", "404"],
        ),
    ];
    for (name, id, access, wanted) in rows {
        assert_specified(route(&hardware, name), id, access, &wanted);
    }
}

#[test]
fn t232_every_route_takes_the_id_from_the_path() {
    let hardware = load("hardware");
    for (what, name) in [("revoke", REVOKE), ("ack", ACK)] {
        assert_takes_from_path(route(&hardware, name), "id", what);
    }
}

// T232 printers

#[test]
fn t232_printers_lists_the_printers_with_their_state_and_never_a_token() {
    let hardware = load("hardware");
    let answer = follow(&hardware, answer_schema(route(&hardware, LIST), "200"));
    assert_eq!(answer["required"], json!(["items"]));
    let items = &answer["properties"]["items"];
    assert_eq!(items["type"], "array");
    assert_refers_to(&items["items"], "Printer", "the items");
    let printer = schema(&hardware, "Printer");
    let wanted = [
        "bridge_online",
        "error",
        "id",
        "name",
        "pending_jobs",
        "station",
    ];
    assert_exact_fields(printer, &wanted, "Printer");
    let fields = &printer["properties"];
    assert_eq!(fields["bridge_online"]["type"], "boolean");
    assert_eq!(fields["pending_jobs"]["type"], "integer");
    assert_eq!(fields["error"]["type"], json!(["string", "null"]));
    assert_eq!(
        fields["error"]["enum"],
        json!([
            "paper_out",
            "printer_offline",
            "printer_error",
            "bridge_offline",
            null,
        ])
    );
}

#[test]
fn t232_printers_adds_a_printer_from_a_name_and_a_station() {
    let hardware = load("hardware");
    let add = route(&hardware, ADD);
    assert_eq!(add["requestBody"]["required"], true);
    let body = follow(&hardware, request_schema(add));
    assert_exact_fields(body, &["name", "station"], "the body");
    assert_includes(
        &body["properties"]["name"],
        &json!({ "type": "string", "minLength": 1, "maxLength": 40 }),
        "the name",
    );
    assert_includes(
        &body["properties"]["station"],
        &json!({ "type": "string", "pattern": "^[a-z][a-z0-9-]{0,19}$" }),
        "the station",
    );
}

#[test]
fn t232_printers_answers_the_new_printer_with_its_token() {
    let hardware = load("hardware");
    let answer = answer_schema(route(&hardware, ADD), "201");
    assert_refers_to(answer, "NewPrinter", "201");
    let printer = schema(&hardware, "NewPrinter");
    let fields = ["id", "name", "station", "token"];
    assert_exact_fields(printer, &fields, "NewPrinter");
}

// T232 print jobs

#[test]
fn t232_print_jobs_gives_the_next_job_with_its_ticket() {
    let hardware = load("hardware");
    let next = route(&hardware, NEXT);
    assert_refers_to(answer_schema(next, "200"), "PrintJob", "200");
    assert_eq!(next["responses"]["204"].get("content"), None);
    let job = schema(&hardware, "PrintJob");
    let fields = ["created_at", "id", "station", "ticket"];
    assert_exact_fields(job, &fields, "PrintJob");
    assert_includes(
        &job["properties"]["created_at"],
        &json!({ "type": "string", "format": "date-time" }),
        "created_at",
    );
}

#[test]
fn t232_print_jobs_a_ticket_has_what_is_printed_and_nothing_about_the_customer() {
    let hardware = load("hardware");
    let job = schema(&hardware, "PrintJob");
    let ticket = follow(&hardware, &job["properties"]["ticket"]);
    let wanted = ["channel", "items", "number", "table_label"];
    assert_exact_fields(ticket, &wanted, "the ticket");
    let fields = &ticket["properties"];
    assert_eq!(fields["number"]["type"], "string");
    assert_eq!(fields["channel"]["enum"], json!(["bar", "table", "phone"]));
    assert_eq!(fields["table_label"]["type"], json!(["string", "null"]));

    let line = follow(&hardware, &fields["items"]["items"]);
    let fields = &line["properties"];
    assert_eq!(keys(fields), ["id", "modifiers", "name", "note", "qty"]);
    assert_eq!(
        sorted_texts(&line["required"]),
        ["id", "name", "note", "qty"]
    );
    assert_closed(line, "a line");
    assert_includes(
        &fields["qty"],
        &json!({ "type": "integer", "minimum": 1 }),
        "qty",
    );
    assert_eq!(fields["note"]["type"], json!(["string", "null"]));
}

#[test]
fn t232_print_jobs_an_ack_says_printed_or_failed_with_the_reason() {
    let hardware = load("hardware");
    let ack = route(&hardware, ACK);
    assert_eq!(ack["requestBody"]["required"], true);
    let body = follow(&hardware, request_schema(ack));
    let options = body["oneOf"].as_array().expect("the body is a choice");
    assert_eq!(options.len(), 2);
    let option_for = |wanted: &str| {
        let mut options = options.iter().map(|option| follow(&hardware, option));
        options
            .find(|option| first_value(&option["properties"]["status"]) == wanted)
            .unwrap_or_else(|| panic!("no option says {wanted}"))
    };
    assert_exact_fields(option_for("printed"), &["status"], "printed");
    let failed = option_for("failed");
    assert_exact_fields(failed, &["error", "status"], "failed");
    assert_eq!(
        failed["properties"]["error"]["enum"],
        json!(["paper_out", "printer_offline", "printer_error"])
    );
}

/// The only value of a schema with `const`, or the first one of its `enum`.
fn first_value(schema: &Value) -> &Value {
    schema.get("const").unwrap_or(&schema["enum"][0])
}

// T232 events

#[test]
fn t232_events_order_items_sent_can_carry_the_ticket() {
    let mut at_the_bar = ticket();
    at_the_bar["channel"] = json!("bar");
    at_the_bar["table_label"] = Value::Null;
    let rows = [
        ("without a ticket", items_sent(None)),
        ("with a ticket", items_sent(Some(ticket()))),
        ("with a ticket of the bar", items_sent(Some(at_the_bar))),
    ];
    for (what, event) in rows {
        accept("order.items_sent", &event, what);
    }
}

#[test]
fn t232_events_order_items_sent_refuses_a_ticket_with() {
    let mut customer_name = ticket();
    customer_name["customer_name"] = json!("Ana");
    let mut another_channel = ticket();
    another_channel["channel"] = json!("app");
    let mut without_units = ticket();
    without_units["items"][0]["qty"] = json!(0);
    let rows = [
        ("a customer name", customer_name),
        ("another channel", another_channel),
        ("a line without units", without_units),
    ];
    for (what, bad) in rows {
        assert_refused("order.items_sent", &items_sent(Some(bad)), what);
    }
}

fn ticket() -> Value {
    json!({
        "number": "12",
        "channel": "table",
        "table_label": "4",
        "items": [{ "id": "i1", "name": "Pulpo á feira", "qty": 2, "note": null }],
    })
}

fn items_sent(ticket: Option<Value>) -> Value {
    let mut data = json!({ "order_id": "o1", "item_ids": ["i1"], "station": "kitchen" });
    if let Some(ticket) = ticket {
        data["ticket"] = ticket;
    }
    event("order.items_sent", "ordering", &data)
}

#[test]
fn t232_events_print_failed_can_name_the_printer_and_count_the_waiting_jobs() {
    let mut data = json!({ "job_id": "j1", "printer_id": "p1", "error": "paper_out" });
    let failed = event("print.failed", "hardware", &data);
    accept("print.failed", &failed, "only the required fields");

    data["pending_jobs"] = json!("2");
    let failed = event("print.failed", "hardware", &data);
    assert_refused("print.failed", &failed, "the waiting jobs as text");

    data["printer_name"] = json!("Cocina");
    data["pending_jobs"] = json!(2);
    let failed = event("print.failed", "hardware", &data);
    accept("print.failed", &failed, "with the name and the count");
}
