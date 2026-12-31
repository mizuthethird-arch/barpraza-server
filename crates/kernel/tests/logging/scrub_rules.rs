//! Secrets in texts: what scrub() hides, what it keeps, and that a log line does the same.
//! In a row, § stands for the secret.

use axum::extract::Request;
use axum::http::HeaderMap;
use kernel::scrub::scrub;
use serde_json::{Value, json};

use crate::capture::log_of;

const SECRET: &str = "leak-Zm9v";
const HIDDEN: &str = "[REDACTED]";

/// The names whose value is secret in any text.
const NAMES: [&str; 24] = [
    "password",
    "pin",
    "token",
    "cookie",
    "authorization",
    "csrf",
    "identity",
    "signature",
    "secret",
    "api_key",
    "apiKey",
    "passwd",
    "pwd",
    "jwt",
    "otp",
    "cvv",
    "cvc",
    "card_number",
    "cardNumber",
    "bp_session",
    "x-api-key",
    "x-forwarded-for",
    "x-real-ip",
    "X-Real-IP",
];

// `password: x` and `password=x`
#[test]
fn the_value_after_a_secret_name_is_hidden() {
    for name in NAMES {
        assert_scrubbed(&format!("{name}: §"));
        assert_scrubbed(&format!("{name}=§"));
    }
    let rows = [
        "password:§",
        "login failed, password: §, user: ana",
        "user.password=§ and refresh_token=§; done",
        "PASSWORD=§ accessToken: §",
        "password: '§' pin: \"§\"",
        "á password: § é",
    ];
    for row in rows {
        assert_scrubbed(row);
    }
}

// the scheme before the secret is not the secret
#[test]
fn both_words_of_an_authorization_are_hidden() {
    let rows = [
        "Authorization: Basic §",
        "authorization=Basic §",
        "Authorization: Bearer §",
        "Proxy-Authorization: Basic §",
        "refused with Authorization: Basic § by the bank",
    ];
    for row in rows {
        assert_no_secret(row);
        let clean = scrub(&secret_in(row));
        assert!(clean.to_lowercase().contains("authorization"), "{clean}");
    }
}

// user:password@ of a URL
#[test]
fn the_password_of_a_url_is_hidden() {
    let rows = [
        "mysql://app:§@db:3306/bar",
        "connect to mysql://app:§@db:3306/bar failed",
        "mysql://app:a@§@db:3306/bar",
        "mysql://:§@db:3306/bar",
    ];
    for row in rows {
        assert_no_secret(row);
        let clean = scrub(&secret_in(row));
        assert!(clean.contains("mysql://"), "{clean}");
        assert!(clean.contains("db:3306/bar"), "{clean}");
    }
}

// the names that count only as a whole, each one alone
#[test]
fn the_debug_text_of_headers_hides_whole_names() {
    for name in ["x-api-key", "x-forwarded-for", "x-real-ip"] {
        let mut headers = HeaderMap::new();
        let value = format!("{SECRET}, {SECRET}");
        headers.insert(name, value.parse().expect("the value is a header value"));
        assert_no_secret(&format!("{headers:?}"));

        let mut request = Request::new(());
        *request.headers_mut() = headers;
        assert_no_secret(&format!("{request:?}"));
    }
}

// a value whose decoded text has a secret is hidden whole
#[test]
fn an_encoded_secret_in_a_query_is_hidden() {
    let rows = [
        ("/a?next=%2Fb%3Ftoken%3D§&b=1", "/a?next=[REDACTED]&b=1"),
        ("/a?next=%2Fqr%2F§&b=1", "/a?next=[REDACTED]&b=1"),
        ("/a?next=%2fqr%2f§#top", "/a?next=[REDACTED]#top"),
        ("/a?h=Bearer%20§&b=1", "/a?h=[REDACTED]&b=1"),
        ("/a?h=Bearer+§&b=1", "/a?h=[REDACTED]&b=1"),
        ("/a?b=%7B%22password%22%3A%22§%22%7D", "/a?b=[REDACTED]"),
        ("/a?b=password%3A%20§", "/a?b=[REDACTED]"),
    ];
    for (row, expected) in rows {
        assert_eq!(scrub(&secret_in(row)), expected, "row {row}");
        assert_no_secret(row);
    }

    let rows = [
        "/a?name=Ana%20P%C3%A9rez&next=%2Fmenu%3Flang%3Dgl",
        "/a?discount=100%&b=%zz",
    ];
    for row in rows {
        assert_eq!(scrub(row), row);
    }
}

// forms of names and links that the original does not know
#[test]
fn other_forms_of_a_link_are_hidden() {
    let rows = [
        "/a?mytoken=§&XTOKEN=§&b=1",
        "/a?%74oken=§&c%6Fde=§&b=1",
        "/callback#token=§&b=1",
        "/callback#%74oken=§&mytoken=§",
        "/a?b=1#access_token=§",
        "/qr//§/orders",
        "/QR/§",
        "Bearer\t§",
        "Bearer  §",
    ];
    for row in rows {
        assert_scrubbed(row);
    }
}

