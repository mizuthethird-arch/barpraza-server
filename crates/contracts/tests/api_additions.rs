//! The four operations that this repository adds to identity.yaml, and the proof that nothing else
//! in the document changed.
//!
//! Each fixture has one line with a SHA-256 for a part of the document before the change:
//! - identity-operations.txt: each operation, as "method path hash"
//! - identity-parts.txt: everything outside of `paths`, as "place hash"
//!
//! A hash is that of the part as it is written, as JSON with sorted keys and without spaces.

mod common;

use std::fmt::Write;

use common::{
    answer_schema, follow, keys, load, operation, operation_named, request_schema, statuses,
};
use contracts::openapi::{Document, Operation};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Method, path, operationId, access and statuses.
const ADDED: [(&str, &str, &str, &str, &[&str]); 4] = [
    ("get", "/.well-known/jwks.json", "getJwks", "pub", &["200"]),
    (
        "get",
        "/staff/auth/people",
        "staffAuthPeople",
        "auth",
        &["200", "401"],
    ),
    (
        "post",
        "/staff/auth/invite/details",
        "staffInviteDetails",
        "pub",
        &["200", "400", "403", "429"],
    ),
    (
        "post",
        "/staff/auth/invite/accept",
        "staffInviteAccept",
        "pub",
        &["200", "400", "403", "410", "422", "429"],
    ),
];

const REFUSALS: [(&str, &str, &str); 12] = [
    ("staffAuthPeople", "401", "session_expired"),
    ("staffInviteDetails", "400", "validation_error"),
    ("staffInviteDetails", "400", "invalid_link"),
    ("staffInviteDetails", "403", "csrf"),
    ("staffInviteDetails", "429", "rate_limited"),
    ("staffInviteAccept", "400", "validation_error"),
    ("staffInviteAccept", "400", "invalid_link"),
    ("staffInviteAccept", "403", "csrf"),
    ("staffInviteAccept", "410", "link_expired"),
    ("staffInviteAccept", "422", "weak_password"),
    ("staffInviteAccept", "422", "weak_pin"),
    ("staffInviteAccept", "429", "rate_limited"),
];

#[test]
fn identity_has_the_four_added_operations() {
    let identity = load("identity");
    for (method, path, id, access, wanted) in ADDED {
        let added = operation(&identity, method, path);
        assert_eq!(added["operationId"], id, "{method} {path}");
        assert_eq!(added["x-access"], access, "{id}");
        assert_eq!(statuses(added), wanted, "{id}");
        assert_eq!(added.get("x-skeleton"), None, "{id}");
    }

    // The keys stand at the root of the server, not below /api/v1.
    let path = &identity.raw["paths"]["/.well-known/jwks.json"];
    let servers = path["get"].get("servers").or_else(|| path.get("servers"));
    let servers = servers.and_then(Value::as_array);
    let urls: Vec<&Value> = servers.into_iter().flatten().map(|s| &s["url"]).collect();
    assert_eq!(urls, ["/"], "the servers of getJwks");
}

