//! All 21 openapi documents and all events of asyncapi.yaml at once.
//! The two lists in `fixtures/` say what must be there.

mod common;

use std::path::PathBuf;
use std::{env, fs};

use common::{accept, assert_has_all, assert_refused, asyncapi, fits_pattern, keys, load, texts};
use contracts::check::lint;
use contracts::events::{
    audit, booking, catalog, content, customers, fiscal, growth, hardware, identity, intel,
    inventory, notify, ops, ordering, payments, procurement, staffing, venue,
};
use contracts::openapi;
use serde::de::value::Error;
use serde::de::{Deserialize, Deserializer, Error as _, Visitor};
use serde_json::{Map, Value, json};

const SERVICES: [&str; 21] = [
    "gateway",
    "identity",
    "venue",
    "realtime",
    "catalog",
    "ordering",
    "reports",
    "payments",
    "inventory",
    "customers",
    "content",
    "notify",
    "ops",
    "fiscal",
    "growth",
    "booking",
    "staffing",
    "hardware",
    "channels",
    "intel",
    "procurement",
];

/// So many events asyncapi.yaml has. The blueprint lists 47 of them.
const EVENTS: usize = 53;

// openapi files

#[test]
fn openapi_files_has_one_file_for_each_of_the_21_services() {
    let mut wanted = SERVICES.map(|service| format!("{service}.yaml"));
    wanted.sort();
    assert_eq!(openapi_files(), wanted);
}

#[test]
fn openapi_files_has_in_exactly_one_file_the_file_of_its_service() {
    let files = openapi_files();
    let documents: Vec<_> = files
        .iter()
        .map(|file| (file, load(file.trim_end_matches(".yaml"))))
        .collect();
    let faults = routes().into_iter().filter_map(|route| {
        let has_route = |document: &openapi::Document| {
            document.raw["paths"][&route.path]
                .get(&route.method)
                .is_some()
        };
        let found: Vec<_> = documents
            .iter()
            .filter(|(_, document)| has_route(document))
            .map(|(file, _)| file.as_str())
            .collect();
        let wanted = format!("{}.yaml", route.service);
        (found != [wanted.as_str()])
            .then(|| format!("{} {}: {found:?}, not {wanted}", route.method, route.path))
    });
    assert_no_faults(faults);
}

// asyncapi.yaml

#[test]
fn asyncapi_yaml_has_a_message_for_with_the_envelope_and_its_payload_keys() {
    let envelope = ["id", "type", "occurred_at", "producer", "venue_id", "data"];
    let document = asyncapi();
    for event in blueprint_events() {
        let message = &document["components"]["messages"][&event.name];
        let payload = &message["payload"];
        assert_eq!(texts(&payload["required"]), envelope, "{}", event.name);
        let data = keys(&payload["properties"]["data"]["properties"]);
        let wanted: Vec<&str> = event.payload_keys.iter().map(String::as_str).collect();
        assert_has_all(&data, &wanted, &event.name);
    }
}

// generated openapi types. Here the loader gives the operations, not a generated file.

#[test]
fn generated_openapi_types_has_src_generated_ts_with_every_route_of_the_service() {
    let routes = routes();
    let mut faults = Vec::new();
    for service in SERVICES {
        let operations = openapi::operations(service)
            .unwrap_or_else(|error| panic!("{service}.yaml does not load: {error}"));
        let of_service = routes.iter().filter(|route| route.service == service);
        for Route { method, path, .. } in of_service {
            let is_there = operations
                .iter()
                .any(|operation| operation.method == *method && operation.path == *path);
            if !is_there {
                faults.push(format!("{service}: {method} {path} is missing"));
            }
        }
    }
    assert_no_faults(faults);
}

// event zod schemas. Here they are the structs.