// a value in JSON or in a debug text, whatever stands around it
#[test]
fn a_secret_in_a_structure_is_hidden() {
    let rows = [
        r#"{"password":"§","name":"Ana"}"#,
        r#"  {"password":"§"}"#,
        "\n[{\"pin\":\"§\"}]",
        r#"[{"a":[{"token":"§"}]}]"#,
        r#"{"password":"a\"§"}"#,
        r#"{"body":"{\"password\":\"§\"}"}"#,
        r#"the bank answered {"password":"§"} at once"#,
        r#"the bank answered [{"jwt":"§"}]"#,
        r#"{"/qr/§":1}"#,
        r#"{"password":"§","na"#,
        r#"Login { user: "ana", password: "§" }"#,
        r#"Login { user: "ana", password: "a b §" }"#,
        r#"Login { user: "ana", password: Some("§") }"#,
        r#"Login { token: Token { value: "§" }, user: "ana" }"#,
        r#"Login { api_key: "§", passwd: "§" }"#,
    ];
    for row in rows {
        assert_no_secret(row);
    }
}

// JSON that comes as a text is read as fields and lists
#[test]
fn a_secret_in_a_json_text_is_hidden_alone() {
    let rows = [
        r#"{"code":"§","name":"Ana"}"#,
        r#"["X-CSRF-Token","§","Accept","*/*"]"#,
        r#"[["x-api-key","§"],["Accept","*/*"]]"#,
        r#"{"rawHeaders":["bp_session","§","Accept","*/*"]}"#,
    ];
    for row in rows {
        let clean = scrub(&secret_in(row));
        assert_eq!(clean, row.replace('§', HIDDEN));
        assert_eq!(log_message(&secret_in(row)), clean);
        assert_eq!(log_field(&secret_in(row)).to_string(), clean);
    }
}

// a key can be a link
#[test]
fn a_secret_in_the_name_of_a_field_is_hidden() {
    let details = json!({ format!("/qr/{SECRET}"): 1, "name": "Ana" });
    let output = log_of(|| tracing::info!(%details, "test"));

    let expected = json!({ "/qr/[REDACTED]": 1, "name": "Ana" });
    assert_eq!(output.line("test")["details"], expected);
}

// a code tells what went wrong
#[test]
fn a_code_does_not_hide_a_text() {
    let refused = r#"Os { code: 111, kind: ConnectionRefused, message: "Connection refused" }"#;
    assert_scrubbed(refused);

    let answer = r#"{"error":{"code":"not_found","message":"No such order"}}"#;
    let texts = [
        scrub(answer),
        scrub(&format!("the bank answered {answer}")),
        log_field(answer).to_string(),
    ];
    for text in texts {
        assert!(text.contains("No such order"), "{text}");
    }
}

// only a name announces a value, not a text that speaks of one
#[test]
fn a_list_keeps_the_item_after_a_text_with_a_secret_word() {
    let kept = [
        json!(["pin.changed", "order.paid"]),
        json!(["invalid token", "connection lost"]),
        json!(["the password: is wrong", "try again"]),
    ];
    for list in kept {
        let output = log_of(|| tracing::info!(%list, "test"));
        assert_eq!(output.line("test")["list"][1], list[1], "list {list}");
    }

    let names = ["token", "code", "Set-Cookie", "X-Api-Key", "x-real-ip"];
    for name in names {
        let list = json!([name, SECRET, "Accept", "*/*"]);
        let output = log_of(|| tracing::info!(%list, "test"));
        let expected = json!([name, HIDDEN, "Accept", "*/*"]);
        assert_eq!(output.line("test")["list"], expected);
    }
}

// [ and { also start an ordinary text
#[test]
fn a_text_that_only_starts_like_json_does_not_vanish() {
    let rows = [
        "[worker 3] GET /qr/§ failed",
        "[\"/qr/§\" failed",
        "{\"name\":\"Ana\",\"link\":\"/qr/§\",\"n",
        "{\"name\":\"Ana\",\"password\":\"§\",\"n",
        "[[1] order o-1 is late",
        "{{name}} is not filled",
        "[{ is no JSON",
        "[",
        "{",
    ];
    for row in rows {
        assert_scrubbed(row);
    }
}

// signs of a secret in ordinary words
#[test]
fn ordinary_text_with_colons_stays() {
    let rows = [
        "order o-1: paid at 10:20, table=4",
        "shipping: pickup, pinned=yes, tokens: 3",
        "status code: 404, postcode=15001",
        "card: visa, number: 7, session: s-1, key: k-1",
        "https://bar.example:3000/a?b=c",
        "https://bar.example/a:b@c",
        "ssh://git@bar.example/menu",
        "mail to ana@bar.example: sent",
        "password:",
        "the token = ",
    ];
    for row in rows {
        assert_scrubbed(row);
    }
}

fn secret_in(row: &str) -> String {
    row.replace('§', SECRET)
}

/// Every § of the row is hidden and all other text stays, in scrub() and in a line.
fn assert_scrubbed(row: &str) {
    let text = secret_in(row);
    let expected = row.replace('§', HIDDEN);

    assert_eq!(scrub(&text), expected);
    assert_eq!(log_message(&text), expected);
    assert_eq!(log_field(&text), expected);
}

/// The secret is in no form of the text. How much of the rest stays is not said here.
fn assert_no_secret(row: &str) {
    let text = secret_in(row);
    let clean = scrub(&text);
    assert!(!clean.contains(SECRET), "scrub: {clean}");
    assert_eq!(log_message(&text), clean, "a line hides what scrub() hides");

    let output = log_of(|| tracing::info!(text, debug = ?text, "test"));
    let line = output.line("test").to_string();
    assert!(!line.contains(SECRET), "line: {line}");
}

/// The text as the message of a line.
fn log_message(text: &str) -> Value {
    let output = log_of(|| tracing::info!("{text}"));
    output.lines()[0]["msg"].clone()
}

/// The text as a field of a line.
fn log_field(text: &str) -> Value {
    let output = log_of(|| tracing::info!(text, "test"));
    output.line("test")["text"].clone()
}
