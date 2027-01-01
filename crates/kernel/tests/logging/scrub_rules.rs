//! Secrets in texts: what scrub() hides, what it keeps, and that a log line does the same.
//! In a row, § stands for the secret.

use std::time::{Duration, Instant};

use axum::extract::Request;
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use kernel::error::AppError;
use kernel::scrub::scrub;
use serde_json::{Value, json};

use crate::capture::log_of;

const SECRET: &str = "leak-Zm9v";
const HIDDEN: &str = "[REDACTED]";

/// The names whose value is secret in any text.
const NAMES: [&str; 25] = [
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
    "x_real_ip",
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
        "api key: §, Card Number: §",
        "api.key=§, payment.api.key: §",
        "login (password=§) failed",
        "login {password=§} failed",
        "login [pin=§] failed",
        "{\"password\" => \"§\", \"user\" => \"ana\"}",
        "password: b\"§\", user: b\"ana\"",
        "password: b\\\"§\\\", user: b\\\"ana\\\"",
    ];
    for row in rows {
        assert_scrubbed(row);
    }
}

// `Bearer` and `Basic` are not the secret, whatever name stands before them
#[test]
fn the_word_after_a_scheme_is_hidden() {
    let rows = [
        "Authorization: Basic §",
        "authorization=Basic §",
        "Authorization: Bearer §",
        "Proxy-Authorization: Basic §",
        "token: Bearer §",
        "token: Basic §",
        "x-auth-token: Bearer §",
        "access_token=Bearer §",
        "identity: Bearer §",
        "secret=bearer  §",
        "refused token: Bearer § with 401",
        "bank refused Basic §",
        "/a?token=Bearer §&b=1",
    ];
    for row in rows {
        assert_scrubbed(row);
        assert_no_secret(row);
    }

    // An authorization can have many parts, so all the rest of its line is hidden.
    let rows = [
        (
            "Authorization: Basic § by the bank",
            "Authorization: Basic [REDACTED]",
        ),
        (
            "Authorization: Digest user=§, response=§",
            "Authorization: [REDACTED]",
        ),
    ];
    for (row, expected) in rows {
        assert_eq!(scrub(&secret_in(row)), expected);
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

// Only the cause of an error: a password from a file often ends with a line break, and the cause
// of a failed connection can show it. The message and the fields of a line are not checked here.
// The cause is a debug text: its quotes keep a cause that is JSON from being read as JSON.
#[test]
fn a_line_break_does_not_end_the_password_of_a_url_in_a_cause() {
    let clean = format!("connect mysql://app:{HIDDEN}@db failed");
    let mut faults = Vec::new();
    for sign in ["\n", "\r", "\t", "\u{c}", "\r\n"] {
        for password in [
            format!("{sign}{SECRET}"),
            format!("{SECRET}{sign}{SECRET}"),
            format!("{SECRET}{sign}"),
        ] {
            let text = format!("connect mysql://app:{password}@db failed");
            let rows = [
                (text.clone(), clean.clone()),
                (
                    json!({ "error": text }).to_string(),
                    json!({ "error": clean }).to_string(),
                ),
                (json!([text]).to_string(), json!([clean]).to_string()),
            ];
            for (row, expected) in rows {
                let cause = log_cause(&row);
                if cause != format!("{expected:?}") {
                    faults.push(format!("{row:?}: {cause}"));
                }
            }
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

// the port is no password, and the `@` belongs to a later word
#[test]
fn a_space_ends_the_search_for_the_password_of_a_url() {
    assert_scrubbed("http://bar.example:3000 failed,\nmail to ana@bar.example");
}

// the port is no password, and the `@` belongs to the password two lines below
#[test]
fn a_url_with_a_port_does_not_show_the_end_of_a_later_password() {
    let start = "url=http://db:3000\nname=someservice\npassword=";
    let text = format!("{start}{SECRET}-{SECRET}-{SECRET}@{SECRET} end");
    let expected = format!("{start}{HIDDEN} end");

    let results = [
        ("scrub", json!(scrub(&text))),
        ("message", log_message(&text)),
        ("field", log_field(&text)),
    ];
    let mut faults = Vec::new();
    for (place, clean) in results {
        if clean != expected {
            faults.push(format!("{place}: {clean}"));
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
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
        "/a?next=/b?token=§&b=1",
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

// the item after a secret name can be a number or a list
#[test]
fn an_item_of_any_type_after_a_secret_name_is_hidden() {
    let rows = [
        (r#"["pin",987654]"#, r#"["pin","[REDACTED]"]"#),
        (
            r#"["set-cookie",["sid=§"]]"#,
            r#"["set-cookie","[REDACTED]"]"#,
        ),
    ];
    for (row, expected) in rows {
        let text = secret_in(row);
        assert_eq!(scrub(&text), expected);
        assert_eq!(log_message(&text), expected);
        assert_eq!(log_field(&text).to_string(), expected);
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

// a tab, and a line end when the value stands in quotes
#[test]
fn any_white_space_after_a_name_is_skipped() {
    let rows = [
        "password:\t§",
        "password=\t §",
        "api_key:\r\n  '§'",
        "\"password\":\n\"§\"",
        "\"password\"\t:\t\"§\", \"name\": \"Ana\"",
        "password:\t \"§\"",
    ];
    for row in rows {
        assert_scrubbed(row);
    }

    // The debug text of a field writes them as `\t`, `\r` and `\n`.
    for row in ["password:\t \"§\"", "api_key:\r\n  '§'"] {
        assert_no_secret(row);
    }
}

// the same before the sign, where the debug text has `password\"\t:`
#[test]
fn white_space_before_a_sign_is_skipped_in_a_debug_text() {
    for row in ["\"password\"\t: \"§\"", "password\t=\t§", "pin\r\n: '§'"] {
        assert_no_secret(row);
    }
}

// without quotes the value ends with its line, also when it is empty
#[test]
fn a_name_without_a_value_does_not_hide_the_next_line() {
    let rows = [
        "password:\ntoken: §",
        "db_password: \napi_token: §",
        "password:\r\ntoken=§",
    ];
    for row in rows {
        assert_scrubbed(row);
        assert_no_secret(row);
    }

    let row = "password:\nAuthorization:Bearer §";
    assert_no_secret(row);
    let clean = scrub(&secret_in(row));
    assert!(clean.starts_with("password:\nAuthorization:"), "{clean}");

    let rows = [
        "password: \n\nGET /orders failed",
        "password=\t\r\nGET /orders failed",
        "cookie:\nGET /orders failed",
        "x-forwarded-for: \nGET /orders failed",
    ];
    for row in rows {
        assert_scrubbed(row);
    }
}

// each quote has one backslash more than the one before, so none closes a value
#[test]
fn the_time_of_a_long_text_grows_with_its_length() {
    let text = |quotes: usize| -> String {
        (0..quotes)
            .map(|escapes| format!("code:{}\"", "\\".repeat(escapes)))
            .collect()
    };
    let (short, long) = (text(100), text(850));
    let growth = long.len() / short.len();
    assert_eq!(scrub(&short), short);

    // The best of several runs, so another program on the machine does not count.
    let short_time = best_time(20, &short);
    let long_time = best_time(3, &long);

    let factor = long_time.as_secs_f64() / short_time.as_secs_f64();
    let limit = 3 * growth;
    assert!(
        long_time < short_time * u32::try_from(limit).expect("the limit is small"),
        "{growth} times the length took {factor:.0} times as long"
    );
}

// one part repeated many times. A linear scrub() needs milliseconds, a quadratic one minutes.
#[test]
fn a_long_text_of_any_shape_is_scrubbed_in_time() {
    let parts = [
        "a",
        " ",
        "\"",
        "\\",
        "/qr/",
        "?",
        "?a=%41",
        "&a=+",
        "://a:",
        "Bearer ",
        "password:",
        "password=\"a\" ",
        "(\"pin\",",
        "code:\"",
        "name:\"pin\",value:",
        "cookie:\n",
    ];
    for part in parts {
        let text = part.repeat(100_000 / part.len());
        let time = best_time(1, &text);
        assert!(time < Duration::from_secs(3), "{part:?} took {time:?}");
    }
}

// a text that was scrubbed before it came into the line
#[test]
fn a_hidden_value_does_not_hide_what_follows() {
    let rows = [
        "password: [REDACTED], user: ana",
        "password=[REDACTED]&page=2",
        "refused Bearer [REDACTED] with 401",
        "GET /qr/[REDACTED]/orders?token=[REDACTED]&page=2 failed",
    ];
    for row in rows {
        assert_scrubbed(row);
    }
}

// several addresses, groups of digits or cookies are one value
#[test]
fn a_value_of_many_parts_is_hidden_to_the_end_of_its_line() {
    let rows = [
        "x-forwarded-for: §, §",
        "X-Forwarded-For=§,§, §",
        "x-real-ip: §, §",
        "card number: § § § §",
        "card_number=§ § §",
        "cardNumber: §-§ §",
        "cookie: a=§; b=§, c=§",
        "set-cookie: a=§; Path=/; b=§",
    ];
    for row in rows {
        assert_no_secret(row);
        assert_no_secret(&format!("[{row}]"));
        let clean = scrub(&secret_in(&format!("{row}\nGET /menu")));
        assert!(!clean.contains(SECRET), "{clean}");
        assert!(clean.ends_with("\nGET /menu"), "{clean}");
    }
    assert_no_secret("\"x-forwarded-for\": [\"§\", \"§\"]");
}

// the port of a host with the name of a secret
#[test]
fn a_port_is_no_value() {
    let rows = [
        "http://identity:3000/internal/users",
        "GET http://identity:3000/internal/users failed",
        "http://identity:3000",
        "http://token:8080/a?b=c",
        "http://identity:30000/internal/users",
    ];
    for row in rows {
        assert_scrubbed(row);
    }
    assert_eq!(scrub("pin:1234 is wrong"), "pin:[REDACTED] is wrong");
    assert_no_secret("mysql://identity:§@db:3306/bar");
    assert_no_secret("http://identity:§/internal/users");
    assert_eq!(
        scrub("http://identity:123456/menu"),
        "http://identity:[REDACTED]"
    );
}

// 4 to 10 digits in quotes are a one-time code
#[test]
fn a_one_time_code_in_a_text_is_hidden() {
    for code in ["1234", "123456", "1234567890"] {
        let rows = [
            format!("code: \"{code}\""),
            format!("CODE: \"{code}\""),
            format!("the bank sent {{\"code\":\"{code}\"}}"),
            format!("Login {{ user: \"ana\", code: \"{code}\" }}"),
        ];
        for row in rows {
            assert_eq!(scrub(&row), row.replace(code, HIDDEN));
            assert_eq!(log_message(&row), row.replace(code, HIDDEN));
        }
        assert_eq!(
            scrub(&format!("{{\"code\":\"{code}\"}}")),
            r#"{"code":"[REDACTED]"}"#
        );
    }

    let rows = [
        "code: 111, code=123456",
        "code: \"123\"",
        "code: \"12345678901\"",
        "code: \"not_found\"",
        "code: \"12a456\"",
        "code: \"1234 is wrong\"",
        "\"failed with code: 1234\"",
        "statusCode: \"2000\"",
        "the bank sent {\"code\":\"not_found\"}",
    ];
    for row in rows {
        assert_scrubbed(row);
    }
}

// the name of a secret as a value, and the secret beside it
#[test]
fn a_pair_of_name_and_value_is_hidden() {
    let rows = [
        r#"Field { name: "password", value: "§" }"#,
        r#"{name:"password", value:§}"#,
        r#"the form had {"name":"x-api-key","value":"§"} twice"#,
        r#"("password","§")"#,
        r#"[("x-api-key", "§"), ("bp_session", "§")]"#,
        r#"insert("jwt", "§") failed"#,
        r#"Field { Name: "password", Value: "§" }"#,
        r#"name="password", value="§""#,
    ];
    for row in rows {
        assert_no_secret(row);
    }

    let rows = [
        r#"{"name":"password","value":"§"}"#,
        r#"{"Name":"password","Value":"§"}"#,
        r#"[{"name":"X-CSRF-Token","value":"§"},{"name":"Accept","value":"*/*"}]"#,
        r#"{"form":{"label":"Ana","name":"pin","value":"§"}}"#,
    ];
    for row in rows {
        let clean = scrub(&secret_in(row));
        assert_eq!(clean, row.replace('§', HIDDEN));
        assert_eq!(log_message(&secret_in(row)), clean);
        assert_eq!(log_field(&secret_in(row)).to_string(), clean);
    }
    assert_eq!(
        scrub(r#"{"name":"pin","value":1234}"#),
        r#"{"name":"pin","value":"[REDACTED]"}"#
    );

    let rows = [
        r#"Field { name: "color", value: "red" }"#,
        r#"Field { name: "password", label: "Ana" }"#,
        r#"("user.name", "Ana"), ("pin.changed", "yes")"#,
        r#"Field { name: "Ana" } has the value: "red""#,
    ];
    for row in rows {
        assert_scrubbed(row);
    }
}

// a quote inside a password, in JSON inside JSON
#[test]
fn an_escaped_quote_does_not_end_a_value() {
    let password = format!("a\"{SECRET}");
    let inner = json!({ "password": password, "user": "Ana" }).to_string();
    let texts = [
        inner.clone(),
        json!({ "body": inner }).to_string(),
        json!({ "body": json!({ "body": inner }).to_string() }).to_string(),
    ];
    for text in texts {
        let clean = scrub(&text);
        assert!(!clean.contains(SECRET), "{clean}");
        assert!(clean.contains("Ana"), "{clean}");
        assert_eq!(log_message(&text), clean);
    }
}

// a link inside a link inside a link; what is still encoded after that is hidden too
#[test]
fn a_query_is_decoded_three_times() {
    let rows = [
        "/a?next=%2Fqr%2F§&b=1",
        "/a?next=%252Fqr%252F§&b=1",
        "/a?next=%25252Fqr%25252F§&b=1",
        "/a?next=%2525252Fqr%2525252F§&b=1",
        "/a?next=%25252541&b=1",
    ];
    for row in rows {
        assert_eq!(scrub(&secret_in(row)), "/a?next=[REDACTED]&b=1");
    }
    let harmless = "/a?next=%252541&b=1";
    assert_eq!(scrub(harmless), harmless);
}

// a part of a query that is no name and value
#[test]
fn a_query_part_without_an_equals_sign_can_be_a_secret() {
    let row = "/a?open&%2Fqr%2F§&b=1";
    assert_eq!(scrub(&secret_in(row)), "/a?open&[REDACTED]&b=1");
    assert_eq!(scrub("/a?open&%2Fmenu"), "/a?open&%2Fmenu");
}

// the two words together, with other words around them
#[test]
fn an_api_key_is_found_inside_a_longer_name() {
    let rows = [
        "stripe-api-key: §",
        "stripe_api_key_live=§",
        "stripeApiKeyLive: §",
        "okapi-key: 4, api-keys: 2, api: 1, key: 2",
    ];
    for row in rows {
        assert_scrubbed(row);
    }
}

// a comma stands between name and value only in a list
#[test]
fn a_comma_in_a_sentence_announces_no_value() {
    let rows = [
        "[\"x-api-key\",\"§\",\"Accept\" and so on",
        "token, \"Ana\" and password, Bea",
        "it has no \"token\", \"Ana\" said",
        "f(token, name) and [pin, order]",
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

/// The shortest time that scrub() takes for the text.
fn best_time(runs: usize, text: &str) -> Duration {
    let run = || {
        let start = Instant::now();
        assert!(!scrub(text).is_empty());
        start.elapsed()
    };
    (0..runs).map(|_| run()).min().expect("there is a run")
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
    assert!(clean.contains(HIDDEN), "nothing is hidden: {clean}");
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

/// The text as the cause of an error that a route gives.
fn log_cause(text: &str) -> Value {
    let output = log_of(|| {
        let _answer = AppError::internal(text.into()).into_response();
    });
    output.line("unhandled request error")["cause"].clone()
}