#[test]
fn event_zod_schemas_data_schema_has_exactly_the_payload_keys() {
    let blueprint = blueprint_events();
    let structs: [(&str, Vec<&str>); EVENTS] = [
        (
            "agenda.published",
            struct_fields::<content::AgendaPublished>(),
        ),
        ("alert.raised", struct_fields::<notify::AlertRaised>()),
        ("audit.entry", struct_fields::<audit::AuditEntry>()),
        (
            "business_day.closed",
            struct_fields::<ops::BusinessDayClosed>(),
        ),
        (
            "consent.changed",
            struct_fields::<customers::ConsentChanged>(),
        ),
        (
            "cost.snapshot_updated",
            struct_fields::<procurement::CostSnapshotUpdated>(),
        ),
        (
            "customer.created",
            struct_fields::<customers::CustomerCreated>(),
        ),
        (
            "customer.erasure_requested",
            struct_fields::<customers::CustomerErasureRequested>(),
        ),
        (
            "customer.export_ready",
            struct_fields::<customers::CustomerExportReady>(),
        ),
        (
            "customer.registered",
            struct_fields::<identity::CustomerRegistered>(),
        ),
        ("device.revoked", struct_fields::<identity::DeviceRevoked>()),
        ("erasure.done", struct_fields::<customers::ErasureDone>()),
        (
            "feedback.received",
            struct_fields::<growth::FeedbackReceived>(),
        ),
        (
            "fiscal.record_created",
            struct_fields::<fiscal::FiscalRecordCreated>(),
        ),
        (
            "forecast.updated",
            struct_fields::<intel::ForecastUpdated>(),
        ),
        ("gift_card.paid", struct_fields::<payments::GiftCardPaid>()),
        (
            "goods.received",
            struct_fields::<procurement::GoodsReceived>(),
        ),
        (
            "inventory.release_stock",
            struct_fields::<ordering::ReleaseStock>(),
        ),
        (
            "inventory.reserve_stock",
            struct_fields::<ordering::ReserveStock>(),
        ),
        (
            "loyalty.stamp_added",
            struct_fields::<growth::LoyaltyStampAdded>(),
        ),
        (
            "menu.availability",
            struct_fields::<catalog::MenuAvailability>(),
        ),
        (
            "notification.failed",
            struct_fields::<notify::NotificationFailed>(),
        ),
        (
            "order.cancelled",
            struct_fields::<ordering::OrderCancelled>(),
        ),
        (
            "order.collected",
            struct_fields::<ordering::OrderCollected>(),
        ),
        ("order.created", struct_fields::<ordering::OrderCreated>()),
        (
            "order.items_sent",
            struct_fields::<ordering::OrderItemsSent>(),
        ),
        (
            "order.status_changed",
            struct_fields::<ordering::OrderStatusChanged>(),
        ),
        ("payment.comped", struct_fields::<payments::PaymentComped>()),
        ("payment.failed", struct_fields::<payments::PaymentFailed>()),
        (
            "payment.refund_requested",
            struct_fields::<ordering::PaymentRefundRequested>(),
        ),
        (
            "payment.refunded",
            struct_fields::<payments::PaymentRefunded>(),
        ),
        (
            "payment.requested",
            struct_fields::<ordering::PaymentRequested>(),
        ),
        (
            "payment.succeeded",
            struct_fields::<payments::PaymentSucceeded>(),
        ),
        (
            "payment_method.removed",
            struct_fields::<payments::PaymentMethodRemoved>(),
        ),
        (
            "payment_method.saved",
            struct_fields::<payments::PaymentMethodSaved>(),
        ),
        (
            "permissions.changed",
            struct_fields::<identity::PermissionsChanged>(),
        ),
        ("print.failed", struct_fields::<hardware::PrintFailed>()),
        (
            "product.updated",
            struct_fields::<catalog::ProductUpdated>(),
        ),
        (
            "recipe.updated",
            struct_fields::<inventory::RecipeUpdated>(),
        ),
        (
            "reservation.created",
            struct_fields::<booking::ReservationCreated>(),
        ),
        ("shift.closed", struct_fields::<payments::ShiftClosed>()),
        ("staff.invited", struct_fields::<identity::StaffInvited>()),
        (
            "staff.signed_in",
            struct_fields::<identity::StaffSignedIn>(),
        ),
        (
            "stock.depleted",
            struct_fields::<inventory::StockDepleted>(),
        ),
        ("stock.low", struct_fields::<inventory::StockLow>()),
        (
            "stock.reserved",
            struct_fields::<inventory::StockReserved>(),
        ),
        (
            "stock.restored",
            struct_fields::<inventory::StockRestored>(),
        ),
        ("table.called", struct_fields::<ordering::TableCalled>()),
        ("ticket.settled", struct_fields::<ordering::TicketSettled>()),
        (
            "timeclock.punched",
            struct_fields::<staffing::TimeclockPunched>(),
        ),
        (
            "venue.hours_changed",
            struct_fields::<venue::VenueHoursChanged>(),
        ),
        ("venue.status", struct_fields::<venue::VenueStatus>()),
        (
            "whatsapp.message_received",
            struct_fields::<notify::WhatsappMessageReceived>(),
        ),
    ];
    let document = asyncapi();
    let messages = &document["components"]["messages"];
    let with_struct: Vec<&str> = structs.iter().map(|(name, _)| *name).collect();
    assert_eq!(with_struct, keys(messages), "the events of asyncapi.yaml");

    let mut faults = Vec::new();
    for (name, mut fields) in structs {
        fields.sort_unstable();
        let in_contract = keys(&messages[name]["payload"]["properties"]["data"]["properties"]);
        if fields != in_contract {
            faults.push(format!("{name}: {fields:?}, not {in_contract:?}"));
        }
        // The blueprint does not list every event.
        let Some(event) = blueprint.iter().find(|event| event.name == name) else {
            continue;
        };
        let mut payload_keys = event.payload_keys.clone();
        payload_keys.sort();
        if fields != payload_keys {
            faults.push(format!("{name}: {fields:?}, not {payload_keys:?}"));
        }
    }
    assert_no_faults(faults);
}