#[test]
fn the_schemas_of_the_added_operations_take_a_good_body_and_no_unknown_field() {
    let identity = load("identity");
    let mut faults = Vec::new();
    let key = json!({
        "kty": "EC", "crv": "P-256", "x": "abc", "y": "def",
        "kid": "key-1", "use": "sig", "alg": "ES256",
    });
    let person = json!({
        "id": "0b8f9d4e-5a52-4f0e-9c52-0f4f5f0a1b2c", "display_name": "Ana", "role_name": "Camarera", "is_self": true,
    });
    let details = json!({
        "state": "open",
        "display_name": "Ana",
        "email": "ana@example.com",
        "role_name": "Camarera",
        "invited_by_name": "Luis",
        "sent_at": "2026-12-21T12:00:00.000Z",
        "expires_at": "2026-12-28T12:00:00.000Z",
    });

    let token = "a".repeat(43);

    let jwks = body_schema(&identity, "getJwks", Some("200"));
    check_body(&mut faults, "getJwks", &jwks, &json!({ "keys": [key] }));
    check_body(
        &mut faults,
        "getJwks",
        &jwks,
        &json!({ "keys": [key, key] }),
    );
    for (field, value) in [("use", "enc"), ("alg", "RS256")] {
        let mut other = json!({ "keys": [key] });
        other["keys"][0][field] = json!(value);
        check(&mut faults, "getJwks", &jwks, &other, false);
    }

    let people = body_schema(&identity, "staffAuthPeople", Some("200"));
    check_body(
        &mut faults,
        "staffAuthPeople",
        &people,
        &json!({ "people": [person] }),
    );

    let asks = body_schema(&identity, "staffInviteDetails", None);
    check_body(
        &mut faults,
        "staffInviteDetails takes",
        &asks,
        &json!({ "token": token }),
    );
    let answers = body_schema(&identity, "staffInviteDetails", Some("200"));
    check_body(&mut faults, "staffInviteDetails", &answers, &details);
    let mut nobody = details.clone();
    nobody["invited_by_name"] = Value::Null;
    check(&mut faults, "staffInviteDetails", &answers, &nobody, true);
    for field in [
        "state",
        "display_name",
        "email",
        "role_name",
        "sent_at",
        "expires_at",
    ] {
        let mut null = details.clone();
        null[field] = Value::Null;
        check(&mut faults, "staffInviteDetails", &answers, &null, false);
    }

    let asks = body_schema(&identity, "staffInviteAccept", None);
    let mut accept = json!({ "token": token, "password": "a long password", "pin": "4821" });
    check_body(&mut faults, "staffInviteAccept takes", &asks, &accept);
    accept["display_name"] = json!("Ana");
    check(&mut faults, "staffInviteAccept takes", &asks, &accept, true);
    accept["display_name"] = json!({});
    check(
        &mut faults,
        "staffInviteAccept takes",
        &asks,
        &accept,
        false,
    );
    accept["display_name"] = json!("Ana");
    accept["unknown"] = json!("x");
    check(
        &mut faults,
        "staffInviteAccept takes",
        &asks,
        &accept,
        false,
    );
    assert!(faults.is_empty(), "{}", faults.join("\n"));

    // Who accepts an invitation is signed in, as after a login.
    let login = operation_named(&identity, "staffLogin");
    let accepted = operation_named(&identity, "staffInviteAccept");
    assert_eq!(
        answer_schema(accepted, "200"),
        answer_schema(login, "200"),
        "the answer of staffInviteAccept"
    );
    let headers = |operation: &Value| operation["responses"]["200"]["headers"].clone();
    assert!(headers(login)["Set-Cookie"].is_object(), "staffLogin");
    assert_eq!(headers(accepted), headers(login), "staffInviteAccept");

    // The codes that the original answers. A schema with a closed list of codes must hold them.
    for (id, status, code) in REFUSALS {
        let what = format!("{id} {status}");
        let schema = body_schema(&identity, id, Some(status));
        let mut error = json!({ "error": { "code": code, "message": "Some text" } });
        if status == "422" {
            let reason = if code == "weak_pin" {
                "repeated"
            } else {
                "too_common"
            };
            error["error"]["reasons"] = json!([reason]);
        }
        check(&mut faults, &what, &schema, &error, true);
        check(&mut faults, &what, &schema, &json!({}), false);
    }

    // An owner still owes the second step, as after a login.
    let what = "staffInviteAccept 403";
    let schema = body_schema(&identity, "staffInviteAccept", Some("403"));
    let mut owes = json!({ "error": {
        "code": "second_factor_required", "message": "Some text", "step": "setup", "methods": ["totp"],
    } });
    check(&mut faults, what, &schema, &owes, true);
    let error = owes["error"].as_object_mut().expect("the error");
    error.remove("step");
    check(&mut faults, what, &schema, &owes, false);
    let headers = |operation: &Value| {
        let refusal = follow(&identity, &operation["responses"]["403"]);
        refusal["headers"].clone()
    };
    let (found, wanted) = (headers(accepted), headers(login));
    for name in keys(&wanted) {
        if found[name] != wanted[name] {
            faults.push(format!("{what}: {name} is not that of staffLogin"));
        }
    }

    // The keys may be kept for five minutes.
    let jwks = &identity.resolved["paths"]["/.well-known/jwks.json"]["get"]["responses"]["200"];
    let what = "getJwks 200, Cache-Control";
    match &jwks["headers"]["Cache-Control"]["schema"] {
        Value::Null => faults.push(format!("{what}: is missing")),
        schema => check(
            &mut faults,
            what,
            schema,
            &json!("public, max-age=300"),
            true,
        ),
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

#[test]
fn nothing_else_in_identity_has_changed() {
    let identity = load("identity");
    let mut faults = Vec::new();
    let mut wanted = Vec::new();
    for line in include_str!("fixtures/identity-operations.txt").lines() {
        let words: Vec<&str> = line.split(' ').collect();
        let [method, path, hash] = words[..] else {
            panic!("{line:?} has no three words");
        };
        wanted.push(format!("{method} {path}"));
        match identity.raw["paths"][path].get(method) {
            Some(found) if sha256(found) == hash => {}
            Some(_) => faults.push(format!("{method} {path} has changed")),
            None => faults.push(format!("{method} {path} is missing")),
        }
    }
    for line in include_str!("fixtures/identity-parts.txt").lines() {
        let (place, hash) = line.split_once(' ').expect("a place and its hash");
        match identity.raw.pointer(place) {
            Some(found) if sha256(found) == hash => {}
            Some(_) => faults.push(format!("{place} has changed")),
            None => faults.push(format!("{place} is missing")),
        }
    }
    // A rule at the root, such as `security`, or at a path, such as `servers`, changes old operations.
    let root = keys(&identity.raw);
    let mut wanted_root = vec!["openapi", "info", "servers", "tags", "paths", "components"];
    wanted_root.sort_unstable();
    if root != wanted_root {
        faults.push(format!("the root has {root:?}"));
    }
    let components = keys(&identity.raw["components"]);
    if components != ["parameters", "responses", "schemas", "securitySchemes"] {
        faults.push(format!("the components have {components:?}"));
    }

    assert_eq!(wanted.len(), 59, "the operations before the change");
    wanted.extend(ADDED.map(|(method, path, ..)| format!("{method} {path}")));
    let mut found = Vec::new();
    for path in keys(&identity.raw["paths"]) {
        for key in keys(&identity.raw["paths"][path]) {
            found.push(format!("{key} {path}"));
        }
    }
    // The servers of the new operation may stand at its path.
    found.retain(|key| key != "servers /.well-known/jwks.json");
    let extra = found.iter().filter(|key| !wanted.contains(key));
    faults.extend(extra.map(|key| format!("{key} is new")));
    let missing = wanted.iter().filter(|key| !found.contains(key));
    faults.extend(missing.map(|key| format!("{key} is missing")));
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// The schema of the body that an operation answers with a status, or that it takes.
/// Its references are resolved.
fn body_schema(document: &Document, id: &str, status: Option<&str>) -> Value {
    let written = operation_named(document, id);
    let of_operation = document
        .operations()
        .into_iter()
        .find(|operation| operation.operation_id.as_deref() == Some(id))
        .expect("operation_named has found it");
    let Some(status) = status else {
        assert_eq!(written["requestBody"]["required"], true, "{id}");
        let Operation { method, path, .. } = &of_operation;
        let schema = request_schema(&document.resolved["paths"][path][method]);
        assert!(schema.is_object(), "{id} takes no JSON body");
        return schema.clone();
    };
    document
        .schema_of(&of_operation, status)
        .unwrap_or_else(|| panic!("{id} has no JSON body for {status}"))
}

fn check(faults: &mut Vec<String>, what: &str, schema: &Value, body: &Value, is_allowed: bool) {
    if jsonschema::is_valid(schema, body) != is_allowed {
        let problem = if is_allowed { "refused" } else { "accepted" };
        faults.push(format!("{what}: {problem}: {body}"));
    }
}

/// The body is good. With an unknown field, without any one of its fields, or with an object in the
/// place of a field, it is not. The same holds for the items of its lists.
fn check_body(faults: &mut Vec<String>, what: &str, schema: &Value, body: &Value) {
    check(faults, what, schema, body, true);
    let fields = body.as_object().expect("the body is an object");
    let mut objects = vec![String::new()];
    for (key, value) in fields {
        if value.is_array() {
            objects.push(format!("/{key}/0"));
        }
    }
    for object in objects {
        let mut unknown = body.clone();
        let changed = unknown.pointer_mut(&object).expect("the object is there");
        changed["unknown"] = json!("x");
        check(faults, what, schema, &unknown, false);

        let keys = body.pointer(&object).and_then(Value::as_object);
        for key in keys.expect("the object is there").keys() {
            let mut missing = body.clone();
            let changed = missing.pointer_mut(&object).and_then(Value::as_object_mut);
            changed.expect("the object is there").remove(key);
            check(faults, what, schema, &missing, false);

            // No field of the added operations is an object.
            let mut untyped = body.clone();
            untyped.pointer_mut(&object).expect("the object is there")[key] = json!({});
            check(faults, what, schema, &untyped, false);
        }
    }
}

fn sha256(part: &Value) -> String {
    let mut text = String::new();
    write_sorted(part, &mut text);
    let mut hash = String::new();
    for byte in Sha256::digest(text) {
        write!(hash, "{byte:02x}").expect("a text takes every byte");
    }
    hash
}

/// JSON with sorted keys. serde_json keeps the order of the document when a crate asks for it.
fn write_sorted(part: &Value, text: &mut String) {
    match part {
        Value::Object(object) => {
            let mut entries: Vec<_> = object.iter().collect();
            entries.sort_by_key(|(key, _)| *key);
            text.push('{');
            for (index, (key, value)) in entries.into_iter().enumerate() {
                if index > 0 {
                    text.push(',');
                }
                text.push_str(&json!(key).to_string());
                text.push(':');
                write_sorted(value, text);
            }
            text.push('}');
        }
        Value::Array(items) => {
            text.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    text.push(',');
                }
                write_sorted(item, text);
            }
            text.push(']');
        }
        other => text.push_str(&other.to_string()),
    }
}