/// The rows are the events of asyncapi.yaml, so an event without a struct is red here.
#[test]
fn event_zod_schemas_accepts_a_valid_envelope_and_rejects_a_broken_one() {
    let document = asyncapi();
    let messages = document["components"]["messages"].as_object();
    let messages = messages.expect("asyncapi.yaml has messages");
    assert_eq!(messages.len(), EVENTS);

    for (name, message) in messages {
        let payload = &message["payload"];
        let valid = sample_of(payload);
        accept(name, &valid, "a sample");

        let mut other_type = valid.clone();
        other_type["type"] = json!("other.event");
        assert_refused(name, &other_type, "another type");

        // The original leaves out the first key of its list only.
        for key in texts(&payload["properties"]["data"]["required"]) {
            let mut without_key = valid.clone();
            let data = without_key["data"].as_object_mut().expect("there is data");
            data.remove(key).expect("the sample has the key");
            assert_refused(name, &without_key, &format!("without {key}"));
        }

        let mut with_extra = valid;
        with_extra["data"]["extra"] = json!(1);
        assert_refused(name, &with_extra, "an extra key");
    }

    for event in blueprint_events() {
        let data = &messages[&event.name]["payload"]["properties"]["data"];
        let first_key = event.payload_keys.first().expect("an event has keys");
        assert_has_all(&texts(&data["required"]), &[first_key], &event.name);
    }
}

// spectral lint. Here it is contracts::check::lint.

#[test]
fn spectral_lint_passes_for_every_openapi_file() {
    let files = openapi_files();
    assert_eq!(files.len(), SERVICES.len(), "{files:?}");
    let faults = files.iter().flat_map(|file| {
        let findings = lint(&contract_text(&format!("openapi/{file}")));
        findings
            .into_iter()
            .map(move |finding| format!("{file}: {finding}"))
    });
    assert_no_faults(faults);
}

#[test]
fn spectral_lint_passes_for_asyncapi_yaml() {
    assert_no_faults(lint(&contract_text("asyncapi.yaml")));
}

/// The broken document of the original, then one fault at a time in a good document.
/// Each finding names the operation or the place.
#[test]
fn spectral_lint_fails_for_a_broken_spec() {
    let original = lint(include_str!("fixtures/broken-openapi.yaml"));
    let mut faults = Vec::new();
    for wanted in [
        ["get /orders", "operationId"],
        ["get /orders", "summary"],
        ["get /orders", "x-access"],
        ["#/components/schemas/Missing", "$ref"],
    ] {
        if !original.iter().any(|finding| names_all(finding, &wanted)) {
            faults.push(format!("the original: no {wanted:?} in {original:?}"));
        }
    }

    for (what, text) in good_documents() {
        let findings = lint(&text);
        if !findings.is_empty() {
            faults.push(format!("{what}: {findings:?}"));
        }
    }
    for (what, text, wanted) in broken_documents() {
        let findings = lint(&text);
        let is_named = findings.iter().all(|finding| names_all(finding, &wanted));
        if findings.is_empty() || !is_named {
            faults.push(format!("{what}: {findings:?} does not name {wanted:?}"));
        }
    }
    assert_no_faults(faults);
}

const GOOD: &str = r##"
openapi: 3.1.0
paths:
  /orders/{order_id}:
    get:
      summary: Read an order
      operationId: getOrder
      x-access: pub
      parameters:
        - { name: order_id, in: path, required: true, schema: { type: string } }
      responses:
        "200":
          content: { application/json: { schema: { $ref: "#/components/schemas/Order" } } }
        "404":
          content: { application/json: { example: { error: { code: not_found, message: Gone } } } }
    delete:
      summary: Cancel an order
      operationId: cancelOrder
      x-access: auth
      parameters:
        - $ref: "#/components/parameters/OrderId"
      responses: { "204": { description: Done } }
  /orders/{order_id}/lines/{line_id}:
    post:
      summary: Change a line
      operationId: changeLine
      x-access: admin:orders.manage
      parameters:
        - $ref: "#/components/parameters/OrderId"
        - { name: line_id, in: path, required: true, schema: { type: string } }
      responses:
        "409":
          content: { application/json: { schema: { $ref: "#/components/schemas/Refusal" } } }
        "410":
          content: { application/json: { schema: { $ref: "#/components/schemas/Expired" } } }
components:
  parameters:
    OrderId: { name: order_id, in: path, required: true, schema: { type: string } }
  schemas:
    Order: { type: object }
    Refusal:
      properties: { error: { properties: { code: { enum: [split_open, line_sent] } } } }
    Expired:
      properties: { error: { properties: { code: { const: link_expired } } } }
"##;

/// The good document with one text in the place of another.
fn good_with(old: &str, new: &str) -> String {
    assert_eq!(GOOD.matches(old).count(), 1, "{old} stands there once");
    GOOD.replace(old, new)
}

const PARAMETER: &str =
    "        - { name: order_id, in: path, required: true, schema: { type: string } }";

const SECOND_PARAMETER: &str =
    "        - { name: line_id, in: path, required: true, schema: { type: string } }\n";

fn good_documents() -> Vec<(&'static str, String)> {
    let for_the_path = "  /orders/{order_id}:\n    parameters:\n      - { name: order_id, in: path, required: true }";
    vec![
        ("the good document", GOOD.to_string()),
        (
            "a parameter of the whole path",
            good_with("  /orders/{order_id}:", for_the_path).replace(PARAMETER, "        []"),
        ),
    ]
}

/// What is wrong, the document, and what each finding must name.
fn broken_documents() -> Vec<(&'static str, String, Vec<&'static str>)> {
    let get = "get /orders/{order_id}";
    let post = "post /orders/{order_id}/lines/{line_id}";
    let asyncapi = "asyncapi: 3.0.0\nchannels: { a: { messages: { b: { $ref: '#/components/messages/Gone' } } } }";
    vec![
        (
            "no operationId",
            good_with("      operationId: getOrder\n", ""),
            vec![get, "operationId"],
        ),
        (
            "an empty operationId",
            good_with("operationId: getOrder", "operationId:"),
            vec![get, "operationId"],
        ),
        (
            "no summary",
            good_with("      summary: Read an order\n", ""),
            vec![get, "summary"],
        ),
        (
            "an empty summary",
            good_with("summary: Read an order", "summary: ''"),
            vec![get, "summary"],
        ),
        (
            "no summary at a post",
            good_with("      summary: Change a line\n", ""),
            vec![post, "summary"],
        ),
        (
            "an empty x-access",
            good_with("x-access: pub", "x-access: ''"),
            vec![get, "x-access"],
        ),
        (
            "no x-access",
            good_with("      x-access: pub\n", ""),
            vec![get, "x-access"],
        ),
        (
            "no x-access at the last operation",
            good_with("      x-access: auth\n", ""),
            vec!["delete /orders/{order_id}", "x-access"],
        ),
        (
            "the same operationId twice",
            good_with("cancelOrder", "getOrder"),
            vec!["operationId", "getOrder"],
        ),
        (
            "the same operationId on two paths",
            good_with("changeLine", "getOrder"),
            vec!["operationId", "getOrder"],
        ),
        (
            "a $ref without target",
            good_with("#/components/schemas/Order", "#/components/schemas/Gone"),
            vec!["$ref", "#/components/schemas/Gone"],
        ),
        (
            "a $ref without target in a list",
            good_with(
                "Order: { type: object }",
                "Order: { anyOf: [{ $ref: '#/components/schemas/Gone' }] }",
            ),
            vec!["$ref", "#/components/schemas/Gone"],
        ),
        (
            "a $ref to another file",
            good_with("#/components/schemas/Order", "other.yaml#/Order"),
            vec!["$ref", "other.yaml#/Order"],
        ),
        (
            "a $ref without target in asyncapi.yaml",
            asyncapi.to_string(),
            vec!["$ref", "#/components/messages/Gone"],
        ),
        (
            "a path parameter that is not declared",
            good_with(PARAMETER, "        []"),
            vec![get, "order_id", "parameter"],
        ),
        (
            "a path parameter that is declared for the query",
            good_with(PARAMETER, "        - { name: order_id, in: query }"),
            vec![get, "order_id", "parameter"],
        ),
        (
            "a second path parameter that is not declared",
            good_with(SECOND_PARAMETER, ""),
            vec![post, "line_id", "parameter"],
        ),
        (
            "an error code with a dash in a list of codes",
            good_with("line_sent", "line-sent"),
            vec!["error code", "line-sent"],
        ),
        (
            "a fixed error code with a large letter",
            good_with("link_expired", "Link_expired"),
            vec!["error code", "Link_expired"],
        ),
        (
            "an error code with a large letter",
            good_with("code: not_found", "code: Not_found"),
            vec!["error code", "Not_found"],
        ),
        (
            "an error code with a dash",
            good_with("code: not_found", "code: not-found"),
            vec!["error code", "not-found"],
        ),
        (
            "an error code that begins with a digit",
            good_with("code: not_found", "code: 3ds_failed"),
            vec!["error code", "3ds_failed"],
        ),
        (
            "no YAML",
            "paths: [".to_string(),
            vec!["not a valid document"],
        ),
        ("an empty text", String::new(), vec!["not a valid document"]),
        (
            "a text without any key",
            "hello".to_string(),
            vec!["not a valid document"],
        ),
    ]
}

fn names_all(finding: &str, wanted: &[&str]) -> bool {
    wanted.iter().all(|word| finding.contains(word))
}

// Each openapi document

#[test]
fn has_the_shared_error_money_and_cursorpage_components() {
    for service in SERVICES {
        let document = load(service);
        let schemas = keys(&document.raw["components"]["schemas"]);
        assert_has_all(&schemas, &["Error", "Money", "CursorPage"], service);
    }
}

#[test]
fn names_an_access_for_every_operation() {
    let access_rule = json!({ "pattern": r"^(pub|auth|hook|sys|admin:[a-z]+\.[a-z]+)$" });
    let mut faults = Vec::new();
    for service in SERVICES {
        for operation in load(service).operations() {
            let access = operation.access.unwrap_or_default();
            if !fits_pattern(&access_rule, &access) {
                let (method, path) = (operation.method, operation.path);
                faults.push(format!("{service} {method} {path}: {access:?}"));
            }
        }
    }
    assert_no_faults(faults);
}

#[test]
fn declares_error_codes_as_lowercase_snake_case() {
    for service in SERVICES {
        let document = load(service);
        let error = &document.raw["components"]["schemas"]["Error"];
        let code = &error["properties"]["error"]["properties"]["code"];
        assert_eq!(code["pattern"], "^[a-z][a-z0-9_]*$", "{service}");
    }
}

// Helpers

struct Route {
    service: String,
    method: String,
    path: String,
}

/// The routes of the blueprint. The method is in small letters, as in the documents.
fn routes() -> Vec<Route> {
    let text = include_str!("fixtures/blueprint-routes.json");
    let rows: Vec<Value> = serde_json::from_str(text).expect("the routes are JSON");
    let routes = rows.iter().map(|row| Route {
        service: text_of(row, "service"),
        method: text_of(row, "method").to_lowercase(),
        path: text_of(row, "path"),
    });
    routes.collect()
}

struct BlueprintEvent {
    name: String,
    payload_keys: Vec<String>,
}

fn blueprint_events() -> Vec<BlueprintEvent> {
    let text = include_str!("fixtures/blueprint-events.json");
    let rows: Vec<Value> = serde_json::from_str(text).expect("the events are JSON");
    let events = rows.iter().map(|row| BlueprintEvent {
        name: text_of(row, "name"),
        payload_keys: texts(&row["payloadKeys"])
            .into_iter()
            .map(str::to_string)
            .collect(),
    });
    events.collect()
}

fn text_of(row: &Value, key: &str) -> String {
    let text = row[key].as_str();
    text.unwrap_or_else(|| panic!("{row} has no text {key}"))
        .to_string()
}

fn contracts_dir() -> PathBuf {
    env::var_os("CONTRACTS_DIR")
        .map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")), PathBuf::from)
}

fn contract_text(file: &str) -> String {
    fs::read_to_string(contracts_dir().join(file))
        .unwrap_or_else(|error| panic!("{file} cannot be read: {error}"))
}

/// The names of the openapi documents, sorted.
fn openapi_files() -> Vec<String> {
    let folder = fs::read_dir(contracts_dir().join("openapi")).expect("there is a folder openapi");
    let names = folder.map(|entry| entry.expect("the folder can be read").file_name());
    let mut files: Vec<String> = names
        .map(|name| name.into_string().expect("the name is a text"))
        .filter(|name| name.ends_with(".yaml"))
        .collect();
    files.sort();
    files
}

fn assert_no_faults(faults: impl IntoIterator<Item = String>) {
    let faults: Vec<String> = faults.into_iter().collect();
    assert!(
        faults.is_empty(),
        "{} faults:\n{}",
        faults.len(),
        faults.join("\n")
    );
}

/// A value that fits a schema. The original gives "x" for every pattern.
fn sample_of(schema: &Value) -> Value {
    if let Some(fixed) = schema.get("const") {
        return fixed.clone();
    }
    if let Some(allowed) = schema.get("enum") {
        return allowed[0].clone();
    }
    if let Some(fields) = schema["properties"].as_object() {
        let fields = fields
            .iter()
            .map(|(key, field)| (key.clone(), sample_of(field)));
        return Value::Object(fields.collect::<Map<_, _>>());
    }
    let kind = match &schema["type"] {
        Value::Array(kinds) => &kinds[0],
        kind => kind,
    };
    match (kind.as_str(), schema["format"].as_str()) {
        (Some("object"), _) => json!({}),
        (Some("integer"), _) => json!(1),
        (Some("boolean"), _) => json!(true),
        (Some("array"), _) => match schema.get("items") {
            Some(items) => json!([sample_of(items)]),
            None => json!([]),
        },
        (_, Some("date-time")) => json!("2026-01-01T00:00:00.000Z"),
        (_, Some("date")) => json!("2026-01-01"),
        (_, Some("uuid")) => json!("0b8f9d4e-5a52-4f0e-9c52-0f4f5f0a1b2c"),
        _ => match schema["pattern"].as_str() {
            Some("^[0-9a-f]{64}$") => json!("a".repeat(64)),
            Some("^[0-9]{8,15}$") => json!("34600111222"),
            Some(other) => panic!("no sample fits the pattern {other}"),
            None => json!("x"),
        },
    }
}

/// The fields of a struct, with the names that they have in JSON.
fn struct_fields<'de, T: Deserialize<'de>>() -> Vec<&'static str> {
    let mut fields = Vec::new();
    // Reading always fails: the struct has asked for its fields by then.
    let _ = T::deserialize(FieldNames(&mut fields));
    fields
}

/// Keeps the names that a struct asks for, and gives no value.
struct FieldNames<'a>(&'a mut Vec<&'static str>);

impl<'de> Deserializer<'de> for FieldNames<'_> {
    type Error = Error;

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        fields: &'static [&'static str],
        _visitor: V,
    ) -> Result<V::Value, Error> {
        self.0.extend(fields);
        Err(Error::custom("only the names are read"))
    }

    fn deserialize_any<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value, Error> {
        Err(Error::custom("this is no struct"))
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf option
        unit unit_struct newtype_struct seq tuple tuple_struct map enum identifier ignored_any
    }
}
